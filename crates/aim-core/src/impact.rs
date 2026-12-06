//! Round impact (ADR, KAST, multi-kills, buy types) and utility usage.

use serde::{Deserialize, Serialize};

use crate::advanced::{death_traded, team_near};
use crate::metrics::Ratio;
use crate::model::{MatchData, NadeKind, SteamId, Team};

/// A flash counts when it blinds someone for at least this long.
pub const FLASH_MIN_SECS: f32 = 1.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UtilityCounts {
    pub flashes_thrown: u32,
    /// Enemies blinded for at least a second by your flashes.
    pub enemies_flashed: u32,
    /// Total seconds those enemies were blind.
    pub enemy_blind_secs: f32,
    /// Teammates blinded for at least a second by your flashes.
    pub teammates_flashed: u32,
    /// Kills your teammates got on enemies you flashed (the game's flash assist).
    pub flash_assists: u32,
    pub smokes_thrown: u32,
    pub he_thrown: u32,
    pub fires_thrown: u32,
    /// Damage to enemies from HE grenades.
    pub he_damage: u32,
    /// Damage to enemies from molotovs and incendiaries.
    pub fire_damage: u32,
    /// Deaths while still carrying at least one grenade (`hits` = carried some).
    pub died_with_nades: Ratio,
    /// Grenades you were carrying when you died.
    pub nades_lost: u32,
}

impl UtilityCounts {
    pub fn merge(&mut self, o: &UtilityCounts) {
        self.flashes_thrown += o.flashes_thrown;
        self.enemies_flashed += o.enemies_flashed;
        self.enemy_blind_secs += o.enemy_blind_secs;
        self.teammates_flashed += o.teammates_flashed;
        self.flash_assists += o.flash_assists;
        self.smokes_thrown += o.smokes_thrown;
        self.he_thrown += o.he_thrown;
        self.fires_thrown += o.fires_thrown;
        self.he_damage += o.he_damage;
        self.fire_damage += o.fire_damage;
        self.died_with_nades.merge(&o.died_with_nades);
        self.nades_lost += o.nades_lost;
    }

    pub fn enemies_per_flash(&self) -> Option<f32> {
        (self.flashes_thrown > 0).then(|| self.enemies_flashed as f32 / self.flashes_thrown as f32)
    }
}

/// Your stats in rounds where you had a certain amount of equipment.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct BuyStats {
    pub rounds: u32,
    pub won: u32,
    pub kills: u32,
    pub deaths: u32,
    pub damage: u32,
}

impl BuyStats {
    pub fn merge(&mut self, o: &BuyStats) {
        self.rounds += o.rounds;
        self.won += o.won;
        self.kills += o.kills;
        self.deaths += o.deaths;
        self.damage += o.damage;
    }
}

