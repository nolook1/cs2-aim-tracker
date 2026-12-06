//! Reads a CS2 `.dem` file into [`MatchData`] using the `source2-demo` crate.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use source2_demo::prelude::*;
use source2_demo::proto::CSvcMsgServerInfo;

use crate::model::*;

/// CS2 servers run at 64 ticks per second.
const DEFAULT_TICK_RATE: f32 = 64.0;

/// Parses a demo file from disk. Accepts plain `.dem` and zstd-compressed `.dem.zst`.
pub fn parse_demo_file(path: impl AsRef<Path>) -> Result<MatchData> {
    let path = path.as_ref();
    let mut bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zst"))
    {
        bytes = zstd::decode_all(bytes.as_slice()).context("decompressing .zst demo")?;
    }
    parse_demo_bytes(&bytes)
}

/// Parses a demo already loaded into memory.
pub fn parse_demo_bytes(bytes: &[u8]) -> Result<MatchData> {
    let mut parser = Parser::from_slice(bytes).context("not a valid CS2 demo")?;
    let collector = parser.add_observer(Collector::default());
    parser
        .run_to_end()
        .context("demo could not be parsed to the end")?;

    let info = parser.replay_info();
    let tick_rate = match (info.playback_ticks, info.playback_time) {
        (Some(ticks), Some(secs)) if ticks > 0 && secs > 0.0 => {
            let rate = ticks as f32 / secs;
            // Guard against odd headers: CS2 is 64 tick, older community demos 128.
            if (32.0..=140.0).contains(&rate) {
                rate
            } else {
                DEFAULT_TICK_RATE
            }
        }
        _ => DEFAULT_TICK_RATE,
    };

    let c = std::mem::take(&mut *collector.borrow_mut());
    let mut players: Vec<PlayerInfo> = c
        .players
        .into_iter()
        .map(|(steam_id, name)| PlayerInfo { steam_id, name })
        .collect();
    players.sort_by_key(|p| p.name.to_lowercase());

    Ok(MatchData {
        map: c.map,
        tick_rate,
        players,
        shots: c.shots,
        hits: c.hits,
        kills: c.kills,
    })
}

#[derive(Default)]
struct Collector {
    map: String,
    players: HashMap<SteamId, String>,
    shots: Vec<Shot>,
    hits: Vec<Hit>,
    kills: Vec<Kill>,
}

#[observer]
#[uses_game_events]
#[uses_entities]
impl Collector {
    #[on_message]
    fn on_server_info(&mut self, _ctx: &Context, msg: CSvcMsgServerInfo) -> ObserverResult {
        if let Some(map) = msg.map_name {
            self.map = map;
        }
        Ok(())
    }

    #[on_game_event]
    fn on_game_event(&mut self, ctx: &Context, ge: &GameEvent) -> ObserverResult {
        let name = ge.name();
        if !matches!(name, "weapon_fire" | "player_hurt" | "player_death") {
            return Ok(());
        }
        if is_warmup(ctx) {
            return Ok(());
        }
        let tick = ctx.tick();

        match name {
            "weapon_fire" => {
                let Some(shooter) = self.player_from_event(ctx, ge, "userid") else {
                    return Ok(());
                };
                let weapon = normalize_weapon(&get_string(ge, "weapon").unwrap_or_default());
                if is_gun(&weapon) {
                    self.shots.push(Shot {
                        tick,
                        shooter,
                        weapon,
                    });
                }
            }
            "player_hurt" => {
                let (Some(attacker), Some(victim)) = (
                    self.player_from_event(ctx, ge, "attacker"),
                    self.player_from_event(ctx, ge, "userid"),
                ) else {
                    return Ok(());
                };
                if attacker == victim {
                    return Ok(());
                }
                let weapon = normalize_weapon(&get_string(ge, "weapon").unwrap_or_default());
                if !is_gun(&weapon) {
                    return Ok(());
                }
                self.hits.push(Hit {
                    tick,
                    attacker,
                    victim,
                    weapon,
                    damage: get_i32(ge, "dmg_health").unwrap_or(0),
                    hitgroup: HitGroup::from_id(get_i32(ge, "hitgroup").unwrap_or(0)),
                });
            }
            "player_death" => {
                let (Some(attacker), Some(victim)) = (
                    self.player_from_event(ctx, ge, "attacker"),
                    self.player_from_event(ctx, ge, "userid"),
                ) else {
                    return Ok(());
                };
                if attacker == victim {
                    return Ok(());
                }
                self.kills.push(Kill {
                    tick,
                    attacker,
                    victim,
                    weapon: normalize_weapon(&get_string(ge, "weapon").unwrap_or_default()),
                    headshot: get_bool(ge, "headshot").unwrap_or(false),
                });
            }
            _ => {}
        }
        Ok(())
    }
}

impl Collector {
    /// In CS2 events, `userid` / `attacker` hold the player slot. The player's
    /// controller entity sits at index `slot + 1` and carries the Steam ID and name.
    fn player_from_event(&mut self, ctx: &Context, ge: &GameEvent, key: &str) -> Option<SteamId> {
        let slot = get_i32(ge, key)?;
        if !(0..=128).contains(&slot) {
            return None;
        }
        let controller = ctx.entities().get_by_index(slot as usize + 1).ok()?;
        let steam_id: u64 = controller.get_property("m_steamID").ok()?.try_into().ok()?;
        if steam_id == 0 {
            // Bots have no Steam ID; skip them rather than merge them all together.
            return None;
        }
        self.players.entry(steam_id).or_insert_with(|| {
            controller
                .get_property("m_iszPlayerName")
                .ok()
                .and_then(|v| v.try_into().ok())
                .unwrap_or_else(|| format!("Player {steam_id}"))
        });
        Some(steam_id)
    }
}

fn is_warmup(ctx: &Context) -> bool {
    ctx.entities()
        .get_by_class_name("CCSGameRulesProxy")
        .ok()
        .and_then(|e| e.get_property("m_pGameRules.m_bWarmupPeriod").ok())
        .and_then(|v| TryInto::<bool>::try_into(v).ok())
        .unwrap_or(false)
}

fn get_i32(ge: &GameEvent, key: &str) -> Option<i32> {
    ge.get_value(key).ok()?.try_into().ok()
}

fn get_bool(ge: &GameEvent, key: &str) -> Option<bool> {
    ge.get_value(key).ok()?.try_into().ok()
}

fn get_string(ge: &GameEvent, key: &str) -> Option<String> {
    ge.get_value(key).ok()?.try_into().ok()
}
