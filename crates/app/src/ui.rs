//! Rendering for the main window.

use aim_core::advanced::{AdvancedCounts, RANGE_LABELS};
use aim_core::insights::{pretty_weapon, split_place};
use aim_core::metrics::SPRAY_BUCKETS;
use aim_core::{insights, AimCounts, InsightKind, PlayerAimStats, Ratio};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, ClickEvent, Context, Div, ExternalPaths, FontWeight,
    Hsla, Rgba, SharedString, Window,
};

use crate::storage::{DemoSummary, Outcome};
use crate::{AimApp, Demo, Scope, Side, Status, View, RANGE_CHOICES};

pub(crate) mod color {
    pub const BG: u32 = 0x111318;
    pub const PANEL: u32 = 0x1a1d24;
    pub const PANEL_HOVER: u32 = 0x232733;
    pub const BORDER: u32 = 0x2a2f3a;
    pub const TEXT: u32 = 0xe6e8ee;
    pub const MUTED: u32 = 0x8a91a0;
    pub const ACCENT: u32 = 0xf0a020;
    pub const GOOD: u32 = 0x4caf7a;
    pub const BAD: u32 = 0xe5534b;
    pub const NOTE: u32 = 0x5b8def;
}

pub(crate) fn c(hex: u32) -> Rgba {
    rgb(hex)
}

fn pct_text(r: &Ratio) -> String {
    r.pct().map_or("–".into(), |p| format!("{p:.0}%"))
}

fn pretty_map(map: &str) -> String {
    let m = map.trim_start_matches("de_").trim_start_matches("cs_");
    let mut chars = m.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Unknown map".into(),
    }
}

#[derive(Clone, Copy)]
pub enum Field {
    Nick,
    Key,
}

pub(crate) fn button_owned(id: String, label: &str) -> gpui::Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(c(color::BORDER))
        .cursor_pointer()
        .hover(|s| s.bg(c(color::PANEL_HOVER)))
        .child(label.to_string())
}

fn range_label(n: Option<u32>) -> String {
    n.map_or("Every match".into(), |n| format!("Last {n}"))
}

fn record_text(w: u32, l: u32, t: u32) -> String {
    if t > 0 {
        format!("{w}W {l}L {t}T")
    } else {
        format!("{w}W {l}L")
    }
}

pub(crate) fn outcome_badge(o: Outcome) -> (&'static str, u32) {
    match o {
        Outcome::Win => ("W", color::GOOD),
        Outcome::Loss => ("L", color::BAD),
        Outcome::Tie => ("T", color::MUTED),
    }
}

fn date_text(d: &Demo) -> String {
    d.date
        .map(|t| t.format("%a %-d %b %Y, %H:%M").to_string())
        .unwrap_or_else(|| "Unknown date".into())
}

pub(crate) fn section(title: &str) -> Div {
    div().flex().flex_col().gap_3().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(color::MUTED))
            .child(title.to_uppercase()),
    )
}

pub(crate) fn panel() -> Div {
    div()
        .bg(c(color::PANEL))
        .border_1()
        .border_color(c(color::BORDER))
        .rounded_lg()
        .p_4()
}

impl Render for AimApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.view() == View::Heatmap && self.scope != Scope::Faceit {
            self.ensure_heat(cx);
        }
        div()
            .id("root")
            .flex()
            .size_full()
            .bg(c(color::BG))
            .text_color(c(color::TEXT))
            .text_sm()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_paths(paths.paths().to_vec(), cx);
            }))
            .child(self.render_sidebar(cx))
            .child(if self.scope == Scope::Faceit {
                self.render_faceit(window, cx).into_any_element()
            } else {
                self.render_main(cx).into_any_element()
            })
    }
}

