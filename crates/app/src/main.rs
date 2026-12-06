// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! CS2 Aim Tracker: a small desktop app that reads your CS2 demos and shows
//! how you aim, with plain-language strengths and weaknesses.

mod faceit;
mod extras;
mod faceit_ui;
mod heatmap;
mod radar;
mod replay;
mod storage;
mod ui;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use aim_core::{PlayerAimStats, SteamId};
use gpui::{
    px, size, App, AppContext, Application, Bounds, Context, FocusHandle, KeyDownEvent,
    PathPromptOptions, TitlebarOptions, WindowBounds, WindowOptions,
};

use chrono::{DateTime, Local};
use storage::{DemoSummary, Outcome, Settings};

const PARSER_STACK_SIZE: usize = 64 * 1024 * 1024;

/// How many demos are parsed at the same time. Each one can use a few hundred
/// MB of memory while it's being read, so this stays small.
const MAX_PARALLEL: usize = 2;

/// How often watched folders are checked for new demos.
const WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);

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
    /// FACEIT account and watched folders.
    Faceit,
}

/// Which side's rounds to show.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Both,
    T,
    Ct,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Both, Side::T, Side::Ct];

    pub fn label(self) -> &'static str {
        match self {
            Side::Both => "Both sides",
            Side::T => "T side",
            Side::Ct => "CT side",
        }
    }

    /// The stats for this side out of a player's match stats.
    pub fn pick(self, p: &PlayerAimStats) -> Option<&PlayerAimStats> {
        match self {
            Side::Both => Some(p),
            Side::T => p.t_side.as_deref(),
            Side::Ct => p.ct_side.as_deref(),
        }
    }
}

/// What a single match shows: the stats or the 2D replay.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Stats,
    Replay,
    Heatmap,
}

pub enum FaceitState {
    NotLinked,
    Loading,
    Loaded {
        profile: faceit::Profile,
        matches: Vec<faceit::FaceitMatch>,
    },
    Failed(String),
}

/// A minimal single-line text box (typing, backspace, paste).
pub struct TextField {
    pub text: String,
    pub focus: FocusHandle,
    pub secret: bool,
}

impl TextField {
    fn new(text: String, secret: bool, cx: &mut Context<AimApp>) -> Self {
        Self {
            text,
            focus: cx.focus_handle(),
            secret,
        }
    }

    /// Applies a key press; returns true if Enter was pressed.
    pub fn handle_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<AimApp>) -> bool {
        let k = &ev.keystroke;
        match k.key.as_str() {
            "enter" => return true,
            "backspace" => {
                self.text.pop();
            }
            "v" if k.modifiers.secondary() => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.text.push_str(t.trim());
                }
            }
            _ if !k.modifiers.control && !k.modifiers.platform => {
                if let Some(ch) = &k.key_char {
                    self.text.extend(ch.chars().filter(|c| !c.is_control()));
                }
            }
            _ => {}
        }
        false
    }
}

pub struct AimApp {
    settings: Settings,
    demos: Vec<Demo>,
    scope: Scope,
    /// Number of demos being parsed in the background right now.
    running: usize,
    faceit: FaceitState,
    /// Only show matches on this map ("de_mirage"), or all maps.
    map_filter: Option<String>,
    side: Side,
    nick_field: TextField,
    key_field: TextField,
    view: View,
    /// The replay of the selected match, loaded when the Replay tab is opened.
    replay: Option<replay::Replay>,
    heat_layer: heatmap::HeatLayer,
    /// Level shown on two-level maps (0 = upper).
    heat_level: usize,
    heat: Option<heatmap::HeatCache>,
    /// Moment to jump to once the replay has loaded.
    pending_seek: Option<u32>,
}

