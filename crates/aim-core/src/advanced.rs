//! Analyses that need per-tick positions and view angles: crosshair placement,
//! time to damage, movement while shooting, flicks, duels, range and pressure.
//!
//! Demos don't say what a player could actually see (there's no map geometry
//! here), so the "first contact" moments below are approximations and the
//! app labels them that way.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::metrics::Ratio;
use crate::model::*;

/// Histogram with fixed-width bins; the last bin also holds everything above it.
/// Stored as plain counts so matches can be merged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Hist {
    pub bins: Vec<u32>,
}

impl Hist {
    pub fn add(&mut self, value: f32, width: f32, max_bins: usize) {
        let i = ((value.max(0.0) / width) as usize).min(max_bins - 1);
        if self.bins.len() < max_bins {
            self.bins.resize(max_bins, 0);
        }
        self.bins[i] += 1;
    }

    pub fn merge(&mut self, o: &Hist) {
        if self.bins.len() < o.bins.len() {
            self.bins.resize(o.bins.len(), 0);
        }
        for (a, b) in self.bins.iter_mut().zip(&o.bins) {
            *a += b;
        }
    }

    pub fn count(&self) -> u32 {
        self.bins.iter().sum()
    }

    /// Median, using the middle of the bin it falls in.
    pub fn median(&self, width: f32) -> Option<f32> {
        let n = self.count();
        if n == 0 {
            return None;
        }
        let mut seen = 0;
        for (i, b) in self.bins.iter().enumerate() {
            seen += b;
            if seen * 2 >= n {
                return Some((i as f32 + 0.5) * width);
            }
        }
        None
    }
}

/// Bin widths and counts for the histograms below.
pub const PLACEMENT_BIN_DEG: f32 = 0.5;
const PLACEMENT_BINS: usize = 120;
pub const TTD_BIN_MS: f32 = 25.0;
const TTD_BINS: usize = 80;
pub const TTK_BIN_MS: f32 = 50.0;
const TTK_BINS: usize = 60;

