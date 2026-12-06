//! Round impact, utility, friends comparison and the death review.

use aim_core::impact::{ImpactCounts, UtilityCounts, BUY_LABELS};
use aim_core::insights::{pretty_weapon, split_place};
use aim_core::model::Team;
use aim_core::review::DeathInfo;
use aim_core::{PlayerAimStats, SteamId};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, FontWeight};

use crate::ui::{button_owned, c, color, note, panel, section};
use crate::{AimApp, Scope, Side};

fn card(label: &str, value: String, hint: String) -> Div {
    panel()
        .flex()
        .flex_col()
        .gap_1()
        .min_w(px(160.))
        .flex_1()
        .child(div().text_color(c(color::MUTED)).child(label.to_string()))
        .child(div().text_3xl().font_weight(FontWeight::BOLD).child(value))
        .child(div().text_xs().text_color(c(color::MUTED)).child(hint))
}

pub fn render_impact(im: &ImpactCounts) -> impl IntoElement {
    let kd = if im.deaths > 0 {
        format!("{:.2}", im.kills as f32 / im.deaths as f32)
    } else if im.kills > 0 {
        "∞".into()
    } else {
        "–".into()
    };
    let multi = ["2K", "3K", "4K", "ACE"]
        .iter()
        .zip(im.multi_kills)
        .filter(|(_, n)| *n > 0)
        .map(|(l, n)| format!("{n}× {l}"))
        .collect::<Vec<_>>()
        .join(" · ");

    let buy_rows = im.buys.iter().zip(BUY_LABELS).map(|(b, label)| {
        let per_round = |x: u32| {
            if b.rounds > 0 {
                format!("{:.2}", x as f32 / b.rounds as f32)
            } else {
                "–".into()
            }
        };
        let adr = if b.rounds > 0 {
            format!("{:.0}", b.damage as f32 / b.rounds as f32)
        } else {
            "–".into()
        };
        let win = if b.rounds > 0 {
            format!("{:.0}%", b.won as f32 * 100.0 / b.rounds as f32)
        } else {
            "–".into()
        };
        row(&[
            (label.to_string(), 190.0),
            (b.rounds.to_string(), 80.0),
            (win, 80.0),
            (per_round(b.kills), 90.0),
            (per_round(b.deaths), 90.0),
            (adr, 80.0),
        ])
    });

    section("Round impact")
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(card(
                    "ADR",
                    im.adr().map_or("–".into(), |a| format!("{a:.0}")),
                    format!("damage per round · {} rounds", im.rounds),
                ))
                .child(card(
                    "KAST",
                    im.kast().pct().map_or("–".into(), |p| format!("{p:.0}%")),
                    "rounds with a kill, assist, survival or trade".into(),
                ))
                .child(card(
                    "K/D",
                    kd,
                    format!("{} kills · {} deaths · {} assists", im.kills, im.deaths, im.assists),
                ))
                .child(card(
                    "Multi-kills",
                    (im.multi_kills.iter().sum::<u32>()).to_string(),
                    if multi.is_empty() { "rounds with 2+ kills".into() } else { multi },
                )),
        )
        .child(
            panel()
                .flex()
                .flex_col()
                .child(
                    div().text_color(c(color::MUTED)).child(row(&[
                        ("By your buy".into(), 190.0),
                        ("Rounds".into(), 80.0),
                        ("Won".into(), 80.0),
                        ("Kills/rd".into(), 90.0),
                        ("Deaths/rd".into(), 90.0),
                        ("ADR".into(), 80.0),
                    ])),
                )
                .children(buy_rows)
                .child(note(
                    "Buy is the value of your own equipment 2 s into the round, so pistol rounds count as eco.",
                )),
        )
}

fn row(cells: &[(String, f32)]) -> Div {
    div().flex().py_1().children(
        cells
            .iter()
            .map(|(t, w)| div().w(px(*w)).flex_none().truncate().child(t.clone())),
    )
}

/// "What to practise": one drill per weak skill.
pub fn render_practice(stats: &PlayerAimStats) -> Option<impl IntoElement> {
    let drills = aim_core::practice::practice(&aim_core::insights(stats));
    if drills.is_empty() {
        return None;
    }
    Some(
        section("What to practise").child(
            div().flex().flex_col().gap_3().children(drills.into_iter().enumerate().map(|(n, d)| {
                panel()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_3()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c(color::ACCENT))
                                    .child(format!("{}. {}", n + 1, d.title)),
                            )
                            .child(div().text_xs().text_color(c(color::MUTED)).child(d.because)),
                    )
                    .children(d.steps.iter().map(|s| {
                        div()
                            .flex()
                            .gap_2()
                            .child(div().text_color(c(color::MUTED)).child("•"))
                            .child(div().flex_1().min_w(px(0.)).child(*s))
                    }))
            })),
        ),
    )
}

