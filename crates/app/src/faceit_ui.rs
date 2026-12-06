//! The "FACEIT & auto-import" page and its sidebar entry.

use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight, KeyDownEvent, SharedString,
    Window,
};

use crate::storage::Outcome;
use crate::ui::{button_owned, c, color, note, outcome_badge, panel, section, Field};
use crate::{AimApp, FaceitState, Scope, Status};

impl AimApp {
    pub(crate) fn faceit_nav_item(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sub = match &self.faceit {
            FaceitState::Loaded { profile, matches } => {
                let missing = matches
                    .iter()
                    .filter(|m| self.has_faceit_demo(&m.match_id).is_none())
                    .count();
                match missing {
                    0 => format!("{} · all demos added", profile.nickname),
                    n => format!("{} · {n} demos to get", profile.nickname),
                }
            }
            FaceitState::Loading => "Loading…".into(),
            FaceitState::Failed(_) => "Couldn't load, click to fix".into(),
            FaceitState::NotLinked => "Link account, watched folders".into(),
        };
        div()
            .id("nav-faceit")
            .flex()
            .flex_col()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .when(self.scope == Scope::Faceit, |d| d.bg(c(color::PANEL_HOVER)))
            .hover(|s| s.bg(c(color::PANEL_HOVER)))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child("FACEIT & auto-import"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(c(color::MUTED))
                    .truncate()
                    .child(sub),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_scope(Scope::Faceit, cx)))
    }

    fn text_field(
        &self,
        id: &'static str,
        which: Field,
        placeholder: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let f = match which {
            Field::Nick => &self.nick_field,
            Field::Key => &self.key_field,
        };
        let focused = f.focus.is_focused(window);
        let shown = if f.text.is_empty() {
            None
        } else if f.secret {
            Some("•".repeat(f.text.chars().count().min(40)))
        } else {
            Some(f.text.clone())
        };
        let handle = f.focus.clone();
        div()
            .id(id)
            .track_focus(&f.focus)
            .flex()
            .items_center()
            .w(px(360.))
            .h(px(34.))
            .px_3()
            .rounded_md()
            .bg(c(color::BG))
            .border_1()
            .border_color(c(if focused {
                color::ACCENT
            } else {
                color::BORDER
            }))
            .cursor_text()
            .on_click(move |_, window, _| window.focus(&handle))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                let field = match which {
                    Field::Nick => &mut this.nick_field,
                    Field::Key => &mut this.key_field,
                };
                if field.handle_key(ev, cx) {
                    this.link_faceit(cx);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(match shown {
                Some(t) => div().child(t),
                None => div()
                    .text_color(c(color::MUTED))
                    .child(placeholder.to_string()),
            })
            .when(focused, |d| {
                d.child(div().w(px(1.)).h(px(16.)).bg(c(color::TEXT)))
            })
    }

    fn render_match_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let (profile, matches) = match &self.faceit {
            FaceitState::NotLinked => return note("Not linked yet.").into_any_element(),
            FaceitState::Loading => {
                return div()
                    .child("Loading your FACEIT matches…")
                    .into_any_element()
            }
            FaceitState::Failed(e) => {
                return div()
                    .text_color(c(color::BAD))
                    .child(e.clone())
                    .into_any_element()
            }
            FaceitState::Loaded { profile, matches } => (profile, matches),
        };

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .pb_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                "{} · level {} · {} Elo",
                profile.nickname,
                profile.level.map_or("–".into(), |l| l.to_string()),
                profile.elo.map_or("–".into(), |e| e.to_string()),
            )))
            .child(
                button_owned("faceit-refresh".into(), "Refresh")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_faceit(cx))),
            );

        let rows: Vec<AnyElement> = matches
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let when = chrono::DateTime::from_timestamp(m.finished_at, 0)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%a %-d %b, %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                let score = match (m.my_score, m.their_score) {
                    (Some(a), Some(b)) => format!("{a}–{b}"),
                    _ => "–".into(),
                };
                let badge = m
                    .won
                    .map(|w| outcome_badge(if w { Outcome::Win } else { Outcome::Loss }));
                let status: AnyElement = match self.has_faceit_demo(&m.match_id) {
                    Some(d) => {
                        let ix = self
                            .demos
                            .iter()
                            .position(|x| x.path == d.path)
                            .unwrap_or(0);
                        let label = match d.status {
                            Status::Ready(_) => "Added · view",
                            Status::Failed(_) => "Couldn't read demo",
                            _ => "Analysing…",
                        };
                        div()
                            .id(SharedString::from(format!("fm-view-{i}")))
                            .text_color(c(color::GOOD))
                            .cursor_pointer()
                            .child(label)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_scope(Scope::Demo(ix), cx)
                            }))
                            .into_any_element()
                    }
                    None => {
                        let url = m.url.clone();
                        button_owned(format!("fm-get-{i}"), "Get demo ↗")
                            .on_click(move |_, _, cx| cx.open_url(&url))
                            .into_any_element()
                    }
                };
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .py_1()
                    .border_b_1()
                    .border_color(c(color::BORDER))
                    .child(div().w(px(170.)).child(when))
                    .child(div().w(px(60.)).child(score))
                    .child(div().w(px(30.)).children(badge.map(|(l, col)| {
                        div()
                            .text_color(c(col))
                            .font_weight(FontWeight::BOLD)
                            .child(l)
                    })))
                    .child(div().flex_1())
                    .child(status)
                    .into_any_element()
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(header)
            .children(rows)
            .child(note(
                "\"Get demo\" opens the match room on FACEIT. Click \"Watch demo\" there to download it; the app picks it up from your Downloads folder automatically.",
            ))
            .into_any_element()
    }

    pub(crate) fn render_faceit(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let link_form = panel()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(110.)).child("Nickname"))
                    .child(self.text_field(
                        "faceit-nick",
                        Field::Nick,
                        "Your FACEIT nickname",
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(110.)).child("API key"))
                    .child(self.text_field(
                        "faceit-key",
                        Field::Key,
                        "Click, then paste with Ctrl+V",
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button_owned("faceit-link".into(), "Save and load matches")
                            .bg(c(color::ACCENT))
                            .text_color(c(color::BG))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.link_faceit(cx)
                            })),
                    )
                    .when(!self.settings.faceit.nickname.is_empty(), |d| {
                        d.child(button_owned("faceit-unlink".into(), "Unlink").on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.unlink_faceit(cx)),
                        ))
                    })
                    .child(
                        button_owned("faceit-keys".into(), "Get a free API key ↗").on_click(
                            |_, _, cx| cx.open_url("https://developers.faceit.com/apps"),
                        ),
                    ),
            )
            .child(note(
                "On developers.faceit.com: create an app, open API Keys, create a Client-side key and paste it here. It's only stored on this computer.",
            ));

        let folders = self.settings.watch_folders();
        let folder_rows: Vec<AnyElement> = folders
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let f2 = f.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(div().flex_1().truncate().child(f.display().to_string()))
                    .child(
                        div()
                            .id(SharedString::from(format!("wf-rm-{i}")))
                            .px_1()
                            .text_color(c(color::MUTED))
                            .cursor_pointer()
                            .hover(|s| s.text_color(c(color::BAD)))
                            .child("×")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.remove_watch_folder(&f2, cx)
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let no_folders = folders.is_empty();

        div()
            .id("faceit-page")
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
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .child("FACEIT & auto-import"),
            )
            .child(section("FACEIT account").child(link_form))
            .child(
                section("Your recent FACEIT matches")
                    .child(panel().child(self.render_match_list(cx))),
            )
            .child(
                section("Watched folders").child(
                    panel()
                        .flex()
                        .flex_col()
                        .children(folder_rows)
                        .when(no_folders, |d| d.child(note("No folders watched.")))
                        .child(
                            div().pt_2().flex().child(
                                button_owned("wf-add".into(), "+ Watch a folder").on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.add_watch_folder(cx)
                                    }),
                                ),
                            ),
                        )
                        .child(note(
                            "New .dem, .dem.zst and .dem.gz files in these folders are added automatically within about 10 seconds.",
                        )),
                ),
            )
    }
}