impl AimApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let settings = storage::load_settings();
        let demos = settings.demos.iter().cloned().map(Demo::new).collect();
        let nick_field = TextField::new(settings.faceit.nickname.clone(), false, cx);
        let key_field = TextField::new(settings.faceit.api_key.clone(), true, cx);
        let mut app = Self {
            settings,
            demos,
            scope: Scope::All,
            running: 0,
            faceit: FaceitState::NotLinked,
            map_filter: None,
            side: Side::Both,
            nick_field,
            key_field,
            view: View::Stats,
            replay: None,
            heat_layer: heatmap::HeatLayer::default(),
            heat_level: 0,
            heat: None,
            pending_seek: None,
        };
        if !app.settings.faceit.nickname.is_empty() {
            app.refresh_faceit(cx);
        }
        // Files or folders passed on the command line (or via "Open with") are added too.
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if !args.is_empty() {
            app.add_paths(args, cx);
        }
        app.analyze_next(cx);
        app.start_folder_watcher(cx);
        app
    }

    /// Every few seconds, adds demos that appeared in the watched folders
    /// (e.g. a FACEIT demo you just downloaded).
    fn start_folder_watcher(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            let Ok((folders, known, ignored)) = this.update(cx, |this, _| {
                (
                    this.settings.watch_folders(),
                    this.demos
                        .iter()
                        .map(|d| d.path.clone())
                        .collect::<Vec<_>>(),
                    this.settings.ignored.clone(),
                )
            }) else {
                return;
            };
            let found = cx
                .background_executor()
                .spawn(async move { storage::new_demos_in(&folders, &known, &ignored) })
                .await;
            if !found.is_empty()
                && this
                    .update(cx, |this, cx| this.add_paths(found, cx))
                    .is_err()
            {
                return;
            }
            cx.background_executor().timer(WATCH_INTERVAL).await;
        })
        .detach();
    }

    /// Saves the nickname and key from the form and loads the match list.
    pub fn link_faceit(&mut self, cx: &mut Context<Self>) {
        self.settings.faceit.nickname = self.nick_field.text.trim().to_string();
        self.settings.faceit.api_key = self.key_field.text.trim().to_string();
        self.save();
        self.refresh_faceit(cx);
    }

    pub fn unlink_faceit(&mut self, cx: &mut Context<Self>) {
        self.settings.faceit = Default::default();
        self.nick_field.text.clear();
        self.key_field.text.clear();
        self.faceit = FaceitState::NotLinked;
        self.save();
        cx.notify();
    }

    pub fn refresh_faceit(&mut self, cx: &mut Context<Self>) {
        let (nick, key) = (
            self.settings.faceit.nickname.clone(),
            self.settings.faceit.api_key.clone(),
        );
        self.faceit = FaceitState::Loading;
        cx.notify();
        let job = cx
            .background_executor()
            .spawn(async move { faceit::fetch(&nick, &key) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |this, cx| {
                this.faceit = match result {
                    Ok((profile, matches)) => FaceitState::Loaded { profile, matches },
                    Err(e) => FaceitState::Failed(format!("{e:#}")),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Whether a FACEIT match's demo is already in the app (FACEIT names
    /// demo files after the match id).
    pub fn has_faceit_demo(&self, match_id: &str) -> Option<&Demo> {
        self.demos.iter().find(|d| d.file_name.contains(match_id))
    }

    pub fn add_watch_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Watch folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |this, cx| {
                    let mut folders = this.settings.watch_folders();
                    for p in paths {
                        if !folders.contains(&p) {
                            folders.push(p);
                        }
                    }
                    this.settings.watch_folders = Some(folders);
                    this.save();
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn remove_watch_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let mut folders = self.settings.watch_folders();
        folders.retain(|f| f != folder);
        self.settings.watch_folders = Some(folders);
        self.save();
        cx.notify();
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
            self.settings.ignored.retain(|i| i != &p);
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
        let removed = self.demos.remove(ix);
        if self.replay.as_ref().is_some_and(|r| r.path == removed.path) {
            self.replay = None;
        }
        self.settings.ignored.push(removed.path);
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
        if self.view == View::Replay {
            self.open_replay(cx);
        }
        cx.notify();
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        if view == View::Replay {
            self.open_replay(cx);
        } else if let Some(replay::Replay {
            load: replay::ReplayLoad::Ready(r),
            ..
        }) = &mut self.replay
        {
            r.playing = false;
        }
        cx.notify();
    }

    /// Loads the replay for the selected match (parsing the demo again, since
    /// positions aren't cached), unless it's already open.
    fn open_replay(&mut self, cx: &mut Context<Self>) {
        let Scope::Demo(i) = self.scope else {
            return;
        };
        let Some(path) = self.demos.get(i).map(|d| d.path.clone()) else {
            return;
        };
        if self.replay.as_ref().is_some_and(|r| r.path == path) {
            return;
        }
        self.replay = Some(replay::Replay {
            path: path.clone(),
            load: replay::ReplayLoad::Loading,
            ticker: None,
        });
        let job_path = path.clone();
        let job = cx.background_executor().spawn(async move {
            std::thread::Builder::new()
                .name("replay-parser".into())
                .stack_size(PARSER_STACK_SIZE)
                .spawn(move || aim_core::parse_demo_file(&job_path).map(replay::ReplayData::new))
                .map_err(anyhow::Error::from)
                .and_then(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("the parser crashed on this demo")))
                })
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |this, cx| {
                let Some(r) = this.replay.as_mut().filter(|r| r.path == path) else {
                    return;
                };
                match result {
                    Ok(mut data) => {
                        if let Some(t) = this.pending_seek.take() {
                            data.play_from(t);
                        }
                        r.load = replay::ReplayLoad::Ready(Box::new(data));
                        r.ticker = Some(replay::start_ticker(cx));
                    }
                    Err(e) => r.load = replay::ReplayLoad::Failed(format!("{e:#}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opens the replay of the selected match at a moment (a few seconds before it).
    pub fn watch_moment(&mut self, tick: u32, cx: &mut Context<Self>) {
        self.pending_seek = Some(tick);
        self.set_view(View::Replay, cx);
        if let Some(replay::Replay {
            load: replay::ReplayLoad::Ready(r),
            ..
        }) = &mut self.replay
        {
            if let Some(t) = self.pending_seek.take() {
                r.play_from(t);
            }
        }
        cx.notify();
    }

    /// Runs `f` on the loaded replay and redraws.
    pub fn with_replay(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut replay::ReplayData)) {
        if let Some(replay::Replay {
            load: replay::ReplayLoad::Ready(r),
            ..
        }) = &mut self.replay
        {
            f(r);
            cx.notify();
        }
    }

    pub fn set_last_n(&mut self, n: Option<u32>, cx: &mut Context<Self>) {
        self.settings.last_n = n;
        self.scope = Scope::All;
        self.save();
        cx.notify();
    }

    pub fn set_map_filter(&mut self, map: Option<String>, cx: &mut Context<Self>) {
        self.map_filter = map;
        cx.notify();
    }

    pub fn set_side(&mut self, side: Side, cx: &mut Context<Self>) {
        self.side = side;
        cx.notify();
    }

    /// Maps of all analysed demos you played in, most played first.
    pub fn maps_played(&self) -> Vec<String> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for s in self.demos.iter().filter_map(Demo::summary) {
            if self.settings.me.is_some_and(|me| !s.has_player(me)) {
                continue;
            }
            match counts.iter_mut().find(|(m, _)| *m == s.map) {
                Some(c) => c.1 += 1,
                None => counts.push((s.map.clone(), 1)),
            }
        }
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        counts.into_iter().map(|(m, _)| m).collect()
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
            Scope::Faceit => Vec::new(),
            Scope::All => {
                let me = self.settings.me;
                let it = self
                    .demos_by_date()
                    .into_iter()
                    .filter_map(|i| self.demos[i].summary())
                    .filter(|s| me.is_none_or(|id| s.has_player(id)))
                    .filter(|s| self.map_filter.as_ref().is_none_or(|m| &s.map == m));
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
                let Some(p) = self.side.pick(p) else { continue };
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
