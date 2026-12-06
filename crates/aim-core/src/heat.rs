//! Positions per player for heatmaps, small enough to keep in the cache so
//! heatmaps can combine many matches without reading the demos again.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::{MatchData, NadeKind, PlayerState, SteamId, Team};

/// A position in whole game units (x, y, z).
pub type Pos = [i16; 3];

/// Where one player was, did things, and had things done to them, on one side.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HeatPoints {
    /// Where you were, sampled once a second while alive in live rounds.
    pub presence: Vec<Pos>,
    /// Where you stood when you got a kill.
    pub kills: Vec<Pos>,
    /// Where you died.
    pub deaths: Vec<Pos>,
    /// Where the enemy stood when they killed you.
    pub killed_from: Vec<Pos>,
    /// Where you stood when you damaged an enemy with a gun.
    pub damage: Vec<Pos>,
    /// Where your grenades went off: `[x, y, z, kind]`, kind 0 smoke, 1 fire, 2 flash, 3 HE.
    pub nades: Vec<[i16; 4]>,
}

impl HeatPoints {
    pub fn merge(&mut self, o: &HeatPoints) {
        self.presence.extend_from_slice(&o.presence);
        self.kills.extend_from_slice(&o.kills);
        self.deaths.extend_from_slice(&o.deaths);
        self.killed_from.extend_from_slice(&o.killed_from);
        self.damage.extend_from_slice(&o.damage);
        self.nades.extend_from_slice(&o.nades);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerHeat {
    pub t: HeatPoints,
    pub ct: HeatPoints,
}

impl PlayerHeat {
    fn side_mut(&mut self, team: Team) -> Option<&mut HeatPoints> {
        match team {
            Team::T => Some(&mut self.t),
            Team::Ct => Some(&mut self.ct),
            Team::Unknown => None,
        }
    }
}

fn pos(p: &PlayerState) -> Pos {
    let c = |v: f32| v.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
    [c(p.pos[0]), c(p.pos[1]), c(p.pos[2])]
}

/// The player's state at `tick`, or shortly before (they may have just died).
fn state_near(data: &MatchData, id: SteamId, tick: u32) -> Option<&PlayerState> {
    (0..=16u32).find_map(|back| data.state_at(tick.checked_sub(back)?, id))
}

/// Heat points for every player in the match.
pub fn collect_heat(data: &MatchData) -> HashMap<SteamId, PlayerHeat> {
    let mut out: HashMap<SteamId, PlayerHeat> = HashMap::new();

    // Presence: one sample per second.
    let step = data.tick_rate.round().max(1.0) as u32;
    let mut next = 0u32;
    for f in data.frames.iter() {
        if f.tick < next {
            continue;
        }
        next = f.tick + step;
        for p in &f.players {
            if let Some(h) = out.entry(p.id).or_default().side_mut(p.team) {
                h.presence.push(pos(p));
            }
        }
    }

    for k in &data.kills {
        let attacker = state_near(data, k.attacker, k.tick).copied();
        let victim = state_near(data, k.victim, k.tick).copied();
        if let Some(a) = attacker {
            if let Some(h) = out.entry(k.attacker).or_default().side_mut(a.team) {
                h.kills.push(pos(&a));
            }
        }
        if let Some(v) = victim {
            if let Some(h) = out.entry(k.victim).or_default().side_mut(v.team) {
                h.deaths.push(pos(&v));
                if let Some(a) = attacker {
                    h.killed_from.push(pos(&a));
                }
            }
        }
    }

    for hit in &data.hits {
        if let Some(a) = state_near(data, hit.attacker, hit.tick).copied() {
            if let Some(h) = out.entry(hit.attacker).or_default().side_mut(a.team) {
                h.damage.push(pos(&a));
            }
        }
    }

    for n in &data.nades {
        if n.thrower == 0 {
            continue;
        }
        let Some(team) = (0..=data.tick_rate as u32 * 3).find_map(|back| {
            data.state_at(n.tick.checked_sub(back)?, n.thrower).map(|s| s.team)
        }) else {
            continue;
        };
        let kind = match n.kind {
            NadeKind::Smoke => 0,
            NadeKind::Fire => 1,
            NadeKind::Flash => 2,
            NadeKind::He => 3,
        };
        let c = |v: f32| v.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        if let Some(h) = out.entry(n.thrower).or_default().side_mut(team) {
            h.nades.push([c(n.pos[0]), c(n.pos[1]), c(n.pos[2]), kind]);
        }
    }
    out
}
