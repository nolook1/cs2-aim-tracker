//! CS2 Aim Tracker: a small desktop app that reads your CS2 demos and shows
//! how you aim, with plain-language strengths and weaknesses.

mod storage;
mod ui;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use aim_core::{PlayerAimStats, SteamId};
use gpui::{
    px, size, App, AppContext, Application, Bounds, Context, PathPromptOptions, TitlebarOptions,
    WindowBounds, WindowOptions,
};

use chrono::{DateTime, Local};
use storage::{DemoSummary, Outcome, Settings};

const PARSER_STACK_SIZE: usize = 64 * 1024 * 1024;

/// How many demos are parsed at the same time. Each one can use a few hundred
/// MB of memory while it's being read, so this stays small.
const MAX_PARALLEL: usize = 2;

/// Choices for the "All matches" range. `None` means every match.
pub const RANGE_CHOICES: [Option<u32>; 4] = [Some(10), Some(20), Some(30), None];

pub enum Status {
    Queued,
    Analyzing,
    Ready(Arc<DemoSummary>),
    Failed(String),
}

pub struct Demo {
    pub path: PathBuf,
    pub file_name: String,
    pub date: Option<DateTime<Local>>,
    pub status: Status,
}

impl Demo {
    fn new(path: PathBuf) -> Self {
        Self {
            file_name: file_name(&path),
            date: storage::demo_date(&path),
            path,
            status: Status::Queued,
        }
    }