pub fn render_utility(u: &UtilityCounts) -> impl IntoElement {
    let blind_avg = if u.enemies_flashed > 0 {
        format!(" · {:.1} s each", u.enemy_blind_secs / u.enemies_flashed as f32)
    } else {
        String::new()
    };
    let thrown = u.flashes_thrown + u.smokes_thrown + u.he_thrown + u.fires_thrown;
    section("Utility")
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(card(
                    "Enemies per flash",
                    u.enemies_per_flash().map_or("–".into(), |v| format!("{v:.1}")),
                    format!("{} enemies blinded by {} flashes{blind_avg}", u.enemies_flashed, u.flashes_thrown),
                ))
                .child(card(
                    "Team flashes",
                    u.teammates_flashed.to_string(),
                    "teammates blinded for 1 s or more".into(),
                ))
                .child(card(
                    "Flash assists",
                    u.flash_assists.to_string(),
                    "kills on enemies you flashed".into(),
                ))
                .child(card(
                    "Grenade damage",
                    (u.he_damage + u.fire_damage).to_string(),
                    format!("{} from HEs · {} from fire", u.he_damage, u.fire_damage),
                )),
        )
        .child(
            panel()
                .flex()
                .flex_col()
                .gap_1()
                .child(format!(
                    "Thrown: {} flashes, {} smokes, {} HEs, {} molotovs ({thrown} total)",
                    u.flashes_thrown, u.smokes_thrown, u.he_thrown, u.fires_thrown
                ))
                .child(format!(
                    "Died holding grenades: {} of {} deaths, {} grenades never thrown",
                    u.died_with_nades.hits, u.died_with_nades.total, u.nades_lost
                )),
        )
}

impl AimApp {
    /// You and the teammates you played the most matches with in scope.
    fn friends(&self) -> Vec<(SteamId, String, u32, PlayerAimStats)> {
        let Some(me) = self.settings.me else {
            return Vec::new();
        };
        let summaries = self.summaries_in_scope();
        let mut out: Vec<(SteamId, String, u32, PlayerAimStats)> = Vec::new();
        for s in &summaries {
            let Some(my_team) = s.teams.iter().find(|(id, _)| *id == me).map(|t| t.1) else {
                continue;
            };
            for (id, team) in &s.teams {
                if *team != my_team || *team == Team::Unknown {
                    continue;
                }
                let Some(p) = s.players.iter().find(|p| p.steam_id == *id) else {
                    continue;
                };
                let Some(stats) = self.side.pick(p) else {
                    continue;
                };
                match out.iter_mut().find(|e| e.0 == *id) {
                    Some(e) => {
                        e.2 += 1;
                        e.3.merge(stats);
                    }
                    None => out.push((*id, p.name.clone(), 1, stats.clone())),
                }
            }
        }
        let min_together = if summaries.len() >= 3 { 2 } else { 1 };
        out.retain(|e| e.0 == me || e.2 >= min_together);
        out.sort_by(|a, b| (b.0 == me).cmp(&(a.0 == me)).then(b.2.cmp(&a.2)));
        out.truncate(8);
        out
    }