/// Equipment value limits between eco / half buy / full buy.
pub const BUY_LIMITS: [u32; 2] = [1500, 3300];
pub const BUY_LABELS: [&str; 3] = ["Eco (under $1,500)", "Half buy", "Full buy ($3,300+)"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ImpactCounts {
    pub rounds: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    /// Damage to enemies from everything (capped at 100 per enemy per round).
    pub damage: u32,
    /// Rounds with a kill, assist, survival or traded death.
    pub kast_rounds: u32,
    /// Rounds with 2, 3, 4 and 5 kills.
    pub multi_kills: [u32; 4],
    /// Eco, half buy and full buy rounds.
    pub buys: [BuyStats; 3],
}

impl ImpactCounts {
    pub fn merge(&mut self, o: &ImpactCounts) {
        self.rounds += o.rounds;
        self.kills += o.kills;
        self.deaths += o.deaths;
        self.assists += o.assists;
        self.damage += o.damage;
        self.kast_rounds += o.kast_rounds;
        for (a, b) in self.multi_kills.iter_mut().zip(o.multi_kills) {
            *a += b;
        }
        for (a, b) in self.buys.iter_mut().zip(&o.buys) {
            a.merge(b);
        }
    }

    pub fn adr(&self) -> Option<f32> {
        (self.rounds > 0).then(|| self.damage as f32 / self.rounds as f32)
    }

    pub fn kast(&self) -> Ratio {
        Ratio {
            hits: self.kast_rounds,
            total: self.rounds,
        }
    }
}

pub fn analyze(data: &MatchData, me: SteamId) -> (ImpactCounts, UtilityCounts) {
    let mut imp = ImpactCounts::default();
    let mut util = UtilityCounts::default();
    let rate = data.tick_rate;

    // --- Utility ---
    for n in data.nades.iter().filter(|n| n.thrower == me) {
        match n.kind {
            NadeKind::Flash => util.flashes_thrown += 1,
            NadeKind::Smoke => util.smokes_thrown += 1,
            NadeKind::He => util.he_thrown += 1,
            NadeKind::Fire => util.fires_thrown += 1,
        }
    }
    for b in data
        .blinds
        .iter()
        .filter(|b| b.attacker == me && b.victim != me && b.seconds >= FLASH_MIN_SECS)
    {
        let (Some(mine), Some(theirs)) = (team_near(data, me, b.tick), team_near(data, b.victim, b.tick))
        else {
            continue;
        };
        if mine == theirs {
            util.teammates_flashed += 1;
        } else {
            util.enemies_flashed += 1;
            util.enemy_blind_secs += b.seconds;
        }
    }
    for h in data.other_hits.iter().filter(|h| h.attacker == me && h.victim != me) {
        let enemy = team_near(data, me, h.tick)
            .zip(team_near(data, h.victim, h.tick))
            .is_some_and(|(a, b)| a != b);
        if !enemy {
            continue;
        }
        let dmg = h.damage.max(0) as u32;
        match h.weapon.as_str() {
            "hegrenade" => util.he_damage += dmg,
            "inferno" | "molotov" | "incgrenade" => util.fire_damage += dmg,
            _ => {}
        }
    }
    for k in data.kills.iter().filter(|k| k.victim == me) {
        util.died_with_nades.add(k.victim_nades > 0);
        util.nades_lost += k.victim_nades as u32;
    }
    util.flash_assists = data
        .kills
        .iter()
        .filter(|k| k.assister == me && k.flash_assist)
        .count() as u32;

    // --- Rounds ---
    for round in &data.rounds {
        let in_round = |t: u32| t >= round.start_tick && t <= round.end_tick;
        let Some(side) = data.side_in_round(me, round) else {
            continue; // didn't play this round
        };
        imp.rounds += 1;

        let kills = data
            .kills
            .iter()
            .filter(|k| k.attacker == me && in_round(k.tick))
            .filter(|k| team_near(data, k.victim, k.tick).is_some_and(|t| t != side))
            .count() as u32;
        let death = data.kills.iter().find(|k| k.victim == me && in_round(k.tick));
        let assisted = data
            .kills
            .iter()
            .any(|k| k.assister == me && in_round(k.tick));
        let assists = data
            .kills
            .iter()
            .filter(|k| k.assister == me && in_round(k.tick))
            .count() as u32;

        // Damage to each enemy, capped at 100 (overkill doesn't count).
        let mut per_victim: Vec<(SteamId, u32)> = Vec::new();
        let gun = data
            .hits
            .iter()
            .filter(|h| h.attacker == me && in_round(h.tick))
            .map(|h| (h.victim, h.damage, h.tick));
        let other = data
            .other_hits
            .iter()
            .filter(|h| h.attacker == me && in_round(h.tick))
            .map(|h| (h.victim, h.damage, h.tick));
        for (victim, dmg, tick) in gun.chain(other) {
            if victim == me || team_near(data, victim, tick) == Some(side) {
                continue;
            }
            match per_victim.iter_mut().find(|(v, _)| *v == victim) {
                Some(e) => e.1 += dmg.max(0) as u32,
                None => per_victim.push((victim, dmg.max(0) as u32)),
            }
        }
        let damage: u32 = per_victim.iter().map(|(_, d)| (*d).min(100)).sum();

        let survived = death.is_none();
        let traded = death.is_some_and(|k| death_traded(data, k));
        if kills > 0 || assisted || survived || traded {
            imp.kast_rounds += 1;
        }
        imp.kills += kills;
        imp.deaths += death.is_some() as u32;
        imp.assists += assists;
        imp.damage += damage;
        if kills >= 2 {
            imp.multi_kills[(kills.min(5) - 2) as usize] += 1;
        }

        // Equipment a couple of seconds into the round, after buying.
        let probe = round.start_tick + (2.0 * rate) as u32;
        let equip = (0..=(rate as u32))
            .find_map(|d| data.state_at(probe + d, me))
            .map(|s| s.equip as u32);
        if let Some(equip) = equip {
            let i = if equip < BUY_LIMITS[0] {
                0
            } else if equip < BUY_LIMITS[1] {
                1
            } else {
                2
            };
            let b = &mut imp.buys[i];
            b.rounds += 1;
            b.won += (round.winner == side && side != Team::Unknown) as u32;
            b.kills += kills;
            b.deaths += death.is_some() as u32;
            b.damage += damage;
        }
    }
    (imp, util)
}