impl AimApp {
    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .flex_1()
                .flex()
                .justify_center()
                .px_3()
                .py_2()
                .rounded_md()
                .when(primary, |d| d.bg(c(color::ACCENT)).text_color(c(color::BG)))
                .when(!primary, |d| d.border_1().border_color(c(color::BORDER)))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .child(label)
        };
        let buttons = div()
            .flex()
            .gap_2()
            .child(button("add-demos", "+ Add demos", true).on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.prompt_add_demos(false, cx)),
            ))
            .child(button("add-folder", "Add folder", false).on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.prompt_add_demos(true, cx)),
            ));

        let all_sub = match self.record(Scope::All) {
            Some((w, l, t)) if w + l + t > 0 => format!(
                "{} · {}",
                range_label(self.settings.last_n),
                record_text(w, l, t)
            ),
            _ => range_label(self.settings.last_n),
        };
        let all_item = self.sidebar_item(
            "All matches".into(),
            all_sub,
            None,
            self.scope == Scope::All,
            None,
            cx,
        );

        let demo_items: Vec<AnyElement> = self
            .demos_by_date()
            .into_iter()
            .map(|ix| {
                let d = &self.demos[ix];
                let (title, sub, badge) = match &d.status {
                    Status::Ready(s) => {
                        let (title, badge) = self.match_title(s);
                        (title, date_text(d), badge)
                    }
                    Status::Queued => (d.file_name.clone(), "Waiting…".into(), None),
                    Status::Analyzing => (d.file_name.clone(), "Analysing…".into(), None),
                    Status::Failed(e) => (d.file_name.clone(), format!("Failed: {e}"), None),
                };
                self.sidebar_item(
                    title,
                    sub,
                    badge,
                    self.scope == Scope::Demo(ix),
                    Some(ix),
                    cx,
                )
                .into_any_element()
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .w(px(280.))
            .h_full()
            .flex_none()
            .bg(c(color::PANEL))
            .border_r_1()
            .border_color(c(color::BORDER))
            .child(
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("CS2 Aim Tracker"),
                    )
                    .child(buttons),
            )
            .child(
                div()
                    .id("demo-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_4()
                    .gap_1()
                    .child(self.faceit_nav_item(cx))
                    .child(all_item)
                    .children(demo_items),
            )
    }

    /// "Ancient · 13–4" plus a W/L/T badge when we know which side you were on.
    fn match_title(&self, s: &DemoSummary) -> (String, Option<(&'static str, u32)>) {
        let map = pretty_map(&s.map);
        if let Some((mine, theirs, outcome)) = self.settings.me.and_then(|me| s.result_for(me)) {
            return (
                format!("{map} · {mine}–{theirs}"),
                Some(outcome_badge(outcome)),
            );
        }
        match s.score {
            Some(sc) => (format!("{map} · CT {}–{} T", sc.ct, sc.t), None),
            None => (map, None),
        }
    }

    fn sidebar_item(
        &self,
        title: String,
        subtitle: String,
        badge: Option<(&'static str, u32)>,
        selected: bool,
        demo_ix: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let scope = demo_ix.map_or(Scope::All, Scope::Demo);
        let id =
            SharedString::from(demo_ix.map_or("scope-all".to_string(), |ix| format!("demo-{ix}")));
        let mut row = div()
            .id(id.clone())
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .when(selected, |d| d.bg(c(color::PANEL_HOVER)))
            .hover(|s| s.bg(c(color::PANEL_HOVER)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_scope(scope, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c(color::MUTED))
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .when_some(badge, |d, (label, col)| {
                d.child(
                    div()
                        .px_2()
                        .rounded_sm()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .bg(Hsla::from(c(col)).opacity(0.18))
                        .text_color(c(col))
                        .child(label),
                )
            });
        if let Some(ix) = demo_ix {
            row = row.child(
                div()
                    .id(SharedString::from(format!("{id}-remove")))
                    .px_1()
                    .text_color(c(color::MUTED))
                    .hover(|s| s.text_color(c(color::BAD)))
                    .child("×")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.remove_demo(ix, cx);
                    })),
            );
        }
        row
    }

    fn render_main(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (scope_title, scope_sub) = match self.scope {
            Scope::All => {
                let n = self.summaries_in_scope().len();
                let title = match self.settings.last_n {
                    Some(limit) => format!("Last {limit} matches"),
                    None => "All matches".into(),
                };
                let mut sub = format!("{n} {} analysed", if n == 1 { "match" } else { "matches" });
                if let Some((w, l, t)) = self.record(Scope::All).filter(|r| r.0 + r.1 + r.2 > 0) {
                    sub = format!("{sub} · {}", record_text(w, l, t));
                }
                (title, sub)
            }
            Scope::Demo(i) => match self.demos.get(i) {
                Some(d) => match d.summary() {
                    Some(s) => {
                        let (title, badge) = self.match_title(s);
                        let result = match badge.map(|b| b.0) {
                            Some("W") => " · Win",
                            Some("L") => " · Loss",
                            Some("T") => " · Tie",
                            _ => "",
                        };
                        (
                            format!("{title}{result}"),
                            format!("{} · {}", date_text(d), d.file_name),
                        )
                    }
                    None => (d.file_name.clone(), String::new()),
                },
                None => (String::new(), String::new()),
            },
            Scope::Faceit => (String::new(), String::new()),
        };

        let range_picker = (self.scope == Scope::All).then(|| {
            div()
                .flex()
                .gap_1()
                .children(RANGE_CHOICES.iter().map(|&n| {
                    let selected = self.settings.last_n == n;
                    div()
                        .id(SharedString::from(format!("range-{}", n.unwrap_or(0))))
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .border_1()
                        .border_color(c(if selected {
                            color::ACCENT
                        } else {
                            color::BORDER
                        }))
                        .when(selected, |d| d.text_color(c(color::ACCENT)))
                        .hover(|s| s.bg(c(color::PANEL_HOVER)))
                        .child(n.map_or("All".to_string(), |n| format!("Last {n}")))
                        .on_click(
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.set_last_n(n, cx)),
                        )
                }))
        });

        let replay_view = matches!(self.scope, Scope::Demo(_)) && self.view() == View::Replay;
        let heat_view = self.view() == View::Heatmap;
        let tabs: &[(View, &str)] = if matches!(self.scope, Scope::Demo(_)) {
            &[(View::Stats, "Stats"), (View::Replay, "Replay"), (View::Heatmap, "Heatmaps")]
        } else {
            &[(View::Stats, "Stats"), (View::Heatmap, "Heatmaps")]
        };
        let view_tabs = (!self.demos.is_empty()).then(|| {
            div()
                .flex()
                .gap_1()
                .children(tabs.iter().map(|&(v, label)| {
                    let selected = self.view() == v;
                    button_owned(format!("view-{label}"), label)
                        .when(selected, |d| {
                            d.border_color(c(color::ACCENT)).text_color(c(color::ACCENT))
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_view(v, cx)
                        }))
                }))
        });

        let body: AnyElement = if self.demos.is_empty() {
            empty_state().into_any_element()
        } else if replay_view {
            self.render_replay(cx).into_any_element()
        } else if heat_view {
            self.render_heatmap(cx).into_any_element()
        } else {
            match self.my_stats() {
                Some(stats) => self.render_stats(&stats, cx).into_any_element(),
                None => self.render_pick_player(cx).into_any_element(),
            }
        };

        div()
            .id("main")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_scroll()
            .p_6()
            .gap_6()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child(scope_title),
                            )
                            .child(div().text_color(c(color::MUTED)).child(scope_sub)),
                    )
                    .children(range_picker)
                    .children(view_tabs),
            )
            .when(!self.demos.is_empty() && !replay_view, |d| {
                d.child(self.render_filters(cx))
            })
            .child(body)
            .when(self.my_stats().is_some() && !replay_view && !heat_view, |d| {
                d.child(self.render_player_switch(cx))
            })
    }

    /// Map and side filter chips.
    fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        fn chip(id: String, label: String, selected: bool) -> gpui::Stateful<Div> {
            div()
                .id(SharedString::from(id))
                .px_3()
                .py_1()
                .rounded_full()
                .border_1()
                .border_color(c(if selected {
                    color::ACCENT
                } else {
                    color::BORDER
                }))
                .when(selected, |d| d.text_color(c(color::ACCENT)))
                .cursor_pointer()
                .hover(|s| s.bg(c(color::PANEL_HOVER)))
                .child(label)
        }
        // Heatmaps show one map at a time, so there's no "All maps" there.
        let heat_view = self.view() == View::Heatmap;
        let heat_map = heat_view.then(|| self.heat_sources().map(|s| s.0)).flatten();
        let maps = (self.scope == Scope::All).then(|| {
            let mut options: Vec<Option<String>> = if heat_view { vec![] } else { vec![None] };
            options.extend(self.maps_played().into_iter().map(Some));
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(options.into_iter().map(|m| {
                    let label = m.as_deref().map_or("All maps".to_string(), pretty_map);
                    let selected = if heat_view { heat_map == m } else { self.map_filter == m };
                    chip(format!("map-{label}"), label, selected).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.set_map_filter(m.clone(), cx),
                    ))
                }))
        });
        let sides = div()
            .flex()
            .gap_1()
            .children(Side::ALL.into_iter().map(|side| {
                chip(
                    format!("side-{}", side.label()),
                    side.label().into(),
                    self.side == side,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_side(side, cx)))
            }));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .children(maps)
            .child(sides)
    }

    fn player_chips(&self, cx: &mut Context<Self>) -> Div {
        let me = self.settings.me;
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(
                self.players_in_scope()
                    .into_iter()
                    .map(|(id, name, matches)| {
                        let label = if matches > 1 {
                            format!("{name} ({matches})")
                        } else {
                            name
                        };
                        div()
                            .id(SharedString::from(format!("player-{id}")))
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .border_1()
                            .border_color(c(if Some(id) == me {
                                color::ACCENT
                            } else {
                                color::BORDER
                            }))
                            .bg(c(color::PANEL))
                            .cursor_pointer()
                            .hover(|s| s.bg(c(color::PANEL_HOVER)))
                            .child(label)
                            .on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| this.set_me(id, cx)),
                            )
                    }),
            )
    }

    fn render_pick_player(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let analysing = self
            .demos
            .iter()
            .any(|d| matches!(d.status, Status::Queued | Status::Analyzing));
        let players = self.players_in_scope();
        let msg = if players.is_empty() && analysing {
            "Analysing your demos. This takes a few seconds per demo the first time."
        } else if players.is_empty() {
            "No analysed demos here yet."
        } else if self.settings.me.is_some() {
            "You're not in this match. Pick a player to view their stats:"
        } else {
            "Which player are you? Pick yourself once and the app will remember it."
        };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_base().child(msg))
            .child(self.player_chips(cx))
    }

    fn render_player_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        section("Viewing player").child(self.player_chips(cx))
    }

    fn render_stats(&self, stats: &PlayerAimStats, cx: &mut Context<Self>) -> impl IntoElement {
        let o = &stats.overall;
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(stat_card(
                        "Headshot kills",
                        &o.headshot_kills,
                        "of your kills",
                    ))
                    .child(stat_card(
                        "Head hits",
                        &o.headshot_hits,
                        "of hits on the head",
                    ))
                    .child(stat_card(
                        "First bullet",
                        &o.first_bullet,
                        "first shots that hit",
                    ))
                    .child(stat_card(
                        "Spray (4+)",
                        &o.late_spray(),
                        "of bullets 4+ that hit",
                    ))
                    .child(stat_card("Accuracy", &o.accuracy, "of all bullets hit")),
            )
            .child(render_mechanics_cards(&stats.advanced))
            .child(render_insights(stats))
            .when_some(crate::extras::render_practice(stats), |d, p| d.child(p))
            .child(crate::extras::render_impact(&stats.impact))
            .when_some(self.render_death_review(cx), |d, r| d.child(r))
            .when_some(self.render_friends(), |d, f| d.child(f))
            .when_some(self.render_trends(), |d, t| d.child(t))
            .child(render_trading(&stats.advanced))
            .child(crate::extras::render_utility(&stats.utility))
            .child(render_movement(&stats.advanced))
            .child(render_duels(stats))
            .child(render_range_pressure(stats))
            .child(render_spray(o))
            .child(render_weapons(stats))
    }

    /// Per-match history of the key numbers, oldest to newest ("All matches" only).
    fn render_trends(&self) -> Option<AnyElement> {
        if self.scope != Scope::All {
            return None;
        }
        let me = self.settings.me?;
        let mut series: Vec<(String, PlayerAimStats)> = self
            .summaries_in_scope()
            .into_iter()
            .filter_map(|s| {
                let p = s.players.iter().find(|p| p.steam_id == me)?;
                Some((pretty_map(&s.map), self.side.pick(p)?.clone()))
            })
            .collect();
        if series.len() < 2 {
            return None;
        }
        series.reverse(); // oldest first

        type Getter = fn(&PlayerAimStats) -> Option<f32>;
        let rows: [(&str, Getter, &str, bool); 6] = [
            (
                "Headshot kills",
                |p| p.overall.headshot_kills.pct(),
                "%",
                true,
            ),
            ("First bullet", |p| p.overall.first_bullet.pct(), "%", true),
            ("Accuracy", |p| p.overall.accuracy.pct(), "%", true),
            (
                "Crosshair placement",
                |p| p.advanced.placement_deg(),
                "°",
                false,
            ),
            (
                "Time to damage",
                |p| p.advanced.time_to_damage_ms(),
                " ms",
                false,
            ),
            (
                "Shots while moving",
                |p| p.advanced.moving_first_bullets.pct(),
                "%",
                false,
            ),
        ];

        let body =
            rows.iter().map(|(label, get, unit, higher_better)| {
                let values: Vec<Option<f32>> = series.iter().map(|(_, p)| get(p)).collect();
                let max = values
                    .iter()
                    .flatten()
                    .fold(0.0f32, |a, &b| a.max(b))
                    .max(1.0);
                let first = values.iter().flatten().next().copied();
                let last = values.iter().flatten().last().copied();
                let trend = match (first, last) {
                    (Some(f), Some(l)) if (l - f).abs() > 0.05 * max => {
                        let better = (l > f) == *higher_better;
                        let arrow = if l > f { "↑" } else { "↓" };
                        Some((arrow, if better { color::GOOD } else { color::BAD }))
                    }
                    _ => None,
                };
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .py_1()
                    .child(div().w(px(170.)).flex_none().child(label.to_string()))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap_1()
                            .h(px(36.))
                            .flex_1()
                            .children(values.iter().zip(&series).map(|(v, _)| {
                                let h = v.map_or(2.0, |v| (v / max * 34.0).max(2.0));
                                div().flex_1().max_w(px(28.)).h(px(h)).rounded_sm().bg(
                                    if v.is_some() {
                                        c(color::NOTE)
                                    } else {
                                        c(color::BORDER)
                                    },
                                )
                            })),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .gap_1()
                            .child(last.map_or("–".into(), |l| format!("{l:.0}{unit}")))
                            .when_some(trend, |d, (arrow, col)| {
                                d.child(div().text_color(c(col)).child(arrow))
                            }),
                    )
            });
        Some(
            section("Trends")
                .child(
                    panel()
                        .flex()
                        .flex_col()
                        .children(body)
                        .child(
                            div()
                                .pt_2()
                                .text_xs()
                                .text_color(c(color::MUTED))
                                .child(format!(
                                    "One bar per match, oldest on the left: {}. Arrow compares your latest match to the first one shown.",
                                    series.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>().join(", ")
                                )),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn value_card(label: &str, value: Option<String>, hint: String) -> impl IntoElement {
    panel()
        .flex()
        .flex_col()
        .gap_1()
        .min_w(px(160.))
        .flex_1()
        .child(div().text_color(c(color::MUTED)).child(label.to_string()))
        .child(
            div()
                .text_3xl()
                .font_weight(FontWeight::BOLD)
                .child(value.unwrap_or_else(|| "–".into())),
        )
        .child(div().text_xs().text_color(c(color::MUTED)).child(hint))
}

fn render_mechanics_cards(a: &AdvancedCounts) -> impl IntoElement {
    let split = a.placement_split().map_or(String::new(), |(v, h)| {
        format!(" · {v:.1}° vertical, {h:.1}° sideways")
    });
    div()
        .flex()
        .flex_wrap()
        .gap_3()
        .child(value_card(
            "Crosshair placement",
            a.placement_deg().map(|d| format!("{d:.1}°")),
            format!("off the head when enemies appear{split}"),
        ))
        .child(value_card(
            "Time to damage",
            a.time_to_damage_ms().map(|m| format!("{m:.0} ms")),
            format!(
                "from enemy in view to first hit · {} fights",
                a.time_to_damage.count()
            ),
        ))
        .child(value_card(
            "Shots while moving",
            a.moving_first_bullets.pct().map(|p| format!("{p:.0}%")),
            format!(
                "of first bullets · {}/{}",
                a.moving_first_bullets.hits, a.moving_first_bullets.total
            ),
        ))
        .child(value_card(
            "Bullets per kill",
            a.bullets_per_kill().map(|b| format!("{b:.1}")),
            format!(
                "time to kill {}",
                a.time_to_kill_ms()
                    .map_or("–".into(), |m| format!("{m:.0} ms"))
            ),
        ))
}

/// A labelled horizontal bar for a hit rate, with the count beside it.
fn ratio_bar(label: &str, r: &Ratio, col: u32) -> impl IntoElement {
    let p = r.pct().unwrap_or(0.0);
    div()
        .flex()
        .items_center()
        .gap_3()
        .py_1()
        .child(div().w(px(190.)).flex_none().child(label.to_string()))
        .child(
            div()
                .flex_1()
                .h(px(10.))
                .rounded_sm()
                .bg(c(color::BORDER))
                .child(
                    div()
                        .h_full()
                        .rounded_sm()
                        .bg(c(col))
                        .w(gpui::relative((p / 100.0).clamp(0.0, 1.0))),
                ),
        )
        .child(
            div()
                .w(px(120.))
                .flex_none()
                .flex()
                .justify_end()
                .child(format!("{} ({}/{})", pct_text(r), r.hits, r.total)),
        )
}

pub(crate) fn note(text: &str) -> impl IntoElement {
    div()
        .pt_2()
        .text_xs()
        .text_color(c(color::MUTED))
        .child(text.to_string())
}

fn render_trading(a: &AdvancedCounts) -> impl IntoElement {
    let mut deaths: Vec<(&String, &Ratio)> = a
        .deaths_by_place
        .iter()
        .filter(|(k, _)| !k.ends_with("|Unknown"))
        .collect();
    deaths.sort_by_key(|(_, r)| std::cmp::Reverse(r.total));
    let mut kills: Vec<(&String, &u32)> = a
        .kills_by_place
        .iter()
        .filter(|(k, _)| !k.ends_with("|Unknown"))
        .collect();
    kills.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    let multi_map = a
        .deaths_by_place
        .keys()
        .chain(a.kills_by_place.keys())
        .filter_map(|k| k.split_once('|').map(|x| x.0))
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        > 1;
    let place_name = |key: &str| {
        let (map, place) = split_place(key);
        if multi_map {
            format!("{place} ({map})")
        } else {
            place
        }
    };

    let max_deaths = deaths.first().map_or(1, |d| d.1.total).max(1);
    let death_rows = deaths.iter().take(8).map(|(k, r)| {
        div()
            .flex()
            .items_center()
            .gap_3()
            .py_1()
            .child(
                div()
                    .w(px(220.))
                    .flex_none()
                    .truncate()
                    .child(place_name(k)),
            )
            .child(
                div().flex_1().h(px(10.)).child(
                    div()
                        .h_full()
                        .rounded_sm()
                        .bg(c(color::BAD))
                        .w(gpui::relative(r.total as f32 / max_deaths as f32)),
                ),
            )
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(format!("{} deaths · {} alone", r.total, r.hits)),
            )
    });
    let kill_spots = kills
        .iter()
        .take(6)
        .map(|(k, n)| format!("{} ({n})", place_name(k)))
        .collect::<Vec<_>>()
        .join(", ");

    section("Trading and positions").child(
        panel()
            .flex()
            .flex_col()
            .child(ratio_bar("Teammate in position", &a.deaths_covered, color::GOOD))
            .child(ratio_bar("Those deaths traded", &a.deaths_traded, color::GOOD))
            .child(ratio_bar("Your trade chances taken", &a.trades_made, color::GOOD))
            .child(
                div()
                    .pt_3()
                    .pb_1()
                    .text_color(c(color::MUTED))
                    .child("Where you die most"),
            )
            .children(death_rows)
            .when(!kill_spots.is_empty(), |d| {
                d.child(
                    div()
                        .pt_3()
                        .child(div().text_color(c(color::MUTED)).child("Where you get kills"))
                        .child(div().pt_1().child(kill_spots)),
                )
            })
            .child(note(
                "Someone is in position to trade when they see the killer within 3 s of the kill, or are within about 12 m of them. Trades only count deaths where that was possible. \"Teammate in position\" is the share of your deaths where someone could trade. \"Alone\" means nobody could.",
            )),
    )
}

fn render_movement(a: &AdvancedCounts) -> impl IntoElement {
    section("Movement and flicks").child(
        panel()
            .flex()
            .flex_col()
            .child(ratio_bar("Standing still", &a.still_accuracy, color::GOOD))
            .child(ratio_bar("Moving", &a.moving_accuracy, color::BAD))
            .child(div().h(px(8.)))
            .child(ratio_bar("Pre-aimed (<2° move)", &a.preaim_accuracy, color::NOTE))
            .child(ratio_bar("Small adjust (2–8°)", &a.adjust_accuracy, color::NOTE))
            .child(ratio_bar("Flick (>8°)", &a.flick_accuracy, color::NOTE))
            .child(note(
                "First-bullet hit rate. Movement is your speed when you fired; flicks are how far your crosshair moved in the 150 ms before the shot.",
            )),
    )
}

fn render_duels(stats: &PlayerAimStats) -> impl IntoElement {
    let a = &stats.advanced;
    let kills = stats.overall.headshot_kills.total;
    let specials = [
        ("Wallbangs", a.wallbang_kills),
        ("Through smoke", a.smoke_kills),
        ("No-scopes", a.noscope_kills),
        ("While flashed", a.blind_kills),
        ("In the air", a.air_kills),
    ];
    section("Duels").child(
        panel()
            .flex()
            .flex_col()
            .child(ratio_bar(
                "Opening duels won",
                &a.opening_duels,
                color::ACCENT,
            ))
            .child(ratio_bar(
                "1v1 clutches won",
                &a.clutches_1v1,
                color::ACCENT,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .pt_3()
                    .child(
                        div()
                            .text_color(c(color::MUTED))
                            .child(format!("Special kills (of {kills}):")),
                    )
                    .children(specials.iter().map(|(label, n)| {
                        div()
                            .px_2()
                            .rounded_md()
                            .border_1()
                            .border_color(c(color::BORDER))
                            .child(format!("{label} {n}"))
                    })),
            ),
    )
}

fn render_range_pressure(stats: &PlayerAimStats) -> impl IntoElement {
    let a = &stats.advanced;
    let o = &stats.overall;
    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(
            section("Accuracy by range").child(
                panel()
                    .flex()
                    .flex_col()
                    .children(
                        a.range_accuracy
                            .iter()
                            .zip(RANGE_LABELS)
                            .map(|(r, l)| ratio_bar(l, r, color::ACCENT)),
                    )
                    .child(note(
                        "Distance to the enemy nearest your crosshair when you fired.",
                    )),
            ),
        )
        .child(
            section("Under pressure").child(
                panel()
                    .flex()
                    .flex_col()
                    .child(ratio_bar("Normal (all shots)", &o.accuracy, color::GOOD))
                    .child(ratio_bar(
                        "After taking damage",
                        &a.hurt_accuracy,
                        color::BAD,
                    ))
                    .child(ratio_bar("While flashed", &a.flashed_accuracy, color::BAD))
                    .child(ratio_bar("In the air", &a.airborne_accuracy, color::BAD))
                    .child(note(
                        "\"After taking damage\" means within 1.5 s of being hit.",
                    )),
            ),
        )
}

fn empty_state() -> impl IntoElement {
    panel()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Add your first demo"))
        .child("Click \"+ Add demos\" or drop .dem files onto this window.")
        .child(
            div()
                .text_color(c(color::MUTED))
                .child("Matchmaking demos you download in CS2 are saved in Steam\\steamapps\\common\\Counter-Strike Global Offensive\\game\\csgo."),
        )
}

fn stat_card(label: &str, r: &Ratio, hint: &str) -> impl IntoElement {
    panel()
        .flex()
        .flex_col()
        .gap_1()
        .min_w(px(160.))
        .flex_1()
        .child(div().text_color(c(color::MUTED)).child(label.to_string()))
        .child(
            div()
                .text_3xl()
                .font_weight(FontWeight::BOLD)
                .child(pct_text(r)),
        )
        .child(
            div()
                .text_xs()
                .text_color(c(color::MUTED))
                .child(format!("{hint} · {}/{}", r.hits, r.total)),
        )
}

fn render_insights(stats: &PlayerAimStats) -> impl IntoElement {
    let list = insights(stats);
    let rows: Vec<AnyElement> = if list.is_empty() {
        vec![div()
            .text_color(c(color::MUTED))
            .child("Nothing stands out: your numbers are in the normal range.")
            .into_any_element()]
    } else {
        list.into_iter()
            .map(|i| {
                let (tag, col) = match i.kind {
                    InsightKind::Weakness => ("Work on", color::BAD),
                    InsightKind::Strength => ("Strength", color::GOOD),
                    InsightKind::Note => ("Note", color::NOTE),
                };
                div()
                    .flex()
                    .gap_3()
                    .p_3()
                    .rounded_md()
                    .bg(c(color::PANEL))
                    .border_l_4()
                    .border_color(c(col))
                    .child(
                        div()
                            .w(px(90.))
                            .flex_none()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(c(col))
                            .child(tag.to_uppercase()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(i.title))
                            .child(div().text_color(c(color::MUTED)).child(i.detail)),
                    )
                    .into_any_element()
            })
            .collect()
    };
    section("Strengths and weaknesses").children(rows)
}

fn render_spray(o: &AimCounts) -> impl IntoElement {
    const CHART_H: f32 = 140.;
    let max = o
        .spray
        .iter()
        .filter_map(|r| r.pct())
        .fold(30.0f32, f32::max);
    let bars = o.spray.iter().enumerate().map(|(i, r)| {
        let p = r.pct().unwrap_or(0.0);
        let label = if i == SPRAY_BUCKETS - 1 {
            format!("{}+", i + 1)
        } else {
            format!("{}", i + 1)
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .flex_1()
            .child(
                div()
                    .text_xs()
                    .text_color(c(color::MUTED))
                    .child(pct_text(r)),
            )
            .child(
                div()
                    .h(px(CHART_H))
                    .w_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .items_center()
                    .child(
                        div()
                            .w(px(22.))
                            .h(px((p / max * CHART_H).max(2.0)))
                            .rounded_sm()
                            .bg(bar_color(i)),
                    ),
            )
            .child(div().text_xs().child(label))
    });
    section("Hit rate by bullet in a spray").child(
        panel()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().gap_1().children(bars))
            .child(
                div()
                    .text_xs()
                    .text_color(c(color::MUTED))
                    .child("Rifles and SMGs only. A steep drop after the first bullets means recoil is beating you."),
            ),
    )
}

fn bar_color(i: usize) -> Hsla {
    let base: Hsla = c(color::ACCENT).into();
    base.opacity(1.0 - i as f32 * 0.06)
}

fn render_weapons(stats: &PlayerAimStats) -> impl IntoElement {
    fn cell(text: String, w: f32) -> Div {
        div().w(px(w)).flex_none().flex().justify_end().child(text)
    }
    let header = div()
        .flex()
        .text_xs()
        .text_color(c(color::MUTED))
        .pb_2()
        .border_b_1()
        .border_color(c(color::BORDER))
        .child(div().flex_1().min_w(px(120.)).child("Weapon"))
        .child(cell("Shots".into(), 90.))
        .child(cell("Accuracy".into(), 96.))
        .child(cell("1st bullet".into(), 96.))
        .child(cell("Head hits".into(), 96.))
        .child(cell("HS kills".into(), 90.));
    let rows = stats
        .weapons_by_usage()
        .into_iter()
        .filter(|(_, w)| w.accuracy.total >= 5)
        .take(10)
        .map(|(name, w)| {
            div()
                .flex()
                .py_1()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(120.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(pretty_weapon(name)),
                )
                .child(cell(w.accuracy.total.to_string(), 90.))
                .child(cell(pct_text(&w.accuracy), 96.))
                .child(cell(pct_text(&w.first_bullet), 96.))
                .child(cell(pct_text(&w.headshot_hits), 96.))
                .child(cell(pct_text(&w.headshot_kills), 90.))
        });
    section("By weapon").child(panel().flex().flex_col().child(header).children(rows))
}