/// Range buckets in game units (1 unit ≈ 2.54 cm): close < 500, mid < 1200, long beyond.
pub const RANGE_LIMITS: [f32; 2] = [500.0, 1200.0];
pub const RANGE_LABELS: [&str; 3] = ["Close (<13 m)", "Mid (13–30 m)", "Long (>30 m)"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AdvancedCounts {
    /// Degrees between crosshair and enemy head just before you reacted.
    pub placement: Hist,
    /// Vertical (too high / low) and horizontal parts of the placement error.
    pub placement_vertical: Hist,
    pub placement_horizontal: Hist,
    /// Ms from the enemy coming into view to your first damage.
    pub time_to_damage: Hist,

    /// First bullets fired while moving too fast to be accurate (`hits` = moving).
    pub moving_first_bullets: Ratio,
    /// First-bullet accuracy while standing still / while moving.
    pub still_accuracy: Ratio,
    pub moving_accuracy: Ratio,

    /// First-bullet accuracy by how far the crosshair moved in the 150 ms before.
    pub preaim_accuracy: Ratio,
    pub adjust_accuracy: Ratio,
    pub flick_accuracy: Ratio,

    pub opening_duels: Ratio,
    pub clutches_1v1: Ratio,
    /// Ms from your first hit on an enemy to the kill.
    pub time_to_kill: Hist,
    pub bullets_per_kill_sum: u32,
    pub bullets_per_kill_n: u32,

    /// Accuracy at close / mid / long range.
    pub range_accuracy: [Ratio; 3],

    /// Accuracy while flashed, within 1.5 s of taking damage, and in the air.
    pub flashed_accuracy: Ratio,
    pub hurt_accuracy: Ratio,
    pub airborne_accuracy: Ratio,

    /// Your deaths where a teammate was in position to trade (`total`),
    /// and how many of those they did trade within 3 s (`hits`).
    pub deaths_traded: Ratio,
    /// All your deaths (`total`) and how many had a teammate in position (`hits`).
    pub deaths_covered: Ratio,
    /// Teammate deaths you were in position to trade (`total`), and how many you traded (`hits`).
    pub trades_made: Ratio,
    /// Deaths per map callout, keyed `map|place` (`hits` = no teammate in position).
    pub deaths_by_place: BTreeMap<String, Ratio>,
    /// Kills per map callout where you stood, keyed `map|place`.
    pub kills_by_place: BTreeMap<String, u32>,

    pub wallbang_kills: u32,
    pub smoke_kills: u32,
    pub noscope_kills: u32,
    pub blind_kills: u32,
    pub air_kills: u32,
}

impl AdvancedCounts {
    pub fn merge(&mut self, o: &AdvancedCounts) {
        self.placement.merge(&o.placement);
        self.placement_vertical.merge(&o.placement_vertical);
        self.placement_horizontal.merge(&o.placement_horizontal);
        self.time_to_damage.merge(&o.time_to_damage);
        self.moving_first_bullets.merge(&o.moving_first_bullets);
        self.still_accuracy.merge(&o.still_accuracy);
        self.moving_accuracy.merge(&o.moving_accuracy);
        self.preaim_accuracy.merge(&o.preaim_accuracy);
        self.adjust_accuracy.merge(&o.adjust_accuracy);
        self.flick_accuracy.merge(&o.flick_accuracy);
        self.opening_duels.merge(&o.opening_duels);
        self.clutches_1v1.merge(&o.clutches_1v1);
        self.time_to_kill.merge(&o.time_to_kill);
        self.bullets_per_kill_sum += o.bullets_per_kill_sum;
        self.bullets_per_kill_n += o.bullets_per_kill_n;
        for (a, b) in self.range_accuracy.iter_mut().zip(&o.range_accuracy) {
            a.merge(b);
        }
        self.flashed_accuracy.merge(&o.flashed_accuracy);
        self.hurt_accuracy.merge(&o.hurt_accuracy);
        self.airborne_accuracy.merge(&o.airborne_accuracy);
        self.deaths_traded.merge(&o.deaths_traded);
        self.trades_made.merge(&o.trades_made);
        self.deaths_covered.merge(&o.deaths_covered);
        for (k, v) in &o.deaths_by_place {
            self.deaths_by_place.entry(k.clone()).or_default().merge(v);
        }
        for (k, v) in &o.kills_by_place {
            *self.kills_by_place.entry(k.clone()).or_default() += v;
        }
        self.wallbang_kills += o.wallbang_kills;
        self.smoke_kills += o.smoke_kills;
        self.noscope_kills += o.noscope_kills;
        self.blind_kills += o.blind_kills;
        self.air_kills += o.air_kills;
    }

    pub fn placement_deg(&self) -> Option<f32> {
        self.placement.median(PLACEMENT_BIN_DEG)
    }

    /// Median vertical and horizontal parts of the placement error, in degrees.
    pub fn placement_split(&self) -> Option<(f32, f32)> {
        Some((
            self.placement_vertical.median(PLACEMENT_BIN_DEG)?,
            self.placement_horizontal.median(PLACEMENT_BIN_DEG)?,
        ))
    }

    pub fn time_to_damage_ms(&self) -> Option<f32> {
        self.time_to_damage.median(TTD_BIN_MS)
    }

    pub fn time_to_kill_ms(&self) -> Option<f32> {
        self.time_to_kill.median(TTK_BIN_MS)
    }

    pub fn bullets_per_kill(&self) -> Option<f32> {
        (self.bullets_per_kill_n > 0)
            .then(|| self.bullets_per_kill_sum as f32 / self.bullets_per_kill_n as f32)
    }
}

/// Window for the flick measurement.
const FLICK_SECS: f32 = 0.15;
/// A death counts as traded if the killer dies within this time.
const TRADE_SECS: f32 = 3.0;
/// A player can trade if they see the killer in the trade window, or are this
/// close to them (about 12 m) when the kill happens.
const TRADE_RANGE: f32 = 500.0;
/// Hits on the same enemy closer together than this belong to one fight.
const ENGAGEMENT_GAP_SECS: f32 = 5.0;
/// How far back we look for the enemy entering view.
const CONTACT_LOOKBACK_SECS: f32 = 2.0;

/// Start of the stretch in which `me` could see `enemy`, ending at `end`.
/// `None` if they weren't visible near `end`, or were visible for the whole
/// look-back window (then we can't tell when contact began).
pub(crate) fn contact_tick(
    data: &MatchData,
    me: SteamId,
    enemy: SteamId,
    end: u32,
    lookback: u32,
) -> Option<u32> {
    /// Short gaps in visibility (a few ticks) don't end the stretch.
    const MAX_GAP: u32 = 16;
    let mut earliest = None;
    let mut last_seen = None;
    for back in 0..=lookback {
        let t = end.checked_sub(back)?;
        let (Some(a), Some(b)) = (data.state_at(t, me), data.state_at(t, enemy)) else {
            break;
        };
        if b.seen_by(a) {
            earliest = Some(t);
            last_seen = Some(t);
        } else if last_seen.map_or(back > MAX_GAP, |s| s - t > MAX_GAP) {
            break;
        }
        if back == lookback && last_seen.is_some_and(|s| s - t <= MAX_GAP) {
            return None;
        }
    }
    earliest
}

/// The team a player was on around `tick` (looking back up to a second).
pub(crate) fn team_near(data: &MatchData, id: SteamId, tick: u32) -> Option<Team> {
    (0..=64u32).find_map(|back| {
        let t = tick.checked_sub(back)?;
        data.state_at(t, id).map(|s| s.team)
    })
}

/// Could `who` realistically trade a kill by `killer` at `tick`? They must be
/// alive and either near the killer or see them before the trade window ends.
pub(crate) fn could_trade(data: &MatchData, who: SteamId, killer: SteamId, tick: u32) -> bool {
    let window = (TRADE_SECS * data.tick_rate).round() as u32;
    let near = data
        .state_at(tick, who)
        .zip(data.state_at(tick, killer))
        .is_some_and(|(w, k)| distance(w, k) <= TRADE_RANGE);
    near || (tick..=tick + window).step_by(2).any(|t| {
        match (data.state_at(t, who), data.state_at(t, killer)) {
            (Some(w), Some(k)) => k.seen_by(w),
            _ => false,
        }
    })
}

/// Did a teammate of the victim kill the killer within the trade window?
pub(crate) fn death_traded(data: &MatchData, k: &Kill) -> bool {
    let window = (TRADE_SECS * data.tick_rate).round() as u32;
    let Some(team) = team_near(data, k.victim, k.tick) else {
        return false;
    };
    data.kills.iter().any(|t| {
        t.victim == k.attacker
            && t.tick >= k.tick
            && t.tick - k.tick <= window
            && t.attacker != k.victim
            && team_near(data, t.attacker, t.tick) == Some(team)
    })
}

/// Was a teammate of the victim in position to trade this death?
pub(crate) fn death_covered(data: &MatchData, k: &Kill) -> bool {
    let Some(team) = team_near(data, k.victim, k.tick) else {
        return false;
    };
    data.frame_at(k.tick).is_some_and(|f| {
        f.players.iter().any(|p| {
            p.id != k.victim && p.team == team && could_trade(data, p.id, k.attacker, k.tick)
        })
    })
}

/// Pitch/yaw (degrees, Source convention: positive pitch looks down) from `from` to `to`.
fn angles_to(from: [f32; 3], to: [f32; 3]) -> (f32, f32) {
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let yaw = dy.atan2(dx).to_degrees();
    let pitch = -dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees();
    (pitch, yaw)
}

fn wrap(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

fn dir(pitch: f32, yaw: f32) -> [f32; 3] {
    let (p, y) = (pitch.to_radians(), yaw.to_radians());
    [p.cos() * y.cos(), p.cos() * y.sin(), -p.sin()]
}

/// Angle in degrees between two view directions.
fn angle_between(a: (f32, f32), b: (f32, f32)) -> f32 {
    let (u, v) = (dir(a.0, a.1), dir(b.0, b.1));
    let dot = (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0);
    dot.acos().to_degrees()
}

/// Crosshair error from `a` to `b`'s head: (total, vertical, horizontal) in degrees.
pub(crate) fn aim_error(a: &PlayerState, b: &PlayerState) -> (f32, f32, f32) {
    let (tp, ty) = angles_to(a.eye(), b.eye());
    let total = angle_between((a.pitch, a.yaw), (tp, ty));
    (total, wrap(a.pitch - tp).abs(), wrap(a.yaw - ty).abs())
}

fn distance(a: &PlayerState, b: &PlayerState) -> f32 {
    let d: f32 = (0..3).map(|i| (a.pos[i] - b.pos[i]).powi(2)).sum();
    d.sqrt()
}

fn is_sniper(weapon: &str) -> bool {
    matches!(weapon, "awp" | "ssg08" | "scar20" | "g3sg1")
}

/// Speed above which a shot counts as "moving" (roughly where weapons lose accuracy).
pub(crate) fn moving_threshold(weapon: &str) -> f32 {
    if is_sniper(weapon) {
        50.0
    } else {
        80.0
    }
}

/// What `metrics` already worked out about one player's shots.
pub struct ShotInfo<'a> {
    pub shots: &'a [&'a Shot],
    pub hit: &'a [bool],
    /// Index of the first shot of the burst each shot belongs to.
    pub burst_start: &'a [usize],
}

