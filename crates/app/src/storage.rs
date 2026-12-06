//! Saves settings and per-demo results so demos are only parsed once.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use aim_core::PlayerAimStats;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Bump when the analysis changes so old cached results are recomputed.
const CACHE_VERSION: u32 = 2;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// The Steam ID of the player using the app.
    pub me: Option<u64>,
    /// Demos the user added, in the order they were added.
    pub demos: Vec<PathBuf>,
}

/// What we keep for one analysed demo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DemoSummary {
    pub version: u32,
    pub map: String,
    pub players: Vec<PlayerAimStats>,
}

fn app_dir(base: Option<PathBuf>) -> PathBuf {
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
        players: aim_core::analyze_match(&data),
    };
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&cache, serde_json::to_vec(&summary)?);
    }
    Ok(summary)
}
