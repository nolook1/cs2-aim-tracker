//! Turns raw events into per-player aim statistics.
//!
//! All stats are stored as counts so that several matches can be merged by
//! adding them up; percentages are computed on demand.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::advanced::{analyze_player, AdvancedCounts, ShotInfo};
use crate::model::*;

/// A hit counts towards a shot if it lands within this many ticks of it.
/// The `player_hurt` event normally arrives in the same tick as `weapon_fire`.
const HIT_WINDOW_TICKS: u32 = 2;

/// A gap longer than this between two shots starts a new burst / spray.
const BURST_GAP_SECS: f32 = 0.3;

/// Spray stats track bullets 1 to `SPRAY_BUCKETS`; later bullets go in the last bucket.
pub const SPRAY_BUCKETS: usize = 10;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Ratio {
    pub hits: u32,
    pub total: u32,
}

impl Ratio {
    pub fn add(&mut self, hit: bool) {
        self.total += 1;
        if hit {
            self.hits += 1;
        }
    }

    pub fn merge(&mut self, other: &Ratio) {
        self.hits += other.hits;
        self.total += other.total;
    }

    /// Percentage from 0 to 100, or `None` when there is no data.
    pub fn pct(&self) -> Option<f32> {
        (self.total > 0).then(|| self.hits as f32 * 100.0 / self.total as f32)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AimCounts {
    /// Bullets fired that damaged an enemy.
    pub accuracy: Ratio,
    /// Kills that were headshots.
    pub headshot_kills: Ratio,
    /// Hits that landed on the head.
    pub headshot_hits: Ratio,
    /// The first bullet of each burst that hit.
    pub first_bullet: Ratio,
    /// Hit rate by bullet number inside a spray (automatic weapons only).
    pub spray: [Ratio; SPRAY_BUCKETS],
    pub damage: u64,
}

impl AimCounts {
    pub fn merge(&mut self, o: &AimCounts) {
        self.accuracy.merge(&o.accuracy);
        self.headshot_kills.merge(&o.headshot_kills);
        self.headshot_hits.merge(&o.headshot_hits);
        self.first_bullet.merge(&o.first_bullet);
        for (a, b) in self.spray.iter_mut().zip(o.spray.iter()) {
            a.merge(b);
        }
        self.damage += o.damage;
    }

    /// Hit rate of bullets 4 and later in a spray, where recoil matters most.
    pub fn late_spray(&self) -> Ratio {
        let mut r = Ratio::default();
        for b in &self.spray[3..] {
            r.merge(b);
        }
        r
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PlayerAimStats {
    pub steam_id: SteamId,
    pub name: String,
    pub matches: u32,
    pub overall: AimCounts,
    /// Same counts split by weapon, keyed by weapon name.
    pub weapons: BTreeMap<String, AimCounts>,
    /// Placement, reaction, movement, duels and more.
    #[serde(default)]
    pub advanced: AdvancedCounts,
    /// ADR, KAST, multi-kills and buy types.
    #[serde(default)]
    pub impact: crate::impact::ImpactCounts,
    /// Grenade usage.
    #[serde(default)]
    pub utility: crate::impact::UtilityCounts,
    /// The same stats for rounds played as T / as CT.
    #[serde(default)]
    pub t_side: Option<Box<PlayerAimStats>>,
    #[serde(default)]
    pub ct_side: Option<Box<PlayerAimStats>>,
}

impl PlayerAimStats {
    pub fn merge(&mut self, o: &PlayerAimStats) {
        self.matches += o.matches;
        self.overall.merge(&o.overall);
        for (w, c) in &o.weapons {
            self.weapons.entry(w.clone()).or_default().merge(c);
        }
        self.advanced.merge(&o.advanced);
        self.impact.merge(&o.impact);
        self.utility.merge(&o.utility);
        for (mine, theirs) in [
            (&mut self.t_side, &o.t_side),
            (&mut self.ct_side, &o.ct_side),
        ] {
            match (mine.as_mut(), theirs) {
                (Some(m), Some(t)) => m.merge(t),
                (None, Some(t)) => *mine = Some(t.clone()),
                _ => {}
            }
        }
    }

    /// Weapons sorted by shots fired, most used first.
    pub fn weapons_by_usage(&self) -> Vec<(&str, &AimCounts)> {
        let mut v: Vec<_> = self.weapons.iter().map(|(w, c)| (w.as_str(), c)).collect();
        v.sort_by_key(|w| std::cmp::Reverse(w.1.accuracy.total));
        v
    }
}

/// Rifles, SMGs and machine guns: weapons where spray control matters.
pub fn is_automatic(weapon: &str) -> bool {
    matches!(
        weapon,
        "ak47"
            | "m4a1"
            | "m4a1_s"
            | "galilar"
            | "famas"
            | "aug"
            | "sg556"
            | "mac10"
            | "mp9"
            | "mp7"
            | "mp5sd"
            | "ump45"
            | "p90"
            | "bizon"
            | "m249"
            | "negev"
            | "cz75a"
    )
}

/// Computes aim stats for every player in the match, overall and per side.
pub fn analyze_match(data: &MatchData) -> Vec<PlayerAimStats> {
    data.players
        .iter()
        .map(|player| {
            let mut stats = analyze_player_stats(data, player);
            for side in [Team::T, Team::Ct] {
                let ranges: Vec<(u32, u32)> = data
                    .rounds
                    .iter()
                    .filter(|r| data.side_in_round(player.steam_id, r) == Some(side))
                    .map(|r| (r.start_tick, r.end_tick))
                    .collect();
                if ranges.is_empty() {
                    continue;
                }
                let side_stats = analyze_player_stats(&data.only_ticks(&ranges), player);
                match side {
                    Team::T => stats.t_side = Some(Box::new(side_stats)),
                    _ => stats.ct_side = Some(Box::new(side_stats)),
                }
            }
            stats
        })
        .collect()
}

/// Aim stats for one player from the events in `data`.
fn analyze_player_stats(data: &MatchData, player: &PlayerInfo) -> PlayerAimStats {
    let burst_gap = (BURST_GAP_SECS * data.tick_rate).round() as u32;
    let mut stats = PlayerAimStats {
        steam_id: player.steam_id,
        name: player.name.clone(),
        matches: 1,
        ..Default::default()
    };

    let mut shots: Vec<&Shot> = data
        .shots
        .iter()
        .filter(|s| s.shooter == player.steam_id)
        .collect();
    shots.sort_by_key(|s| s.tick);
    let mut hits: Vec<&Hit> = data
        .hits
        .iter()
        .filter(|h| h.attacker == player.steam_id)
        .collect();
    hits.sort_by_key(|h| h.tick);

    // Mark which shots hit someone. `player_hurt` / `player_death` report some
    // weapons by their base name (an M4A1-S hit says `m4a1`, a USP-S hit says
    // `hkp2000`), so we match by timing and take the weapon from the shot.
    let mut shot_hit = vec![false; shots.len()];
    let mut hit_weapon: Vec<String> = Vec::with_capacity(hits.len());
    for h in &hits {
        match matching_shot(&shots, h.tick) {
            Some(i) => {
                shot_hit[i] = true;
                hit_weapon.push(shots[i].weapon.clone());
            }
            None => hit_weapon.push(h.weapon.clone()),
        }
    }

    // Walk shots in order, tracking bursts.
    let mut bullet_in_burst = 0usize;
    let mut burst_start = vec![0usize; shots.len()];
    for (i, s) in shots.iter().enumerate() {
        let new_burst =
            i == 0 || shots[i - 1].weapon != s.weapon || s.tick - shots[i - 1].tick > burst_gap;
        bullet_in_burst = if new_burst { 0 } else { bullet_in_burst + 1 };
        burst_start[i] = if new_burst { i } else { burst_start[i - 1] };

        let hit = shot_hit[i];
        let w = stats.weapons.entry(s.weapon.clone()).or_default();
        for c in [&mut stats.overall, w] {
            c.accuracy.add(hit);
            if is_shotgun(&s.weapon) {
                continue;
            }
            if bullet_in_burst == 0 {
                c.first_bullet.add(hit);
            }
            if is_automatic(&s.weapon) {
                c.spray[bullet_in_burst.min(SPRAY_BUCKETS - 1)].add(hit);
            }
        }
    }

    stats.advanced = analyze_player(
        data,
        player.steam_id,
        &ShotInfo {
            shots: &shots,
            hit: &shot_hit,
            burst_start: &burst_start,
        },
    );
    (stats.impact, stats.utility) = crate::impact::analyze(data, player.steam_id);

    for (h, weapon) in hits.iter().zip(hit_weapon) {
        let w = stats.weapons.entry(weapon).or_default();
        for c in [&mut stats.overall, w] {
            c.headshot_hits.add(h.hitgroup == HitGroup::Head);
            c.damage += h.damage.max(0) as u64;
        }
    }

    for k in data.kills.iter().filter(|k| k.attacker == player.steam_id) {
        if !is_gun(&k.weapon) {
            continue;
        }
        let weapon = matching_shot(&shots, k.tick)
            .map_or_else(|| k.weapon.clone(), |i| shots[i].weapon.clone());
        let w = stats.weapons.entry(weapon).or_default();
        for c in [&mut stats.overall, w] {
            c.headshot_kills.add(k.headshot);
        }
    }

    stats
}

/// Index of the latest shot fired at or shortly before `tick`.
fn matching_shot(shots: &[&Shot], tick: u32) -> Option<usize> {
    let upto = shots.partition_point(|s| s.tick <= tick);
    let i = upto.checked_sub(1)?;
    (tick - shots[i].tick <= HIT_WINDOW_TICKS).then_some(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(tick: u32, weapon: &str) -> Shot {
        Shot {
            tick,
            shooter: 1,
            weapon: weapon.into(),
        }
    }

    fn hit(tick: u32, weapon: &str, head: bool) -> Hit {
        Hit {
            tick,
            attacker: 1,
            victim: 2,
            weapon: weapon.into(),
            damage: 30,
            hitgroup: if head {
                HitGroup::Head
            } else {
                HitGroup::Chest
            },
        }
    }

    fn data() -> MatchData {
        MatchData {
            map: "de_test".into(),
            tick_rate: 64.0,
            score: None,
            players: vec![
                PlayerInfo {
                    steam_id: 1,
                    name: "me".into(),
                    team: Team::T,
                },
                PlayerInfo {
                    steam_id: 2,
                    name: "enemy".into(),
                    team: Team::Ct,
                },
            ],
            // Burst 1: 3 AK bullets 6 ticks apart, first and third hit.
            // Burst 2 (after a long pause): one bullet, misses.
            shots: vec![
                shot(100, "ak47"),
                shot(106, "ak47"),
                shot(112, "ak47"),
                shot(500, "ak47"),
            ],
            hits: vec![hit(100, "ak47", true), hit(113, "ak47", false)],
            kills: vec![Kill {
                tick: 113,
                attacker: 1,
                victim: 2,
                weapon: "ak47".into(),
                headshot: false,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn counts_bursts_and_hits() {
        let stats = analyze_match(&data());
        let me = stats.iter().find(|s| s.steam_id == 1).unwrap();
        let o = &me.overall;
        assert_eq!(o.accuracy, Ratio { hits: 2, total: 4 });
        assert_eq!(o.first_bullet, Ratio { hits: 1, total: 2 });
        assert_eq!(o.spray[0], Ratio { hits: 1, total: 2 });
        assert_eq!(o.spray[1], Ratio { hits: 0, total: 1 });
        assert_eq!(o.spray[2], Ratio { hits: 1, total: 1 });
        assert_eq!(o.headshot_hits, Ratio { hits: 1, total: 2 });
        assert_eq!(o.headshot_kills, Ratio { hits: 0, total: 1 });
        assert_eq!(me.weapons["ak47"].accuracy.total, 4);
    }

    #[test]
    fn merging_adds_counts() {
        let stats = analyze_match(&data());
        let mut me = stats.into_iter().find(|s| s.steam_id == 1).unwrap();
        let copy = me.clone();
        me.merge(&copy);
        assert_eq!(me.matches, 2);
        assert_eq!(me.overall.accuracy, Ratio { hits: 4, total: 8 });
    }
}
