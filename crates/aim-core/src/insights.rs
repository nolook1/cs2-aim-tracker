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

/// Display name for a weapon id, e.g. `ak47` → `AK-47`.
pub fn pretty_weapon(w: &str) -> String {
    let s = match w {
        "ak47" => "AK-47",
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
        other => return other.to_uppercase(),
    };
    s.to_string()
}
