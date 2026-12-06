//! Reads a CS2 `.dem` file into [`MatchData`] using the `source2-demo` crate.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use source2_demo::prelude::*;
use source2_demo::proto::CSvcMsgServerInfo;

use crate::model::*;

/// CS2 servers run at 64 ticks per second.
const DEFAULT_TICK_RATE: f32 = 64.0;

/// Parses a demo file from disk. Accepts plain `.dem` and compressed
/// `.dem.zst` / `.dem.gz` (how FACEIT and other sites serve them).
pub fn parse_demo_file(path: impl AsRef<Path>) -> Result<MatchData> {
    let path = path.as_ref();
    let mut bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "zst" => {
            bytes = zstd::decode_all(bytes.as_slice()).context("decompressing .zst demo")?;
        }
        "gz" => {
            let mut out = Vec::new();
            std::io::Read::read_to_end(
                &mut flate2::read::GzDecoder::new(bytes.as_slice()),
                &mut out,
            )
            .context("decompressing .gz demo")?;
            bytes = out;
        }
        _ => {}
    }
    parse_demo_bytes(&bytes)
}

/// True for file names the app can read: `.dem`, `.dem.zst`, `.dem.gz`.
pub fn is_demo_file_name(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".dem") || n.ends_with(".dem.zst") || n.ends_with(".dem.gz")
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
        blinds: c.blinds,
        rounds: c.rounds,
        other_hits: c.other_hits,
        nades: c.nades,
        bomb: c.bomb,
        frames: std::sync::Arc::new(c.frames),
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
    blinds: Vec<Blind>,
    rounds: Vec<Round>,
    other_hits: Vec<OtherHit>,
    nades: Vec<Nade>,
    /// Smokes and fires still burning, by grenade entity id -> index in `nades`.
    open_nades: HashMap<i32, usize>,
    bomb: Vec<BombEvent>,
    /// Molotovs thrown and not yet burning: (thrower, tick). Fires don't say
    /// who started them, so they're matched to throws in order.
    molotov_throws: Vec<(SteamId, u32)>,
    frames: Vec<Frame>,
    /// Tick the current round went live (freeze time ended), if one is running.
    live_since: Option<u32>,
    /// Score when the current round started, to tell who won it.
    score_at_start: Option<Score>,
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

    #[on_tick_end]
    fn on_tick_end(&mut self, ctx: &Context) -> ObserverResult {
        if self.live_since.is_some() && !is_warmup(ctx) {
            self.sample_players(ctx);
        }
        Ok(())
    }

    #[on_stop]
    fn on_stop(&mut self, ctx: &Context) -> ObserverResult {
        self.snapshot_teams(ctx);
        self.end_round(ctx);
        Ok(())
    }

    #[on_game_event]
    fn on_game_event(&mut self, ctx: &Context, ge: &GameEvent) -> ObserverResult {
        let name = ge.name();
        match name {
            "round_freeze_end" => {
                self.end_round(ctx);
                self.snapshot_teams(ctx);
                if !is_warmup(ctx) {
                    self.live_since = Some(ctx.tick());
                    self.score_at_start = self.score;
                }
                return Ok(());
            }
            "round_officially_ended" | "cs_win_panel_match" => {
                self.snapshot_teams(ctx);
                self.end_round(ctx);
                return Ok(());
            }
            "weapon_fire" | "player_hurt" | "player_death" | "player_blind" => {}
            "smokegrenade_detonate" | "inferno_startburn" | "flashbang_detonate"
            | "hegrenade_detonate" | "smokegrenade_expired" | "inferno_expire"
            | "bomb_planted" | "bomb_defused" | "bomb_exploded" => {}
            _ => return Ok(()),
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
                if matches!(weapon.as_str(), "molotov" | "incgrenade") {
                    self.molotov_throws.push((shooter, tick));
                }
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
                    self.other_hits.push(OtherHit {
                        tick,
                        attacker,
                        victim,
                        weapon,
                        damage: get_i32(ge, "dmg_health").unwrap_or(0),
                    });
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
                let assister = self.player_from_event(ctx, ge, "assister").unwrap_or(0);
                self.kills.push(Kill {
                    tick,
                    attacker,
                    victim,
                    weapon: normalize_weapon(&get_string(ge, "weapon").unwrap_or_default()),
                    headshot: get_bool(ge, "headshot").unwrap_or(false),
                    wallbang: get_i32(ge, "penetrated").unwrap_or(0) > 0,
                    through_smoke: get_bool(ge, "thrusmoke").unwrap_or(false),
                    noscope: get_bool(ge, "noscope").unwrap_or(false),
                    attacker_blind: get_bool(ge, "attackerblind").unwrap_or(false),
                    attacker_in_air: get_bool(ge, "attackerinair").unwrap_or(false),
                    victim_place: place_of(ctx, ge, "userid"),
                    attacker_place: place_of(ctx, ge, "attacker"),
                    assister,
                    flash_assist: get_bool(ge, "assistedflash").unwrap_or(false),
                    victim_nades: nades_carried(ctx, ge, "userid"),
                });
            }
            "player_blind" => {
                let Some(victim) = self.player_from_event(ctx, ge, "userid") else {
                    return Ok(());
                };
                let seconds: f32 = ge
                    .get_value("blind_duration")
                    .ok()
                    .and_then(|v| v.try_into().ok())
                    .unwrap_or(0.0);
                let attacker = self.player_from_event(ctx, ge, "attacker").unwrap_or(0);
                self.blinds.push(Blind {
                    tick,
                    victim,
                    seconds,
                    attacker,
                });
            }
            "smokegrenade_detonate" | "inferno_startburn" | "flashbang_detonate"
            | "hegrenade_detonate" => {
                let kind = match name {
                    "smokegrenade_detonate" => NadeKind::Smoke,
                    "inferno_startburn" => NadeKind::Fire,
                    "flashbang_detonate" => NadeKind::Flash,
                    _ => NadeKind::He,
                };
                let (Some(x), Some(y), Some(z)) =
                    (get_f32(ge, "x"), get_f32(ge, "y"), get_f32(ge, "z"))
                else {
                    return Ok(());
                };
                let mut thrower = self.player_from_event(ctx, ge, "userid").unwrap_or(0);
                if thrower == 0 && kind == NadeKind::Fire {
                    // Molotovs fly for up to ~2 s (they burst in the air after that).
                    self.molotov_throws.retain(|&(_, t)| tick.saturating_sub(t) <= 64 * 4);
                    if !self.molotov_throws.is_empty() {
                        thrower = self.molotov_throws.remove(0).0;
                    }
                }
                if matches!(kind, NadeKind::Smoke | NadeKind::Fire) {
                    if let Some(id) = get_i32(ge, "entityid") {
                        self.open_nades.insert(id, self.nades.len());
                    }
                }
                // Smokes last ~18 s and fires ~7 s unless we see them end sooner.
                let secs = match kind {
                    NadeKind::Smoke => 18.0,
                    NadeKind::Fire => 7.0,
                    _ => 0.0,
                };
                self.nades.push(Nade {
                    tick,
                    end_tick: tick + (secs * 64.0) as u32,
                    kind,
                    pos: [x, y, z],
                    thrower,
                });
            }
            "smokegrenade_expired" | "inferno_expire" => {
                if let Some(i) = get_i32(ge, "entityid").and_then(|id| self.open_nades.remove(&id)) {
                    self.nades[i].end_tick = tick;
                }
            }
            "bomb_planted" | "bomb_defused" | "bomb_exploded" => {
                let kind = match name {
                    "bomb_planted" => BombKind::Planted,
                    "bomb_defused" => BombKind::Defused,
                    _ => BombKind::Exploded,
                };
                let pos = match kind {
                    BombKind::Exploded => self
                        .bomb
                        .iter()
                        .rev()
                        .find(|b| b.kind == BombKind::Planted)
                        .and_then(|b| b.pos),
                    _ => self.player_from_event(ctx, ge, "userid").and_then(|id| {
                        self.frames
                            .last()
                            .and_then(|f| f.players.iter().find(|p| p.id == id))
                            .map(|p| p.pos)
                    }),
                };
                self.bomb.push(BombEvent { tick, kind, pos });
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
        let steam_id: u64 = prop(controller, "m_steamID")?;
        if steam_id == 0 {
            // Bots have no Steam ID; skip them rather than merge them all together.
            return None;
        }
        self.players.entry(steam_id).or_insert_with(|| {
            prop(controller, "m_iszPlayerName").unwrap_or_else(|| format!("Player {steam_id}"))
        });
        Some(steam_id)
    }

    /// Records position and view angles of every living player.
    fn sample_players(&mut self, ctx: &Context) {
        let mut players = Vec::with_capacity(10);
        for c in ctx.entities().iter() {
            if c.class().name() != "CCSPlayerController" {
                continue;
            }
            if !prop::<bool>(c, "m_bPawnIsAlive").unwrap_or(false) {
                continue;
            }
            let Some(id) = prop::<u64>(c, "m_steamID").filter(|&id| id != 0) else {
                continue;
            };
            let Some(handle) = prop::<usize>(c, "m_hPlayerPawn") else {
                continue;
            };
            let Ok(pawn) = ctx.entities().get_by_handle(handle) else {
                continue;
            };
            let slot = c.index().saturating_sub(1).min(255) as u8;
            if let Some(s) = pawn_state(pawn, id, slot) {
                players.push(s);
            }
        }
        if !players.is_empty() {
            self.frames.push(Frame {
                tick: ctx.tick(),
                players,
            });
        }
    }

    /// Closes the running round, working out the winner from the score change.
    fn end_round(&mut self, ctx: &Context) {
        let Some(start) = self.live_since.take() else {
            return;
        };
        let winner = match (self.score_at_start, self.score) {
            (Some(a), Some(b)) if b.t > a.t => Team::T,
            (Some(a), Some(b)) if b.ct > a.ct => Team::Ct,
            _ => Team::Unknown,
        };
        self.rounds.push(Round {
            start_tick: start,
            end_tick: ctx.tick(),
            winner,
        });
    }

    /// Records each player's team and the team scores. Run at round changes
    /// and once more when the demo ends.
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
}

