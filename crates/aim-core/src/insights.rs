//! Plain-language strengths and weaknesses derived from [`PlayerAimStats`].
//!
//! The reference values are rough estimates for an average matchmaking /
//! Premier player. They are meant as a starting point and are easy to tune.

use serde::{Deserialize, Serialize};

use crate::metrics::{AimCounts, PlayerAimStats, Ratio};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum InsightKind {
    Strength,
    Weakness,
    Note,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Insight {
    pub kind: InsightKind,
    pub title: String,
    pub detail: String,
}

/// Rough "average player" ranges: below `low` is a weakness, above `high` a strength.
struct Benchmark {
    name: &'static str,
    low: f32,
    high: f32,
    min_samples: u32,
    strength: &'static str,
    weakness: &'static str,
}

const HS_KILLS: Benchmark = Benchmark {
    name: "Headshot kills",
    low: 35.0,
    high: 55.0,
    min_samples: 10,
    strength: "Most of your kills are headshots, so your crosshair tends to sit at head height.",
    weakness: "Few of your kills are headshots. Keep your crosshair at head level while moving and peeking.",
};

const HS_HITS: Benchmark = Benchmark {
    name: "Head hits",
    low: 15.0,
    high: 25.0,
    min_samples: 30,
    strength: "A large share of your hits land on the head.",
    weakness:
        "Most of your hits land on the body. Aim higher and tap at range instead of spraying.",
};

const FIRST_BULLET: Benchmark = Benchmark {
    name: "First-bullet accuracy",
    low: 22.0,
    high: 35.0,
    min_samples: 30,
    strength: "Your first bullet hits often: good timing and you're likely standing still when you shoot.",
    weakness: "Your first bullet often misses. Common causes are shooting while moving or flicking before you've settled.",
};

const LATE_SPRAY: Benchmark = Benchmark {
    name: "Spray accuracy (bullet 4+)",
    low: 12.0,
    high: 22.0,
    min_samples: 40,
    strength: "You keep hitting deep into sprays, so your recoil control is solid.",
    weakness: "Later bullets in your sprays rarely hit. Practice the recoil pattern or switch to short bursts.",
};

const ACCURACY: Benchmark = Benchmark {
    name: "Overall accuracy",
    low: 15.0,
    high: 25.0,
    min_samples: 50,
    strength: "Your overall accuracy is high.",
    weakness:
        "Your overall accuracy is low. Fewer spam shots and more controlled bursts will help.",
};

fn check(b: &Benchmark, r: &Ratio, out: &mut Vec<Insight>) {
    let Some(pct) = r.pct() else { return };
    if r.total < b.min_samples {
        return;
    }
    let range = format!("{pct:.0}% (typical {:.0}–{:.0}%)", b.low, b.high);
    if pct >= b.high {
        out.push(Insight {
            kind: InsightKind::Strength,
            title: format!("{}: {range}", b.name),
            detail: b.strength.into(),
        });
    } else if pct < b.low {
        out.push(Insight {
            kind: InsightKind::Weakness,
            title: format!("{}: {range}", b.name),
            detail: b.weakness.into(),
        });
    }
}

/// Builds the list of strengths, weaknesses and notes for one player.
pub fn insights(stats: &PlayerAimStats) -> Vec<Insight> {
    let o = &stats.overall;
    let mut out = Vec::new();

    check(&HS_KILLS, &o.headshot_kills, &mut out);
    check(&HS_HITS, &o.headshot_hits, &mut out);
    check(&FIRST_BULLET, &o.first_bullet, &mut out);
    check(&LATE_SPRAY, &o.late_spray(), &mut out);
    check(&ACCURACY, &o.accuracy, &mut out);

    spray_dropoff(o, &mut out);
    weapon_comparison(stats, &mut out);
    advanced_insights(stats, &mut out);
    side_insights(stats, &mut out);
    impact_insights(stats, &mut out);

    if o.accuracy.total < 50 {
        out.push(Insight {
            kind: InsightKind::Note,
            title: "Not much data yet".into(),
            detail: format!(
                "Only {} shots recorded. Add more demos for reliable results.",
                o.accuracy.total
            ),
        });
    }

    // Weaknesses first: they're what the player came to fix.
    out.sort_by_key(|i| match i.kind {
        InsightKind::Weakness => 0,
        InsightKind::Strength => 1,
        InsightKind::Note => 2,
    });
    out
}

/// Flags sprays where accuracy collapses after the first few bullets.
fn spray_dropoff(o: &AimCounts, out: &mut Vec<Insight>) {
    let mut early = Ratio::default();
    for b in &o.spray[..3] {
        early.merge(b);
    }
    let late = o.late_spray();
    let (Some(e), Some(l)) = (early.pct(), late.pct()) else {
        return;
    };
    if early.total < 30 || late.total < 30 || e <= 0.0 {
        return;
    }
    if l / e < 0.45 {
        out.push(Insight {
            kind: InsightKind::Weakness,
            title: format!("Spray falls apart: {e:.0}% on bullets 1–3, {l:.0}% after"),
            detail: "Your accuracy drops sharply once recoil kicks in. Stop after 3–5 bullets and re-aim, or train the spray pattern.".into(),
        });
    } else if l / e > 0.75 {
        out.push(Insight {
            kind: InsightKind::Strength,
            title: format!("Steady sprays: {e:.0}% on bullets 1–3, {l:.0}% after"),
            detail: "You lose very little accuracy as you keep spraying.".into(),
        });
    }
}

/// Points out the best and worst weapon by accuracy, among ones used a fair amount.
fn weapon_comparison(stats: &PlayerAimStats, out: &mut Vec<Insight>) {
    let used: Vec<(&str, f32)> = stats
        .weapons
        .iter()
        .filter(|(_, c)| c.accuracy.total >= 60)
        .filter_map(|(w, c)| Some((w.as_str(), c.accuracy.pct()?)))
        .collect();
    if used.len() < 2 {
        return;
    }
    let best = used.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let worst = used.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    if best.1 - worst.1 < 5.0 {
        return;
    }
    out.push(Insight {
        kind: InsightKind::Note,
        title: format!(
            "Best with the {} ({:.0}%), worst with the {} ({:.0}%)",
            pretty_weapon(best.0),
            best.1,
            pretty_weapon(worst.0),
            worst.1
        ),
        detail: "Accuracy compared across the weapons you used most.".into(),
    });
}

fn push(out: &mut Vec<Insight>, kind: InsightKind, title: String, detail: &str) {
    out.push(Insight {
        kind,
        title,
        detail: detail.into(),
    });
}

/// Insights on round impact and utility.
fn impact_insights(stats: &PlayerAimStats, out: &mut Vec<Insight>) {
    use InsightKind::*;
    let im = &stats.impact;
    if im.rounds >= 15 {
        if let Some(adr) = im.adr() {
            if adr < 65.0 {
                push(out, Weakness, format!("Low impact: {adr:.0} damage per round (typical 70–85)"),
                    "You aren't doing much damage each round. Look for more fights you can win, and use HEs and mollies on held spots.");
            } else if adr >= 90.0 {
                push(out, Strength, format!("High impact: {adr:.0} damage per round"),
                    "You're doing a lot of damage every round.");
            }
        }
        if let Some(k) = im.kast().pct() {
            if k < 65.0 {
                push(out, Weakness, format!("KAST {k:.0}%: many rounds with no kill, assist, survival or trade (typical 70–75%)"),
                    "Too many rounds where you die without contributing. Play for trades and assists, and don't take early fights alone.");
            } else if k >= 78.0 {
                push(out, Strength, format!("Consistent: KAST {k:.0}%"),
                    "You contribute in most rounds, with a kill, assist, survival or a traded death.");
            }
        }
    }
    let u = &stats.utility;
    if u.died_with_nades.total >= 8 {
        let p = u.died_with_nades.pct().unwrap_or(0.0);
        if p >= 50.0 {
            push(out, Weakness, format!("Unused utility: you died holding grenades {p:.0}% of the time ({} grenades lost)", u.nades_lost),
                "Throw your grenades before taking fights, or pass the job to a teammate when you lurk.");
        }
    }
    let flashed = u.enemies_flashed + u.teammates_flashed;
    if flashed >= 6 && u.teammates_flashed * 100 >= flashed * 30 {
        push(out, Weakness, format!("Team flashes: {} of the {flashed} players your flashes blinded were teammates", u.teammates_flashed),
            "Call your flashes, and pop them so they go off behind your teammates' backs or over the corner.");
    }
    if u.flashes_thrown >= 8 {
        if let Some(per) = u.enemies_per_flash() {
            if per >= 0.9 {
                push(out, Strength, format!("Good flashes: {per:.1} enemies blinded per flash"),
                    "Your flashes catch enemies most of the time.");
            } else if per < 0.4 {
                push(out, Weakness, format!("Flashes miss: only {per:.1} enemies blinded per flash"),
                    "Many of your flashes blind nobody. Learn a few pop-flashes for the spots you play.");
            }
        }
    }
}

/// Insights from the per-tick analyses (placement, reaction, movement, duels…).
fn advanced_insights(stats: &PlayerAimStats, out: &mut Vec<Insight>) {
    use InsightKind::*;
    let a = &stats.advanced;
    let overall = stats.overall.accuracy.pct();

    if a.placement.count() >= 8 {
        if let Some(deg) = a.placement_deg() {
            let split = a.placement_split();
            let mostly = match split {
                Some((v, h)) if v > h * 1.3 => {
                    " Most of the error is vertical: keep your crosshair at head height."
                }
                Some((v, h)) if h > v * 1.3 => {
                    " Most of the error is sideways: pre-aim the spot where enemies will appear."
                }
                _ => "",
            };
            if deg <= 2.5 {
                push(
                    out,
                    Strength,
                    format!("Crosshair placement: {deg:.1}° off the head (typical 2.5–5°)"),
                    "When enemies appear, your crosshair is already close to their head.",
                );
            } else if deg > 5.0 {
                out.push(Insight {
                    kind: Weakness,
                    title: format!("Crosshair placement: {deg:.1}° off the head (typical 2.5–5°)"),
                    detail: format!("When enemies appear, you have to move your crosshair a long way to reach them.{mostly}"),
                });
            }
        }
    }

    if a.time_to_damage.count() >= 8 {
        if let Some(ms) = a.time_to_damage_ms() {
            if ms <= 250.0 {
                push(
                    out,
                    Strength,
                    format!("Time to damage: {ms:.0} ms (typical 250–450 ms)"),
                    "You hit enemies quickly after they come into view.",
                );
            } else if ms > 450.0 {
                push(out, Weakness, format!("Time to damage: {ms:.0} ms (typical 250–450 ms)"),
                    "You take a long time to hit enemies after they appear. Better crosshair placement and stopping before you shoot both help.");
            }
        }
    }

    let m = &a.moving_first_bullets;
    if m.total >= 20 {
        let p = m.pct().unwrap_or(0.0);
        if p > 35.0 {
            let costs = match (a.still_accuracy.pct(), a.moving_accuracy.pct()) {
                (Some(s), Some(mv)) if s > mv => {
                    format!(" Standing still you hit {s:.0}%, moving {mv:.0}%.")
                }
                _ => String::new(),
            };
            out.push(Insight {
                kind: Weakness,
                title: format!("Shooting while moving: {p:.0}% of first shots (typical under 25%)"),
                detail: format!(
                    "Counter-strafe (tap the opposite key) so you're still when you fire.{costs}"
                ),
            });
        } else if p < 15.0 {
            push(
                out,
                Strength,
                format!("Counter-strafing: only {p:.0}% of first shots on the move"),
                "You almost always stop before shooting.",
            );
        }
    }

    let dc = &a.deaths_covered;
    if dc.total >= 10 {
        let alone = 100.0 - dc.pct().unwrap_or(0.0);
        if alone >= 50.0 {
            push(out, Weakness, format!("Dying alone: {alone:.0}% of your deaths had no teammate close enough to trade"),
                "Nobody near you could see or reach your killer. Play closer to a teammate, or only take those fights when you have info.");
        }
    }
    let dt = &a.deaths_traded;
    if dt.total >= 10 {
        let p = dt.pct().unwrap_or(0.0);
        if p < 25.0 {
            push(out, Weakness, format!("Untraded deaths: teammates traded only {p:.0}% of the deaths they could have"),
                "A teammate was in position but your killer survived. Talk about where you're fighting so they're ready to swing.");
        } else if p >= 40.0 {
            push(out, Strength, format!("Well traded: {p:.0}% of your tradeable deaths were traded"),
                "When you die, a teammate usually gets the kill back, so you're playing well with the team.");
        }
    }
    if let Some((place, r)) = a
        .deaths_by_place
        .iter()
        .filter(|(k, _)| !k.ends_with("|Unknown"))
        .max_by_key(|(_, r)| r.total)
    {
        let total_deaths: u32 = a.deaths_by_place.values().map(|r| r.total).sum();
        if r.total >= 4 && r.total * 100 >= total_deaths * 15 {
            let (map, spot) = split_place(place);
            push(out, Note, format!("Most deaths: {spot} on {map} ({} of {total_deaths})", r.total),
                "You die here a lot. Try a different position or timing, or bring utility when you take this spot.");
        }
    }

    let (pre, flick) = (&a.preaim_accuracy, &a.flick_accuracy);
    let first_total = pre.total + a.adjust_accuracy.total + flick.total;
    if first_total >= 20 && flick.total >= 5 {
        let share = flick.total as f32 * 100.0 / first_total as f32;
        if let (Some(fp), Some(pp)) = (flick.pct(), pre.pct()) {
            if share > 25.0 && fp < pp {
                push(out, Weakness, format!("Relying on flicks: {share:.0}% of first shots, {fp:.0}% hit vs {pp:.0}% pre-aimed"),
                    "You often flick to enemies, and those shots miss more. Pre-aiming common angles reduces how far you need to flick.");
            } else if fp >= 30.0 {
                push(
                    out,
                    Strength,
                    format!("Accurate flicks: {fp:.0}% of flick shots hit"),
                    "When you do need to flick, you land it.",
                );
            }
        }
    }

    let od = &a.opening_duels;
    if od.total >= 5 {
        let p = od.pct().unwrap_or(0.0);
        if p >= 60.0 {
            push(
                out,
                Strength,
                format!("Opening duels: won {} of {}", od.hits, od.total),
                "You win most of the first fights of a round.",
            );
        } else if p <= 40.0 {
            push(out, Weakness, format!("Opening duels: won {} of {}", od.hits, od.total),
                "You lose most of the first fights of a round. Consider letting a teammate entry first, or peek with utility.");
        }
    }

    if let Some(bpk) = a.bullets_per_kill().filter(|_| a.bullets_per_kill_n >= 8) {
        if bpk > 6.0 {
            push(out, Weakness, format!("{bpk:.1} bullets per kill (typical 4–6)"),
                "You need a lot of bullets to finish a kill. Aim for the head and keep the first bullets on target.");
        } else if bpk < 3.5 {
            push(
                out,
                Strength,
                format!("Efficient: {bpk:.1} bullets per kill"),
                "You kill with few bullets.",
            );
        }
    }

    // Range: flag a range that's much worse than the others.
    let ranges: Vec<(usize, f32)> = a
        .range_accuracy
        .iter()
        .enumerate()
        .filter(|(_, r)| r.total >= 25)
        .filter_map(|(i, r)| Some((i, r.pct()?)))
        .collect();
    if ranges.len() >= 2 {
        let best = ranges.iter().max_by(|x, y| x.1.total_cmp(&y.1)).unwrap();
        let worst = ranges.iter().min_by(|x, y| x.1.total_cmp(&y.1)).unwrap();
        if best.1 - worst.1 >= 12.0 {
            push(out, Note, format!(
                "Range: {:.0}% at {}, {:.0}% at {}",
                best.1, crate::advanced::RANGE_LABELS[best.0].to_lowercase(),
                worst.1, crate::advanced::RANGE_LABELS[worst.0].to_lowercase()
            ), "Your accuracy depends a lot on distance. Practise the weaker range, or avoid fights there.");
        }
    }

    // Pressure: much worse accuracy after taking damage, or lots of jump shots.
    if let (Some(base), Some(hurt)) = (overall, a.hurt_accuracy.pct()) {
        if a.hurt_accuracy.total >= 30 && hurt < base * 0.7 {
            push(out, Weakness, format!("Under fire: {hurt:.0}% accuracy after taking damage vs {base:.0}% overall"),
                "Your aim drops when you've just been hit. Try to stay calm and keep the crosshair on the head instead of spraying.");
        }
    }
    let air = &a.airborne_accuracy;
    if air.total >= 10 && stats.overall.accuracy.total > 0 {
        let share = air.total as f32 * 100.0 / stats.overall.accuracy.total as f32;
        if share >= 5.0 {
            push(out, Weakness, format!("Jump shots: {share:.0}% of your bullets were fired in the air"),
                "Shots in the air are very inaccurate in CS2 (except well-timed jump-scouts). Land first.");
        }
    }
    if let (Some(base), Some(fl)) = (overall, a.flashed_accuracy.pct()) {
        if a.flashed_accuracy.total >= 15 && fl < base * 0.5 {
            push(out, Note, format!("Flashed: {fl:.0}% accuracy while blind"),
                "You keep shooting while flashed and mostly miss. Turning away or falling back can be better.");
        }
    }
}

/// Points out a big difference between T and CT side.
fn side_insights(stats: &PlayerAimStats, out: &mut Vec<Insight>) {
    let (Some(t), Some(ct)) = (&stats.t_side, &stats.ct_side) else {
        return;
    };
    let (ta, ca) = (&t.overall.accuracy, &ct.overall.accuracy);
    if ta.total < 80 || ca.total < 80 {
        return;
    }
    let (Some(tp), Some(cp)) = (ta.pct(), ca.pct()) else {
        return;
    };
    if (tp - cp).abs() >= 6.0 {
        let (better, worse) = if tp > cp { ("T", "CT") } else { ("CT", "T") };
        out.push(Insight {
            kind: InsightKind::Note,
            title: format!("Much better on {better} side: {:.0}% vs {:.0}% accuracy", tp.max(cp), tp.min(cp)),
            detail: format!("Look at your {worse}-side fights: positions, holding angles vs peeking, and which weapons you use there."),
        });
    }
}

/// Splits a `map|Place` key into readable map and place names.
pub fn split_place(key: &str) -> (String, String) {
    let (map, place) = key.split_once('|').unwrap_or(("", key));
    (pretty_map(map), pretty_place(place))
}

/// `de_mirage` → `Mirage`.
pub fn pretty_map(map: &str) -> String {
    let m = map.trim_start_matches("de_").trim_start_matches("cs_");
    let mut chars = m.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Unknown map".into(),
    }
}

