//! Rendering for the main window.

use aim_core::insights::pretty_weapon;
use aim_core::metrics::SPRAY_BUCKETS;
use aim_core::{insights, AimCounts, InsightKind, PlayerAimStats, Ratio};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, ClickEvent, Context, Div, ExternalPaths, FontWeight,
    Hsla, Rgba, SharedString, Window,
};

use crate::storage::{DemoSummary, Outcome};
use crate::{AimApp, Demo, Scope, Status, RANGE_CHOICES};

mod color {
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

fn c(hex: u32) -> Rgba {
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

fn outcome_badge(o: Outcome) -> (&'static str, u32) {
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

fn section(title: &str) -> Div {
    div().flex().flex_col().gap_3().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(color::MUTED))
            .child(title.to_uppercase()),
    )
}

fn panel() -> Div {
    div()
        .bg(c(color::PANEL))
        .border_1()
        .border_color(c(color::BORDER))
        .rounded_lg()
        .p_4()
}

impl Render for AimApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(self.render_main(cx))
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

        let body: AnyElement = if self.demos.is_empty() {
            empty_state().into_any_element()
        } else {
            match self.my_stats() {
                Some(stats) => self.render_stats(&stats).into_any_element(),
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
                    .children(range_picker),
            )
            .child(body)
            .when(self.my_stats().is_some(), |d| {
                d.child(self.render_player_switch(cx))
            })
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

    fn render_stats(&self, stats: &PlayerAimStats) -> impl IntoElement {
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
            .child(render_insights(stats))
            .child(render_spray(o))
            .child(render_weapons(stats))
    }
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