/// The map callout (e.g. "BombsiteA") where the player in an event's slot is.
fn place_of(ctx: &Context, ge: &GameEvent, key: &str) -> String {
    (|| {
        let slot = get_i32(ge, key)?;
        let controller = ctx.entities().get_by_index(slot as usize + 1).ok()?;
        let handle: usize = prop(controller, "m_hPlayerPawn")?;
        let pawn = ctx.entities().get_by_handle(handle).ok()?;
        prop::<String>(pawn, "m_szLastPlaceName")
    })()
    .unwrap_or_default()
}

/// How many grenades the player in an event's slot is carrying.
fn nades_carried(ctx: &Context, ge: &GameEvent, key: &str) -> u8 {
    (|| {
        let slot = get_i32(ge, key)?;
        let controller = ctx.entities().get_by_index(slot as usize + 1).ok()?;
        let handle: usize = prop(controller, "m_hPlayerPawn")?;
        let pawn = ctx.entities().get_by_handle(handle).ok()?;
        let mut n = 0u8;
        for i in 0..16 {
            let Some(wh) = prop::<usize>(pawn, &format!("m_pWeaponServices.m_hMyWeapons.{i:04}"))
            else {
                break;
            };
            if let Ok(w) = ctx.entities().get_by_handle(wh) {
                if matches!(
                    w.class().name(),
                    "CFlashbang"
                        | "CSmokeGrenade"
                        | "CHEGrenade"
                        | "CMolotovGrenade"
                        | "CIncendiaryGrenade"
                        | "CDecoyGrenade"
                ) {
                    n += 1;
                }
            }
        }
        Some(n)
    })()
    .unwrap_or(0)
}