    pub fn summary(&self) -> Option<&DemoSummary> {
        match &self.status {
            Status::Ready(s) => Some(s.as_ref()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The most recent matches combined (how many is in `Settings::last_n`).
    All,
    /// One demo, by index into `demos`.
    Demo(usize),
}

pub struct AimApp {
    settings: Settings,
    demos: Vec<Demo>,
    scope: Scope,
    /// Number of demos being parsed in the background right now.
    running: usize,
}

impl AimApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let settings = storage::load_settings();
        let demos = settings.demos.iter().cloned().map(Demo::new).collect();
        let mut app = Self {
            settings,
            demos,
            scope: Scope::All,
            running: 0,
        };
        // Files or folders passed on the command line (or via "Open with") are added too.
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if !args.is_empty() {
            app.add_paths(args, cx);
        }
        app.analyze_next(cx);
        app
    }

    pub fn me(&self) -> Option<SteamId> {
        self.settings.me
    }

    pub fn last_n(&self) -> Option<u32> {
        self.settings.last_n
    }

    pub fn demos(&self) -> &[Demo] {
        &self.demos
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// Opens a file picker; any number of demos can be selected at once.
    pub fn prompt_add_demos(&mut self, folders: bool, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: Some(if folders { "Add folder" } else { "Add demos" }.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |this, cx| this.add_paths(paths, cx)).ok();
            }
        })
        .detach();
    }

    /// Adds demo files; folders are scanned for demos inside them.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut added = false;
        let files = paths.into_iter().flat_map(|p| {
            if p.is_dir() {
                storage::demos_in_folder(&p)
            } else {
                vec![p]
            }
        });
        for p in files {
            if !storage::is_demo_path(&p) || self.demos.iter().any(|d| d.path == p) {
                continue;
            }
            self.demos.push(Demo::new(p));
            added = true;
        }
        if added {
            self.save();
            self.analyze_next(cx);
            cx.notify();
        }
    }

    pub fn remove_demo(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.demos.len() || matches!(self.demos[ix].status, Status::Analyzing) {
            return;
        }
        self.demos.remove(ix);
        self.scope = match self.scope {
            Scope::Demo(i) if i == ix => Scope::All,
            Scope::Demo(i) if i > ix => Scope::Demo(i - 1),
            s => s,
        };
        self.save();
        cx.notify();
    }

    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.scope = scope;
        cx.notify();
    }

    pub fn set_last_n(&mut self, n: Option<u32>, cx: &mut Context<Self>) {
        self.settings.last_n = n;
        self.scope = Scope::All;
        self.save();
        cx.notify();
    }

    pub fn set_me(&mut self, id: SteamId, cx: &mut Context<Self>) {
        self.settings.me = Some(id);
        self.save();
        cx.notify();
    }

    fn save(&mut self) {
        self.settings.demos = self.demos.iter().map(|d| d.path.clone()).collect();
        if let Err(e) = storage::save_settings(&self.settings) {
            eprintln!("could not save settings: {e:#}");
        }
    }

    /// Starts parsing queued demos, up to `MAX_PARALLEL` at a time.
    fn analyze_next(&mut self, cx: &mut Context<Self>) {
        while self.running < MAX_PARALLEL {
            let Some(demo) = self
                .demos
                .iter_mut()
                .find(|d| matches!(d.status, Status::Queued))
            else {
                return;
            };
            demo.status = Status::Analyzing;
            self.running += 1;

            let path = demo.path.clone();
            let job_path = path.clone();
            // The demo parser recurses deeply, more than the executor's worker
            // threads allow, so it gets its own thread with a large stack.
            let job = cx.background_executor().spawn(async move {
                std::thread::Builder::new()
                    .name("demo-parser".into())
                    .stack_size(PARSER_STACK_SIZE)
                    .spawn(move || storage::load_or_analyze(&job_path))
                    .map_err(anyhow::Error::from)
                    .and_then(|h| {
                        h.join().unwrap_or_else(|_| {
                            Err(anyhow::anyhow!("the parser crashed on this demo"))
                        })
                    })
            });

            cx.spawn(async move |this, cx| {
                let result = job.await;
                this.update(cx, |this, cx| {
                    this.running -= 1;
                    if let Some(d) = this.demos.iter_mut().find(|d| d.path == path) {
                        d.status = match result {
                            Ok(s) => Status::Ready(Arc::new(s)),
                            Err(e) => Status::Failed(format!("{e:#}")),
                        };
                    }
                    this.analyze_next(cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// Demo indices sorted newest first.
    pub fn demos_by_date(&self) -> Vec<usize> {
        let mut ix: Vec<usize> = (0..self.demos.len()).collect();
        ix.sort_by_key(|&i| std::cmp::Reverse(self.demos[i].date));
        ix
    }

    /// Analysed demos in the current scope, newest first. For "All matches" this
    /// is the last N matches you played in (or the last N of any, before you
    /// have picked yourself).
    pub fn summaries_in_scope(&self) -> Vec<&DemoSummary> {
        self.summaries_for(self.scope)
    }

    pub fn summaries_for(&self, scope: Scope) -> Vec<&DemoSummary> {
        match scope {
            Scope::Demo(i) => self
                .demos
                .get(i)
                .and_then(Demo::summary)
                .into_iter()
                .collect(),
            Scope::All => {
                let me = self.settings.me;
                let it = self
                    .demos_by_date()
                    .into_iter()
                    .filter_map(|i| self.demos[i].summary())
                    .filter(|s| me.is_none_or(|id| s.has_player(id)));
                match self.settings.last_n {
                    Some(n) => it.take(n as usize).collect(),
                    None => it.collect(),
                }
            }
        }
    }

    /// Players in scope, most matches first: `(steam_id, name, matches)`.
    pub fn players_in_scope(&self) -> Vec<(SteamId, String, u32)> {
        // Before you've picked yourself, list players from every demo so you can.
        let summaries: Vec<&DemoSummary> = match (self.scope, self.settings.me) {
            (Scope::All, None) => self.demos.iter().filter_map(Demo::summary).collect(),
            _ => self.summaries_in_scope(),
        };
        let mut v: Vec<(SteamId, String, u32)> = Vec::new();
        for s in summaries {
            for p in &s.players {
                match v.iter_mut().find(|x| x.0 == p.steam_id) {
                    Some(x) => x.2 += 1,
                    None => v.push((p.steam_id, p.name.clone(), 1)),
                }
            }
        }
        v.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(a.1.to_lowercase().cmp(&b.1.to_lowercase()))
        });
        v
    }

    /// The selected player's stats, combined over every demo in scope.
    pub fn my_stats(&self) -> Option<PlayerAimStats> {
        let me = self.settings.me?;
        let mut total: Option<PlayerAimStats> = None;
        for s in self.summaries_in_scope() {
            if let Some(p) = s.players.iter().find(|p| p.steam_id == me) {
                match &mut total {
                    Some(t) => t.merge(p),
                    None => total = Some(p.clone()),
                }
            }
        }
        total
    }

    /// Wins, losses and ties for the selected player in the given scope.
    pub fn record(&self, scope: Scope) -> Option<(u32, u32, u32)> {
        let me = self.settings.me?;
        let mut r = (0, 0, 0);
        for s in self.summaries_for(scope) {
            match s.result_for(me).map(|x| x.2) {
                Some(Outcome::Win) => r.0 += 1,
                Some(Outcome::Loss) => r.1 += 1,
                Some(Outcome::Tie) => r.2 += 1,
                None => {}
            }
        }
        Some(r)
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    Application::new().run(|cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1180.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("CS2 Aim Tracker".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(860.), px(560.))),
                ..Default::default()
            },
            |_, cx| cx.new(AimApp::new),
        )
        .expect("failed to open window");
        cx.activate(true);
    });
}
