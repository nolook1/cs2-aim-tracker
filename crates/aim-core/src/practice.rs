//! Concrete things to practise for each weakness the insights found.

use crate::insights::{Insight, InsightKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Placement,
    Reaction,
    CounterStrafe,
    Spray,
    FirstBullet,
    Headshots,
    Flicks,
    Duels,
    Composure,
    Positioning,
    Utility,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drill {
    pub area: Area,
    /// What to work on, e.g. "Crosshair placement".
    pub title: &'static str,
    /// The weakness this comes from (the insight's title).
    pub because: String,
    /// Concrete steps.
    pub steps: &'static [&'static str],
}

/// Which skill a weakness belongs to, from the insight's title.
fn area_of(title: &str) -> Option<Area> {
    let t = title.to_lowercase();
    let starts = |p: &str| t.starts_with(p);
    Some(if starts("crosshair placement") {
        Area::Placement
    } else if starts("time to damage") {
        Area::Reaction
    } else if starts("shooting while moving") || starts("jump shots") {
        Area::CounterStrafe
    } else if starts("spray") {
        Area::Spray
    } else if starts("first-bullet") || starts("overall accuracy") || t.contains("bullets per kill") {
        Area::FirstBullet
    } else if starts("headshot kills") || starts("head hits") {
        Area::Headshots
    } else if starts("relying on flicks") {
        Area::Flicks
    } else if starts("opening duels") {
        Area::Duels
    } else if starts("under fire") {
        Area::Composure
    } else if starts("dying alone") || starts("untraded") || starts("kast") || starts("low impact") {
        Area::Positioning
    } else if starts("unused utility") || starts("team flashes") || starts("flashes miss") {
        Area::Utility
    } else {
        return None;
    })
}