pub fn analyze_player(data: &MatchData, me: SteamId, info: &ShotInfo) -> AdvancedCounts {
    let mut out = AdvancedCounts::default();
    let rate = data.tick_rate;
    let ticks = |secs: f32| (secs * rate).round() as u32;
    let ms = |t: u32| t as f32 * 1000.0 / rate;

    let my_hits: Vec<&Hit> = data.hits.iter().filter(|h| h.attacker == me).collect();
    let hurt_ticks: Vec<u32> = data
        .hits
        .iter()
        .filter(|h| h.victim == me)
        .map(|h| h.tick)
        .collect();
    let my_blinds: Vec<&Blind> = data
        .blinds
        .iter()
        .filter(|b| b.victim == me && b.seconds >= 1.0)
        .collect();

    // --- Per shot: movement, flicks, range, pressure ---
    for (i, shot) in info.shots.iter().enumerate() {
        let hit = info.hit[i];
        let Some(state) = data.state_at(shot.tick, me) else {
            continue;
        };
        let first_bullet = info.burst_start[i] == i;

        if !state.on_ground {
            out.airborne_accuracy.add(hit);
        }
        if my_blinds
            .iter()
            .any(|b| shot.tick >= b.tick && shot.tick <= b.tick + ticks(b.seconds * 0.6))
        {
            out.flashed_accuracy.add(hit);
        }
        if hurt_ticks
            .iter()
            .any(|&t| t <= shot.tick && shot.tick - t <= ticks(1.5))
        {
            out.hurt_accuracy.add(hit);
        }

        // Range: distance to the enemy closest to the crosshair.
        if let Some(frame) = data.frame_at(shot.tick) {
            let target = frame
                .players
                .iter()
                .filter(|p| p.team != state.team && p.team != Team::Unknown)
                .map(|p| (aim_error(state, p).0, distance(state, p)))
                .filter(|(err, _)| *err <= 10.0)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, dist)) = target {
                let bucket = RANGE_LIMITS.iter().filter(|&&l| dist >= l).count();
                out.range_accuracy[bucket].add(hit);
            }
        }

        if !first_bullet || crate::model::is_shotgun(&shot.weapon) {
            continue;
        }

        // Movement: horizontal speed over the last 2 ticks.
        if state.on_ground {
            let prev_frame = data.frame_at(shot.tick.saturating_sub(2));
            let prev =
                prev_frame.and_then(|f| f.players.iter().find(|p| p.id == me).map(|p| (f.tick, p)));
            if let Some((prev_tick, prev)) = prev {
                let d = ((state.pos[0] - prev.pos[0]).powi(2)
                    + (state.pos[1] - prev.pos[1]).powi(2))
                .sqrt();
                let dt = shot.tick.saturating_sub(prev_tick).max(1) as f32 / rate;
                let moving = d / dt > moving_threshold(&shot.weapon);
                out.moving_first_bullets.add(moving);
                if moving {
                    out.moving_accuracy.add(hit);
                } else {
                    out.still_accuracy.add(hit);
                }
            }
        }

        // Flick: how far the crosshair travelled just before the shot.
        if let Some(before) = data.state_at(shot.tick.saturating_sub(ticks(FLICK_SECS)), me) {
            let moved = angle_between((before.pitch, before.yaw), (state.pitch, state.yaw));
            match moved {
                m if m < 2.0 => out.preaim_accuracy.add(hit),
                m if m < 8.0 => out.adjust_accuracy.add(hit),
                _ => out.flick_accuracy.add(hit),
            }
        }
    }

    // --- Engagements: first hit on an enemy after a quiet spell ---
    let gap = ticks(ENGAGEMENT_GAP_SECS);
    for (n, h) in my_hits.iter().enumerate() {
        let new_fight = !my_hits[..n]
            .iter()
            .any(|p| p.victim == h.victim && h.tick - p.tick <= gap);
        if !new_fight {
            continue;
        }
        // The shot that landed this hit, and the start of its burst.
        let Some(si) = info.shots.iter().rposition(|s| s.tick <= h.tick) else {
            continue;
        };
        if h.tick - info.shots[si].tick > 2 {
            continue;
        }
        let first_shot = info.shots[info.burst_start[si]].tick;

        // When did the enemy come into view? Uses the game's own line-of-sight
        // flag (what the radar uses), so walls count but smokes may not.
        let Some(contact) =
            contact_tick(data, me, h.victim, first_shot, ticks(CONTACT_LOOKBACK_SECS))
        else {
            continue;
        };

        // Crosshair placement: how far off their head you were when they appeared.
        if let (Some(a), Some(b)) = (data.state_at(contact, me), data.state_at(contact, h.victim)) {
            let (total, vert, horiz) = aim_error(a, b);
            out.placement.add(total, PLACEMENT_BIN_DEG, PLACEMENT_BINS);
            out.placement_vertical
                .add(vert, PLACEMENT_BIN_DEG, PLACEMENT_BINS);
            out.placement_horizontal
                .add(horiz, PLACEMENT_BIN_DEG, PLACEMENT_BINS);
        }

        out.time_to_damage
            .add(ms(h.tick - contact), TTD_BIN_MS, TTD_BINS);
    }

    // --- Kills: time to kill, bullets per kill, special kills ---
    for k in data.kills.iter().filter(|k| k.attacker == me) {
        out.wallbang_kills += k.wallbang as u32;
        out.smoke_kills += k.through_smoke as u32;
        out.noscope_kills += k.noscope as u32;
        out.blind_kills += k.attacker_blind as u32;
        out.air_kills += k.attacker_in_air as u32;

        if !is_gun(&k.weapon) {
            continue;
        }
        // Walk back through hits on this victim while they're part of one fight.
        let mut first_hit = None;
        for h in my_hits
            .iter()
            .rev()
            .filter(|h| h.victim == k.victim && h.tick <= k.tick)
        {
            match first_hit {
                None if k.tick - h.tick <= gap => first_hit = Some(h.tick),
                Some(t) if t - h.tick <= gap => first_hit = Some(h.tick),
                _ => break,
            }
        }
        let Some(first_hit) = first_hit else { continue };
        out.time_to_kill
            .add(ms(k.tick - first_hit), TTK_BIN_MS, TTK_BINS);

        if let Some(si) = info.shots.iter().rposition(|s| s.tick <= first_hit) {
            let start = info.shots[info.burst_start[si]].tick;
            let bullets = info
                .shots
                .iter()
                .filter(|s| s.tick >= start && s.tick <= k.tick)
                .count() as u32;
            if bullets > 0 {
                out.bullets_per_kill_sum += bullets;
                out.bullets_per_kill_n += 1;
            }
        }
    }

    // --- Trades and where you die ---
    let window = ticks(TRADE_SECS);
    let team_of = |id: SteamId, tick: u32| team_near(data, id, tick);
    let my_team = |tick: u32| team_of(me, tick);
    let key = |place: &str| {
        let place = if place.is_empty() { "Unknown" } else { place };
        format!("{}|{}", data.map, place)
    };
    let could_trade = |who: SteamId, killer: SteamId, tick: u32| could_trade(data, who, killer, tick);
    for k in &data.kills {
        if k.victim == me {
            if my_team(k.tick).is_none() {
                continue;
            }
            let traded = death_traded(data, k);
            let covered = traded || death_covered(data, k);
            out.deaths_covered.add(covered);
            if covered {
                out.deaths_traded.add(traded);
            }
            out.deaths_by_place
                .entry(key(&k.victim_place))
                .or_default()
                .add(!covered);
        } else if k.attacker == me {
            *out.kills_by_place
                .entry(key(&k.attacker_place))
                .or_default() += 1;
        } else if data.state_at(k.tick, me).is_some() {
            // A teammate died while you were alive: did you trade them?
            let (Some(team), Some(victim_team)) = (my_team(k.tick), team_of(k.victim, k.tick))
            else {
                continue;
            };
            if team != victim_team {
                continue;
            }
            let traded = data.kills.iter().any(|t| {
                t.attacker == me
                    && t.victim == k.attacker
                    && t.tick >= k.tick
                    && t.tick - k.tick <= window
            });
            if traded || could_trade(me, k.attacker, k.tick) {
                out.trades_made.add(traded);
            }
        }
    }

    // --- Rounds: opening duels and 1v1 clutches ---
    let my_team_at = |tick: u32| data.state_at(tick, me).map(|s| s.team);
    for round in &data.rounds {
        let kills: Vec<&Kill> = data
            .kills
            .iter()
            .filter(|k| k.tick >= round.start_tick && k.tick <= round.end_tick)
            .collect();
        if let Some(first) = kills.first() {
            if first.attacker == me {
                out.opening_duels.add(true);
            } else if first.victim == me {
                out.opening_duels.add(false);
            }
        }

        // Who's alive at the start (first frame of the round).
        let start = data.frames.partition_point(|f| f.tick < round.start_tick);
        let Some(frame) = data.frames.get(start).filter(|f| f.tick <= round.end_tick) else {
            continue;
        };
        let mut alive: Vec<(SteamId, Team)> =
            frame.players.iter().map(|p| (p.id, p.team)).collect();
        let my_team = alive.iter().find(|p| p.0 == me).map(|p| p.1);
        for k in &kills {
            alive.retain(|p| p.0 != k.victim);
            let t = alive.iter().filter(|p| p.1 == Team::T).count();
            let ct = alive.iter().filter(|p| p.1 == Team::Ct).count();
            if t == 1 && ct == 1 {
                if alive.iter().any(|p| p.0 == me) && round.winner != Team::Unknown {
                    let team = my_team.or_else(|| my_team_at(k.tick));
                    if let Some(team) = team {
                        out.clutches_1v1.add(team == round.winner);
                    }
                }
                break;
            }
        }
    }

    out
}
