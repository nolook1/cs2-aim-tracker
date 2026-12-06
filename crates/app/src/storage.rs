//! Saves settings and per-demo results so demos are only parsed once.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use aim_core::model::{Score, Team};
use aim_core::{PlayerAimStats, SteamId};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Bump when the analysis changes so old cached results are recomputed.
const CACHE_VERSION: u32 = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// The Steam ID of the player using the app.
    pub me: Option<u64>,
    /// Demos the user added, in the order they were added.
    pub demos: Vec<PathBuf>,
    /// How many recent matches "All matches" covers. `None` means every match.
    #[serde(default = "default_last_n")]
    pub last_n: Option<u32>,
    /// Folders checked every few seconds for new demos. `None` = use the defaults.
    #[serde(default)]
    pub watch_folders: Option<Vec<PathBuf>>,
    /// Demos you removed, so the folder watcher doesn't add them back.
    #[serde(default)]
    pub ignored: Vec<PathBuf>,
    #[serde(default)]
    pub faceit: FaceitSettings,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FaceitSettings {
    pub nickname: String,
    /// Client-side or server-side key from developers.faceit.com.
    pub api_key: String,
}

impl Settings {
    pub fn watch_folders(&self) -> Vec<PathBuf> {
        self.watch_folders
            .clone()
            .unwrap_or_else(default_watch_folders)
    }
}

fn default_last_n() -> Option<u32> {
    Some(10)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            me: None,
            demos: Vec::new(),
            last_n: default_last_n(),
            watch_folders: None,
            ignored: Vec::new(),
            faceit: FaceitSettings::default(),
        }
    }
}

/// What we keep for one analysed demo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DemoSummary {
    pub version: u32,
    pub map: String,
    pub score: Option<Score>,
    /// Each player's team at the end of the match.
    pub teams: Vec<(SteamId, Team)>,
    pub players: Vec<PlayerAimStats>,
    /// Positions per player for heatmaps.
    #[serde(default)]
    pub heat: std::collections::HashMap<SteamId, aim_core::heat::PlayerHeat>,
    /// Every death per player, for the death review.
    #[serde(default)]
    pub deaths: std::collections::HashMap<SteamId, Vec<aim_core::review::DeathInfo>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Loss,
    Tie,
}

impl DemoSummary {
    /// `(my rounds, their rounds, outcome)` for the given player, if known.
    pub fn result_for(&self, me: SteamId) -> Option<(i32, i32, Outcome)> {
        let team = self.teams.iter().find(|(id, _)| *id == me)?.1;
        let (mine, theirs) = self.score?.for_team(team)?;
        let outcome = match mine.cmp(&theirs) {
            std::cmp::Ordering::Greater => Outcome::Win,
            std::cmp::Ordering::Less => Outcome::Loss,
            std::cmp::Ordering::Equal => Outcome::Tie,
        };
        Some((mine, theirs, outcome))
    }

    pub fn has_player(&self, id: SteamId) -> bool {
        self.players.iter().any(|p| p.steam_id == id)
    }
}

pub(crate) fn app_dir(base: Option<PathBuf>) -> PathBuf {
    base.unwrap_or_else(std::env::temp_dir)
        .join("cs2-aim-tracker")
}

fn settings_path() -> PathBuf {
    app_dir(dirs::config_dir()).join("settings.json")
}

pub fn load_settings() -> Settings {
    std::fs::read(settings_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_settings(s: &Settings) -> Result<()> {
    let path = settings_path();
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, serde_json::to_vec_pretty(s)?)?;
    Ok(())
}

/// Cache file for a demo, keyed by its path, size and modified time.
fn cache_path(demo: &Path) -> Result<PathBuf> {
    let meta = std::fs::metadata(demo).with_context(|| format!("{} not found", demo.display()))?;
    let mut h = DefaultHasher::new();
    demo.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok().hash(&mut h);
    Ok(app_dir(dirs::cache_dir()).join(format!("{:016x}.json", h.finish())))
}

/// When the match was played, as far as we can tell. Demos don't store a date,
/// so this uses the file's time: the earlier of created and modified.
pub fn demo_date(demo: &Path) -> Option<chrono::DateTime<chrono::Local>> {
    let meta = std::fs::metadata(demo).ok()?;
    let t = match (meta.created().ok(), meta.modified().ok()) {
        (Some(c), Some(m)) => c.min(m),
        (c, m) => c.or(m)?,
    };
    Some(t.into())
}

/// Demo files in a folder (not recursive).
pub fn demos_in_folder(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_demo_path(p))
        .collect();
    v.sort();
    v
}

pub fn is_demo_path(p: &Path) -> bool {
    p.is_file() && aim_core::is_demo_file_name(&p.to_string_lossy())
}

/// Folders watched for new demos when nothing is configured yet: your
/// Downloads folder and CS2's own replays folder, if they exist.
pub fn default_watch_folders() -> Vec<PathBuf> {
    let mut v = Vec::new();
    // `download_dir` can be unset on Linux without xdg-user-dirs; fall back to ~/Downloads.
    if let Some(d) = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .filter(|d| d.is_dir())
    {
        v.push(d);
    }
    let replays = [
        r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\replays",
    ]
    .into_iter()
    .map(PathBuf::from)
    .chain(dirs::data_dir().map(|d| {
        d.join("Steam/steamapps/common/Counter-Strike Global Offensive/game/csgo/replays")
    }));
    v.extend(replays.filter(|p| p.is_dir()));
    v
}

/// Demo files in the watched folders that finished downloading (not touched
/// for a few seconds), are not already in the app, and weren't removed by you.
pub fn new_demos_in(folders: &[PathBuf], known: &[PathBuf], ignored: &[PathBuf]) -> Vec<PathBuf> {
    let settled = |p: &Path| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() >= 5)
    };
    folders
        .iter()
        .flat_map(|f| demos_in_folder(f))
        .filter(|p| !known.contains(p) && !ignored.contains(p) && settled(p))
        .collect()
}

/// Returns the analysed demo, from cache if possible. Slow on a cache miss: run off the UI thread.
pub fn load_or_analyze(demo: &Path) -> Result<DemoSummary> {
    let cache = cache_path(demo)?;
    if let Some(s) = std::fs::read(&cache)
        .ok()
        .and_then(|b| serde_json::from_slice::<DemoSummary>(&b).ok())
        .filter(|s| s.version == CACHE_VERSION)
    {
        return Ok(s);
    }

    let data = aim_core::parse_demo_file(demo)?;
    let summary = DemoSummary {
        version: CACHE_VERSION,
        map: data.map.clone(),
        score: data.score,
        teams: data.players.iter().map(|p| (p.steam_id, p.team)).collect(),
        players: aim_core::analyze_match(&data),
        heat: aim_core::heat::collect_heat(&data),
        deaths: aim_core::review::collect_deaths(&data),
    };
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&cache, serde_json::to_vec(&summary)?);
    }
    Ok(summary)
}