/// `BombsiteA` → `Bombsite A`, `TopofMid` → `Top of Mid`, `CTSpawn` → `CT Spawn`.
pub fn pretty_place(place: &str) -> String {
    let chars: Vec<char> = place.chars().collect();
    let mut words: Vec<String> = Vec::new();
    for (i, &ch) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1);
        let boundary = match prev {
            None => true,
            Some(p) => {
                (ch.is_uppercase() && p.is_lowercase())
                    // "CTSpawn": split before the last capital of an acronym.
                    || (ch.is_uppercase() && p.is_uppercase() && next.is_some_and(|n| n.is_lowercase()))
            }
        };
        if boundary || words.is_empty() {
            words.push(String::new());
        }
        words.last_mut().unwrap().push(ch);
    }
    // Callouts glue "of" to the previous word ("Topof").
    let mut out: Vec<String> = Vec::new();
    for w in words {
        match w.strip_suffix("of").filter(|r| r.len() > 1) {
            Some(rest) => {
                out.push(rest.to_string());
                out.push("of".into());
            }
            None => out.push(w),
        }
    }
    out.join(" ")
}

/// Display name for a weapon id, e.g. `ak47` → `AK-47`.
pub fn pretty_weapon(w: &str) -> String {
    let s = match w {
        "ak47" => "AK-47",
        "hegrenade" => "HE grenade",
        "inferno" | "molotov" | "incgrenade" => "Fire",
        "flashbang" => "Flashbang",
        "smokegrenade" => "Smoke",
        "decoy" => "Decoy",
        "taser" => "Zeus",
        "world" => "Fall",
        "m4a1" => "M4A4",
        "m4a1_s" => "M4A1-S",
        "awp" => "AWP",
        "ssg08" => "SSG 08",
        "deagle" => "Desert Eagle",
        "glock" => "Glock-18",
        "usp_s" => "USP-S",
        "hkp2000" => "P2000",
        "p250" => "P250",
        "fiveseven" => "Five-SeveN",
        "tec9" => "Tec-9",
        "cz75a" => "CZ75-Auto",
        "elite" => "Dual Berettas",
        "revolver" => "R8 Revolver",
        "galilar" => "Galil AR",
        "famas" => "FAMAS",
        "aug" => "AUG",
        "sg556" => "SG 553",
        "mac10" => "MAC-10",
        "mp9" => "MP9",
        "mp7" => "MP7",
        "mp5sd" => "MP5-SD",
        "ump45" => "UMP-45",
        "p90" => "P90",
        "bizon" => "PP-Bizon",
        "nova" => "Nova",
        "xm1014" => "XM1014",
        "mag7" => "MAG-7",
        "sawedoff" => "Sawed-Off",
        "m249" => "M249",
        "negev" => "Negev",
        "g3sg1" => "G3SG1",
        "scar20" => "SCAR-20",
        k if k.starts_with("knife") || k.starts_with("bayonet") => "Knife",
        other => return other.to_uppercase(),
    };
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_places() {
        assert_eq!(pretty_place("BombsiteA"), "Bombsite A");
        assert_eq!(pretty_place("TopofMid"), "Top of Mid");
        assert_eq!(pretty_place("CTSpawn"), "CT Spawn");
        assert_eq!(pretty_place("Middle"), "Middle");
        assert_eq!(
            split_place("de_ancient|SideEntrance"),
            ("Ancient".into(), "Side Entrance".into())
        );
    }
}