fn drill(area: Area) -> (&'static str, &'static [&'static str]) {
    match area {
        Area::Placement => ("Crosshair placement", &[
            "Prefire practice map (e.g. 5E_Prac_Prefire or lmtlss' prefire maps) for the maps you play: walk the routes keeping your crosshair at head height on every corner. 10 minutes.",
            "In matches, before every peek, put your crosshair where a head will appear, not on the floor or wall.",
            "Check \"Your deaths\" for \"Crosshair X° off\" tags to see which spots catch you.",
        ]),
        Area::Reaction => ("Reacting faster", &[
            "Fast Aim/Reflex Training workshop map: 10 minutes of target switching.",
            "Aim Botz with moving bots: aim for the first bullet to land, not the fastest flick.",
            "Most slow reactions come from bad placement or moving while shooting, so work on those first if they're on this list.",
        ]),
        Area::CounterStrafe => ("Counter-strafing", &[
            "Movement Hub or Aim Botz: strafe left and right, tap the opposite key to stop, and only fire once you've stopped. 100 shots each way.",
            "Type cl_showpos 1 in the console in practice: your speed should read close to 0 when you shoot.",
            "Don't jump-peek and shoot. Jump to get info, then stop before fighting.",
        ]),
        Area::Spray => ("Spray control", &[
            "Recoil Master – Spray Training: the first 10 bullets of the AK-47 and M4 at 10 m, then at 20 m. 10 minutes.",
            "In matches, past about 20 m shoot bursts of 3–5 bullets, stop, and re-aim instead of holding the trigger.",
        ]),
        Area::FirstBullet => ("First-bullet accuracy", &[
            "Aim Botz: 100 one-tap kills with the AK-47 or M4 while standing still. Reset your aim after every shot.",
            "Fire your first bullet only once you've stopped and your crosshair is on the head. Speed comes later.",
        ]),
        Area::Headshots => ("Aiming for the head", &[
            "Aim Botz or a private server with mp_damage_headshot_only 1: body shots do nothing, so you learn to aim at head height.",
            "Keep your crosshair at head height when you move around the map (see Crosshair placement).",
        ]),
        Area::Flicks => ("Pre-aiming instead of flicking", &[
            "Prefire practice maps: learn where enemies stand on your maps so your crosshair is already there.",
            "Aim Botz: practise small adjustments of a few degrees instead of large flicks.",
        ]),
        Area::Duels => ("Winning opening duels", &[
            "Prefire practice maps along the routes you take into sites.",
            "Peek opening fights with a flash or with a teammate ready to trade, not dry and alone.",
            "Watch the first death of each round in \"Your deaths\" to see what the enemy had that you didn't.",
        ]),
        Area::Composure => ("Staying accurate when hit", &[
            "Fast Warmup – Bot Training with bots that shoot back: keep a steady crosshair instead of spraying when you take damage.",
            "When you get hit, keep your crosshair on the head and keep tapping instead of moving and spraying.",
        ]),
        Area::Positioning => ("Playing with your team", &[
            "Open Heatmaps → \"Where you die\" and \"Where you're killed from\" to find the spots that cost you.",
            "Check the \"Alone\" tags in \"Your deaths\": play where a teammate can see or reach your killer within a few seconds.",
            "Don't take the first fight of a round alone unless you have info or utility.",
        ]),
        Area::Utility => ("Using your grenades", &[
            "Yprac practice maps: learn 3 lineups for each map you play (one entry smoke, one pop flash, one molotov).",
            "Throw a grenade before you take a fight. Grenades you die holding are wasted.",
            "Call your flashes, and throw them so they pop behind your teammates.",
        ]),
    }
}

/// One drill per skill that showed up as a weakness, most important first.
pub fn practice(insights: &[Insight]) -> Vec<Drill> {
    let mut out: Vec<Drill> = Vec::new();
    for i in insights.iter().filter(|i| i.kind == InsightKind::Weakness) {
        let Some(area) = area_of(&i.title) else {
            continue;
        };
        if out.iter().any(|d| d.area == area) {
            continue;
        }
        let (title, steps) = drill(area);
        out.push(Drill {
            area,
            title,
            because: i.title.clone(),
            steps,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_weakness_title_maps_to_a_drill() {
        for title in [
            "Headshot kills: 20% (typical 35–55%)",
            "Head hits: 5% (typical 15–25%)",
            "First-bullet accuracy: 15% (typical 22–35%)",
            "Spray accuracy (bullet 4+): 8% (typical 12–22%)",
            "Overall accuracy: 10% (typical 15–25%)",
            "Spray falls apart: 30% on bullets 1–3, 8% after",
            "Crosshair placement: 6.0° off the head (typical 2.5–5°)",
            "Time to damage: 500 ms (typical 250–450 ms)",
            "Shooting while moving: 40% of first shots (typical under 25%)",
            "Dying alone: 65% of your deaths had no teammate close enough to trade",
            "Untraded deaths: teammates traded only 10% of the deaths they could have",
            "Relying on flicks: 40% of first shots, 10% hit vs 30% pre-aimed",
            "Opening duels: won 2 of 10",
            "7.5 bullets per kill (typical 4–6)",
            "Under fire: 10% accuracy after taking damage vs 20% overall",
            "Jump shots: 10% of your bullets were fired in the air",
            "Low impact: 50 damage per round (typical 70–85)",
            "KAST 60%: many rounds with no kill, assist, survival or trade (typical 70–75%)",
            "Unused utility: you died holding grenades 60% of the time (12 grenades lost)",
            "Team flashes: 5 of the 10 players your flashes blinded were teammates",
            "Flashes miss: only 0.3 enemies blinded per flash",
        ] {
            assert!(area_of(title).is_some(), "no drill for {title:?}");
        }
    }

    #[test]
    fn one_drill_per_area() {
        let w = |t: &str| Insight {
            kind: InsightKind::Weakness,
            title: t.into(),
            detail: String::new(),
        };
        let d = practice(&[
            w("First-bullet accuracy: 15% (typical 22–35%)"),
            w("Overall accuracy: 10% (typical 15–25%)"),
            w("Shooting while moving: 40% of first shots (typical under 25%)"),
        ]);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].area, Area::FirstBullet);
        assert_eq!(d[1].area, Area::CounterStrafe);
    }
}
