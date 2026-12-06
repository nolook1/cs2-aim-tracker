//! Rendering for the main window.

use aim_core::insights::pretty_weapon;
use aim_core::metrics::SPRAY_BUCKETS;
use aim_core::{insights, AimCounts, InsightKind, PlayerAimStats, Ratio};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, ClickEvent, Context, Div, ExternalPaths, FontWeight,
    Hsla, Rgba, SharedString, Window,
};

use crate::{AimApp, Scope, Status};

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
        let add_button = div()
            .id("add-demos")
            .px_3()
            .py_2()
            .rounded_md()
            .bg(c(color::ACCENT))
            .text_color(c(color::BG))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .child("+ Add demos")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.prompt_add_demos(cx)));

        let all_item = self.sidebar_item(
            "scope-all".into(),
            "All matches".into(),
            match self.demos.len() {
                1 => "1 demo".to_string(),
                n => format!("{n} demos"),
            },
            self.scope == Scope::All,
            None,
            cx,
        );

        let demo_items: Vec<AnyElement> = self
            .demos
            .iter()
            .enumerate()
            .map(|(ix, d)| {
                let (title, sub) = match &d.status {
                    Status::Ready(s) => (pretty_map(&s.map), d.file_name.clone()),
                    Status::Queued => (d.file_name.clone(), "Waiting…".into()),
                    Status::Analyzing => (d.file_name.clone(), "Analysing…".into()),
                    Status::Failed(e) => (d.file_name.clone(), format!("Failed: {e}")),
                };
                self.sidebar_item(
                    SharedString::from(format!("demo-{ix}")),
                    title,
                    sub,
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
            .w(px(260.))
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
                    .child(add_button),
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

    fn sidebar_item(
        &self,
        id: SharedString,
        title: String,
        subtitle: String,
        selected: bool,
        demo_ix: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let scope = demo_ix.map_or(Scope::All, Scope::Demo);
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
            );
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
        let scope_title = match self.scope {
            Scope::All => "All matches".to_string(),
            Scope::Demo(i) => match self.demos.get(i).map(|d| &d.status) {
                Some(Status::Ready(s)) => {
                    format!("{} · {}", pretty_map(&s.map), self.demos[i].file_name)
                }
                _ => self
                    .demos
                    .get(i)
                    .map(|d| d.file_name.clone())
                    .unwrap_or_default(),
            },
        };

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
                            .text_2xl()
                            .font_weight(FontWeight::BOLD)
                            .child(scope_title),
                    )
                    .when_some(self.my_stats(), |d, s| {
                        d.child(div().text_color(c(color::MUTED)).child(format!(
                            "{} · {} {}",
                            s.name,
                            s.matches,
                            if s.matches == 1 { "match" } else { "matches" }
                        )))
                    }),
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
