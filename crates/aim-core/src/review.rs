//! A record of every death, with what may have gone wrong, for the death review.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::advanced::{aim_error, contact_tick, death_covered, death_traded, team_near};
use crate::model::{MatchData, SteamId, Team};

/// Speed (units/s) above which you count as moving.
const MOVING_SPEED: f32 = 80.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DeathInfo {
    /// Round number, from 1.
    pub round: u32,
    pub tick: u32,
    pub secs_into_round: f32,
    pub side: Team,
    pub place: String,
    pub killer: SteamId,
    pub killer_name: String,
    pub weapon: String,
    pub headshot: bool,
    pub wallbang: bool,
    pub through_smoke: bool,
    /// You could see the killer at some point in the 2 s before dying.
    pub saw_killer: bool,
    /// Degrees between your crosshair and the killer's head when they came into view.
    pub crosshair_deg: Option<f32>,
    /// Nobody on your team was in position to trade.
    pub alone: bool,
    pub traded: bool,
    pub flashed: bool,
    /// Moving faster than ~80 u/s when you died.
    pub moving: bool,
    /// Bullets you fired in the 3 s before dying.
    pub shots_fired: u32,
    /// Damage you did to the killer this round before dying.
    pub damage_to_killer: u32,
    pub nades_held: u8,
}

/// Deaths for every player in the match, in order.
pub fn collect_deaths(data: &MatchData) -> HashMap<SteamId, Vec<DeathInfo>> {
    let mut out: HashMap<SteamId, Vec<DeathInfo>> = HashMap::new();
    let rate = data.tick_rate;
    let ticks = |secs: f32| (secs * rate).round() as u32;
    let name = |id: SteamId| {
        data.players
            .iter()
            .find(|p| p.steam_id == id)
            .map_or_else(|| "Unknown".to_string(), |p| p.name.clone())
    };

    for k in &data.kills {
        let me = k.victim;
        let Some((ri, round)) = data
            .rounds
            .iter()
            .enumerate()
            .find(|(_, r)| k.tick >= r.start_tick && k.tick <= r.end_tick)
        else {
            continue;
        };
        let side = team_near(data, me, k.tick).unwrap_or_default();

        let lookback = ticks(2.0);
        let saw_killer = (0..=lookback).step_by(2).any(|b| {
            let Some(t) = k.tick.checked_sub(b) else {
                return false;
            };
            match (data.state_at(t, me), data.state_at(t, k.attacker)) {
                (Some(a), Some(e)) => e.seen_by(a),
                _ => false,
            }
        });
        let crosshair_deg = contact_tick(data, me, k.attacker, k.tick.saturating_sub(1), lookback)
            .and_then(|t| Some(aim_error(data.state_at(t, me)?, data.state_at(t, k.attacker)?).0));

        let moving = (|| {
            let now = data.state_at(k.tick.saturating_sub(1), me)?;
            let before = data.state_at(k.tick.saturating_sub(5), me)?;
            let d = ((now.pos[0] - before.pos[0]).powi(2) + (now.pos[1] - before.pos[1]).powi(2)).sqrt();
            Some(d / (4.0 / rate) > MOVING_SPEED)
        })()
        .unwrap_or(false);

        let flashed = data.blinds.iter().any(|b| {
            b.victim == me
                && b.seconds >= 1.0
                && k.tick >= b.tick
                && (k.tick - b.tick) as f32 <= b.seconds * rate * 0.8
        });
        let shots_fired = data
            .shots
            .iter()
            .filter(|s| s.shooter == me && s.tick <= k.tick && k.tick - s.tick <= ticks(3.0))
            .count() as u32;
        let damage_to_killer: i32 = data
            .hits
            .iter()
            .filter(|h| {
                h.attacker == me
                    && h.victim == k.attacker
                    && h.tick >= round.start_tick
                    && h.tick <= k.tick
            })
            .map(|h| h.damage)
            .sum();

        let traded = death_traded(data, k);
        out.entry(me).or_default().push(DeathInfo {
            round: ri as u32 + 1,
            tick: k.tick,
            secs_into_round: (k.tick - round.start_tick) as f32 / rate,
            side,
            place: k.victim_place.clone(),
            killer: k.attacker,
            killer_name: name(k.attacker),
            weapon: k.weapon.clone(),
            headshot: k.headshot,
            wallbang: k.wallbang,
            through_smoke: k.through_smoke,
            saw_killer,
            crosshair_deg,
            alone: !traded && !death_covered(data, k),
            traded,
            flashed,
            moving,
            shots_fired,
            damage_to_killer: damage_to_killer.max(0) as u32,
            nades_held: k.victim_nades,
        });
    }
    out
}