/// Source 2 stores positions as a 512-unit grid cell plus an offset inside it.
fn coord(cell: u32, offset: f32) -> f32 {
    cell as f32 * 512.0 - 16384.0 + offset
}

fn pawn_state(pawn: &Entity, id: SteamId, slot: u8) -> Option<PlayerState> {
    const O: &str = "CBodyComponent.m_skeletonInstance.m_vecOrigin.";
    let get_coord = |axis: &str| -> Option<f32> {
        let cell: u32 = prop(pawn, &format!("{O}m_cell{axis}"))?;
        let off: f32 = prop(pawn, &format!("{O}m_vec{axis}"))?;
        Some(coord(cell, off))
    };
    let pos = [get_coord("X")?, get_coord("Y")?, get_coord("Z")?];
    let angles = match pawn.get_property("m_angEyeAngles").ok()? {
        FieldValue::Vector3D(v) => *v,
        _ => return None,
    };
    // source2-demo 0.6 decodes these angles shifted by 180° on both axes
    // (checked against where hits landed), so shift them back.
    let pitch = wrap_degrees(angles[0] - 180.0);
    let yaw = wrap_degrees(angles[1] - 180.0);
    let flags: u32 = prop(pawn, "m_fFlags").unwrap_or(1);
    Some(PlayerState {
        id,
        team: Team::from_num(prop(pawn, "m_iTeamNum").unwrap_or(0)),
        pos,
        pitch,
        yaw,
        on_ground: flags & 1 != 0,
        duck: prop(pawn, "m_pMovementServices.m_flDuckAmount").unwrap_or(0.0),
        slot,
        spotted_by: {
            let lo: u32 = prop(pawn, "m_entitySpottedState.m_bSpottedByMask.0000").unwrap_or(0);
            let hi: u32 = prop(pawn, "m_entitySpottedState.m_bSpottedByMask.0001").unwrap_or(0);
            (hi as u64) << 32 | lo as u64
        },
        health: prop::<i32>(pawn, "m_iHealth").unwrap_or(100).clamp(0, 100) as u8,
        equip: prop::<u32>(pawn, "m_unCurrentEquipmentValue").unwrap_or(0).min(u16::MAX as u32) as u16,
    })
}

/// Maps an angle into -180..180.
pub fn wrap_degrees(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

fn is_warmup(ctx: &Context) -> bool {
    ctx.entities()
        .get_by_class_name("CCSGameRulesProxy")
        .ok()
        .and_then(|e| prop(e, "m_pGameRules.m_bWarmupPeriod"))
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

fn get_f32(ge: &GameEvent, key: &str) -> Option<f32> {
    ge.get_value(key).ok().and_then(|v| v.try_into().ok())
}

fn get_bool(ge: &GameEvent, key: &str) -> Option<bool> {
    ge.get_value(key).ok()?.try_into().ok()
}

fn get_string(ge: &GameEvent, key: &str) -> Option<String> {
    ge.get_value(key).ok()?.try_into().ok()
}
