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
        .map(|(steam_id, name)| PlayerInfo {
            steam_id,
            name,
            team: c.teams.get(&steam_id).copied().unwrap_or_default(),
        })
        .collect();
    players.sort_by_key(|p| p.name.to_lowercase());

    Ok(MatchData {
        map: c.map,
        tick_rate,
        score: c.score,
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
    /// Latest known team per player.
    teams: HashMap<SteamId, Team>,
    score: Option<Score>,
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

    /// Records each player's team and the team scores. Run on every round end
    /// and once more when the demo ends, so we keep the last values even if
    /// entities are already gone at the very end.
    fn snapshot_teams(&mut self, ctx: &Context) {
        let mut score = Score::default();
        let mut found = false;
        for e in ctx.entities().iter() {
            match e.class().name() {
                "CCSTeam" => {
                    let num: i32 = prop(e, "m_iTeamNum").unwrap_or(0);
                    let pts: i32 = prop(e, "m_iScore").unwrap_or(0);
                    match Team::from_num(num) {
                        Team::T => (score.t, found) = (pts, true),
                        Team::Ct => (score.ct, found) = (pts, true),
                        Team::Unknown => {}
                    }
                }
                "CCSPlayerController" => {
                    let id: u64 = prop(e, "m_steamID").unwrap_or(0);
                    let team = Team::from_num(prop(e, "m_iTeamNum").unwrap_or(0));
                    if id != 0 && team != Team::Unknown {
                        self.teams.insert(id, team);
                    }
                }
                _ => {}
            }
        }
        if found {
            self.score = Some(score);
        }
    }

    #[on_stop]
    fn on_stop(&mut self, ctx: &Context) -> ObserverResult {
        self.snapshot_teams(ctx);
        Ok(())
    }

    #[on_game_event]
    fn on_game_event(&mut self, ctx: &Context, ge: &GameEvent) -> ObserverResult {
        let name = ge.name();
        if matches!(
            name,
            "round_end" | "round_officially_ended" | "cs_win_panel_match"
        ) {
            self.snapshot_teams(ctx);
            return Ok(());
        }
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

fn prop<T>(e: &Entity, name: &str) -> Option<T>
where
    for<'a> &'a FieldValue: TryInto<T>,
{
    e.get_property(name).ok()?.try_into().ok()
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
