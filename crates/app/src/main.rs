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

use storage::{DemoSummary, Settings};

const PARSER_STACK_SIZE: usize = 64 * 1024 * 1024;

pub enum Status {
    Queued,
    Analyzing,
    Ready(Arc<DemoSummary>),
    Failed(String),
}

pub struct Demo {
    pub path: PathBuf,
    pub file_name: String,
    pub status: Status,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// All analysed demos combined.
    All,
    /// One demo, by index into `demos`.
    Demo(usize),
}

pub struct AimApp {
    settings: Settings,
    demos: Vec<Demo>,
    scope: Scope,
    /// True while a demo is being parsed in the background. Demos are parsed one
    /// at a time because a single demo can need a few hundred MB of memory.
    busy: bool,
}

impl AimApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let settings = storage::load_settings();
        let demos = settings
            .demos
            .iter()
            .map(|p| Demo {
                path: p.clone(),
                file_name: file_name(p),
                status: Status::Queued,
            })
            .collect();
        let mut app = Self {
            settings,
            demos,
            scope: Scope::All,
            busy: false,
        };
        app.analyze_next(cx);
        app
    }

    pub fn prompt_add_demos(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add demos".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |this, cx| this.add_paths(paths, cx)).ok();
            }
        })
        .detach();
    }

    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut added = false;
        for p in paths {
            let name = p.to_string_lossy().to_lowercase();
            if !(name.ends_with(".dem") || name.ends_with(".dem.zst")) {
                continue;
            }
            if self.demos.iter().any(|d| d.path == p) {
                continue;
            }
            self.demos.push(Demo {
                file_name: file_name(&p),
                path: p,
                status: Status::Queued,
            });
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

    /// Starts parsing the next queued demo, if nothing else is running.
    fn analyze_next(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(demo) = self
            .demos
            .iter_mut()
            .find(|d| matches!(d.status, Status::Queued))
        else {
            return;
        };
        demo.status = Status::Analyzing;
        self.busy = true;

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
                    h.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("the parser crashed on this demo")))
                })
        });

        cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |this, cx| {
                this.busy = false;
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

    /// Analysed demos in the current scope.
    fn summaries_in_scope(&self) -> Vec<&DemoSummary> {
        fn ready(d: &Demo) -> Option<&DemoSummary> {
            match &d.status {
                Status::Ready(s) => Some(s.as_ref()),
                _ => None,
            }
        }
        match self.scope {
            Scope::All => self.demos.iter().filter_map(ready).collect(),
            Scope::Demo(i) => self.demos.get(i).and_then(ready).into_iter().collect(),
        }
    }

    /// Players in scope, most matches first: `(steam_id, name, matches)`.
    pub fn players_in_scope(&self) -> Vec<(SteamId, String, u32)> {
        let mut v: Vec<(SteamId, String, u32)> = Vec::new();
        for s in self.summaries_in_scope() {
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