    pub fn render_friends(&self) -> Option<impl IntoElement> {
        if self.scope != Scope::All {
            return None;
        }
        let rows = self.friends();
        if rows.len() < 2 {
            return None;
        }
        let me = self.settings.me;

        type Col = (&'static str, f32, bool, fn(&PlayerAimStats) -> Option<f32>, fn(f32) -> String);
        let cols: [Col; 9] = [
            ("ADR", 60.0, true, |s| s.impact.adr(), |v| format!("{v:.0}")),
            ("KAST", 60.0, true, |s| s.impact.kast().pct(), |v| format!("{v:.0}%")),
            ("K/D", 60.0, true, |s| {
                (s.impact.deaths > 0).then(|| s.impact.kills as f32 / s.impact.deaths as f32)
            }, |v| format!("{v:.2}")),
            ("HS kills", 75.0, true, |s| s.overall.headshot_kills.pct(), |v| format!("{v:.0}%")),
            ("Accuracy", 75.0, true, |s| s.overall.accuracy.pct(), |v| format!("{v:.0}%")),
            ("1st bullet", 80.0, true, |s| s.overall.first_bullet.pct(), |v| format!("{v:.0}%")),
            ("Placement", 80.0, false, |s| s.advanced.placement_deg(), |v| format!("{v:.1}°")),
            ("Reaction", 80.0, false, |s| s.advanced.time_to_damage_ms(), |v| format!("{v:.0} ms")),
            ("Openings", 75.0, true, |s| s.advanced.opening_duels.pct(), |v| format!("{v:.0}%")),
        ];
        // Best value per column, for highlighting.
        let best: Vec<Option<f32>> = cols
            .iter()
            .map(|(_, _, higher, f, _)| {
                rows.iter().filter_map(|r| f(&r.3)).fold(None, |acc: Option<f32>, v| {
                    Some(match acc {
                        None => v,
                        Some(a) if *higher => a.max(v),
                        Some(a) => a.min(v),
                    })
                })
            })
            .collect();

        let header = div()
            .flex()
            .py_1()
            .text_color(c(color::MUTED))
            .child(div().w(px(170.)).flex_none().child("Player"))
            .child(div().w(px(70.)).flex_none().child("Matches"))
            .children(cols.iter().map(|(l, w, _, _, _)| div().w(px(*w)).flex_none().child(*l)));

        let body = rows.iter().map(|(id, name, n, stats)| {
            let is_me = Some(*id) == me;
            div()
                .flex()
                .py_1()
                .when(is_me, |d| d.font_weight(FontWeight::BOLD))
                .child(
                    div()
                        .w(px(170.))
                        .flex_none()
                        .truncate()
                        .child(if is_me { format!("{name} (you)") } else { name.clone() }),
                )
                .child(div().w(px(70.)).flex_none().child(n.to_string()))
                .children(cols.iter().zip(&best).map(|((_, w, _, f, fmt), best)| {
                    let v = f(stats);
                    let top = v.is_some() && v == *best;
                    div()
                        .w(px(*w))
                        .flex_none()
                        .when(top, |d| d.text_color(c(color::GOOD)))
                        .child(v.map_or("–".into(), fmt))
                }))
        });

        Some(
            section("You and your friends").child(
                panel()
                    .flex()
                    .flex_col()
                    .child(header)
                    .children(body)
                    .child(note(
                        "Teammates you played with in the matches shown (at least 2 if there are 3 or more). Green is the best in each column; their numbers only count the matches you played together.",
                    )),
            ),
        )
    }

    pub fn render_death_review(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let Scope::Demo(i) = self.scope else {
            return None;
        };
        let me = self.settings.me?;
        let s = self.demos.get(i)?.summary()?;
        let deaths: Vec<&DeathInfo> = s
            .deaths
            .get(&me)?
            .iter()
            .filter(|d| match self.side {
                Side::Both => true,
                Side::T => d.side == Team::T,
                Side::Ct => d.side == Team::Ct,
            })
            .collect();
        if deaths.is_empty() {
            return None;
        }

        let rows = deaths.into_iter().map(|d| {
            let mut tags: Vec<(String, u32)> = Vec::new();
            if !d.saw_killer {
                tags.push(("Never saw them".into(), color::BAD));
            } else if let Some(deg) = d.crosshair_deg.filter(|deg| *deg >= 8.0) {
                tags.push((format!("Crosshair {deg:.0}° off"), color::BAD));
            }
            if d.alone {
                tags.push(("Alone".into(), color::BAD));
            } else if d.traded {
                tags.push(("Traded".into(), color::GOOD));
            } else {
                tags.push(("Not traded".into(), color::MUTED));
            }
            if d.flashed {
                tags.push(("Flashed".into(), color::BAD));
            }
            if d.moving && d.shots_fired > 0 {
                tags.push(("Shooting on the move".into(), color::BAD));
            }
            if d.nades_held > 0 {
                tags.push((
                    format!("{} grenade{} unused", d.nades_held, if d.nades_held == 1 { "" } else { "s" }),
                    color::MUTED,
                ));
            }
            if d.damage_to_killer > 0 {
                tags.push((format!("You hit them for {}", d.damage_to_killer), color::MUTED));
            }

            let place = if d.place.is_empty() {
                "Unknown spot".to_string()
            } else {
                split_place(&format!("x|{}", d.place)).1
            };
            let secs = d.secs_into_round as u32;
            let mut how = pretty_weapon(&d.weapon);
            if d.headshot {
                how.push_str(", headshot");
            }
            if d.wallbang {
                how.push_str(", through a wall");
            }
            if d.through_smoke {
                how.push_str(", through smoke");
            }
            let tick = d.tick;
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_2()
                .border_b_1()
                .border_color(c(color::BORDER))
                .child(
                    div()
                        .w(px(120.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Round {}", d.round)))
                        .child(
                            div()
                                .text_xs()
                                .text_color(c(color::MUTED))
                                .child(format!("{}:{:02} in · {}", secs / 60, secs % 60, match d.side {
                                    Team::T => "T",
                                    Team::Ct => "CT",
                                    Team::Unknown => "",
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(format!("{place} · killed by {} ({how})", d.killer_name))
                        .child(div().flex().flex_wrap().gap_1().children(tags.into_iter().map(
                            |(t, col)| {
                                div()
                                    .px_2()
                                    .rounded_md()
                                    .text_xs()
                                    .border_1()
                                    .border_color(c(col))
                                    .text_color(c(col))
                                    .child(t)
                            },
                        ))),
                )
                .child(
                    button_owned(format!("watch-{tick}"), "Watch ▶").on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.watch_moment(tick, cx),
                    )),
                )
        });

        Some(
            section("Your deaths").child(
                panel()
                    .flex()
                    .flex_col()
                    .children(rows)
                    .child(note(
                        "\"Never saw them\": the killer wasn't visible to you in the 2 s before you died. \"Alone\": no teammate could see or reach your killer. Watch opens the replay 5 s before the death.",
                    )),
            ),
        )
    }
}
