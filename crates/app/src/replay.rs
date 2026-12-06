//! 2D round replay: a top-down map drawn from where players walked, with
//! players, grenades, the bomb and kills, and a timeline to scrub through.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use aim_core::insights::pretty_weapon;
use aim_core::model::{BombKind, Frame, NadeKind, Team};
use aim_core::{MatchData, SteamId};
use gpui::{
    div, img, prelude::*, px, rgba, ClickEvent, Context, Div, FontWeight, ImageSource,
    MouseButton, MouseDownEvent, MouseMoveEvent, RenderImage, SharedString, Task,
};

use crate::ui::{button_owned, c, color, note, panel, section};
use crate::AimApp;

/// Size of the drawn map in pixels.
const MAP_PX: f32 = 640.0;
/// Resolution of the generated map image.
const GRID: usize = 512;
/// Number of clickable segments in the timeline.
const SEGMENTS: usize = 240;
/// Redraw interval while playing.
const FRAME_MS: u64 = 33;
pub const SPEEDS: [f32; 4] = [0.5, 1.0, 2.0, 4.0];

const T_COLOR: u32 = 0xe8a33d;
const CT_COLOR: u32 = 0x5b9bef;

pub enum ReplayLoad {
    Loading,
    Failed(String),
    Ready(Box<ReplayData>),
}

pub struct Replay {
    pub path: PathBuf,
    pub load: ReplayLoad,
    /// Advances playback; dropped (and stopped) with the replay.
    pub ticker: Option<Task<()>>,
}

/// World-to-map transform: a square of `size` units whose top-left corner is
/// (`min_x`, `max_y`).
#[derive(Clone, Copy)]
pub struct MapView {
    min_x: f32,
    max_y: f32,
    size: f32,
}

impl MapView {
    fn to_px(self, pos: [f32; 3]) -> (f32, f32) {
        (
            (pos[0] - self.min_x) / self.size * MAP_PX,
            (self.max_y - pos[1]) / self.size * MAP_PX,
        )
    }

    fn units_to_px(self, units: f32) -> f32 {
        units / self.size * MAP_PX
    }
}

/// One map image and the heights it covers (Nuke and Vertigo have two).
pub struct MapLevel {
    pub label: &'static str,
    pub min_z: f32,
    pub max_z: f32,
    pub img: Arc<RenderImage>,
}

pub struct ReplayData {
    pub data: MatchData,
    pub names: HashMap<SteamId, String>,
    pub levels: Vec<MapLevel>,
    pub level: usize,
    pub view: MapView,
    /// Why the real radar couldn't be used, if it couldn't.
    pub radar_error: Option<String>,
    pub round: usize,
    pub tick: f32,
    pub playing: bool,
    pub speed: f32,
}

impl ReplayData {
    pub fn new(data: MatchData) -> Self {
        let (levels, view, radar_error) = match crate::radar::load(&data.map) {
            Ok(mut radar) => {
                // Radar images have wide empty margins: crop to the drawn part.
                let (x0, y0, side) = crop_square(&radar.levels);
                for l in &mut radar.levels {
                    l.image = image::imageops::crop_imm(&l.image, x0, y0, side, side).to_image();
                }
                let view = MapView {
                    min_x: radar.pos_x + x0 as f32 * radar.scale,
                    max_y: radar.pos_y - y0 as f32 * radar.scale,
                    size: radar.scale * side as f32,
                };
                let n = radar.levels.len();
                let levels = radar
                    .levels
                    .into_iter()
                    .map(|l| MapLevel {
                        label: match (n, l.name.as_str()) {
                            (1, _) => "Map",
                            (_, "default") => "Upper",
                            (_, "lower") => "Lower",
                            _ => "Level",
                        },
                        min_z: l.min_z,
                        max_z: l.max_z,
                        img: Arc::new(to_render_image(l.image)),
                    })
                    .collect();
                (levels, view, None)
            }
            Err(e) => {
                let (img, view) = build_map_image(&data);
                let level = MapLevel {
                    label: "Map",
                    min_z: f32::MIN,
                    max_z: f32::MAX,
                    img: Arc::new(img),
                };
                (vec![level], view, Some(format!("{e:#}")))
            }
        };
        let names = data
            .players
            .iter()
            .map(|p| (p.steam_id, p.name.clone()))
            .collect();
        let tick = data.rounds.first().map_or(0.0, |r| r.start_tick as f32);
        Self {
            data,
            names,
            levels,
            level: 0,
            view,
            radar_error,
            round: 0,
            tick,
            playing: false,
            speed: 1.0,
        }
    }

    fn round_range(&self) -> (u32, u32) {
        self.data
            .rounds
            .get(self.round)
            .map_or((0, 0), |r| (r.start_tick, r.end_tick))
    }

    pub fn set_round(&mut self, round: usize) {
        if round < self.data.rounds.len() {
            self.round = round;
            self.tick = self.data.rounds[round].start_tick as f32;
        }
    }

    pub fn seek_fraction(&mut self, f: f32) {
        let (a, b) = self.round_range();
        self.tick = a as f32 + (b - a) as f32 * f.clamp(0.0, 1.0);
    }

    /// Moves playback forward by `secs` of real time. Returns false at the
    /// end of the round (playback stops there).
    pub fn advance(&mut self, secs: f32) {
        if !self.playing {
            return;
        }
        let (_, end) = self.round_range();
        self.tick += secs * self.data.tick_rate * self.speed;
        if self.tick >= end as f32 {
            self.tick = end as f32;
            self.playing = false;
        }
    }

    pub fn toggle_play(&mut self) {
        let (start, end) = self.round_range();
        if !self.playing && self.tick >= end as f32 {
            self.tick = start as f32;
        }
        self.playing = !self.playing;
    }

    /// The latest frame at or before `tick` (players can be missing for a few
    /// ticks around round changes).
    fn frame(&self, tick: u32) -> Option<&Frame> {
        let frames = &self.data.frames;
        let i = frames.partition_point(|f| f.tick <= tick);
        let f = frames.get(i.checked_sub(1)?)?;
        (tick - f.tick <= 32).then_some(f)
    }

    /// Where a player was just before `tick` (used for death markers).
    fn last_pos(&self, id: SteamId, tick: u32) -> Option<[f32; 3]> {
        (1..=16u32).find_map(|back| {
            let f = self.frame(tick.checked_sub(back)?)?;
            f.players.iter().find(|p| p.id == id).map(|p| p.pos)
        })
    }

    /// Is this height on the level being shown? (Always true on one-level maps.)
    fn on_level(&self, z: f32) -> bool {
        self.levels
            .get(self.level)
            .is_none_or(|l| z >= l.min_z && z < l.max_z)
    }

    fn name(&self, id: SteamId) -> &str {
        self.names.get(&id).map_or("?", |s| s.as_str())
    }
}

/// The smallest square (with a small margin) holding every visible pixel of
/// every level: (left, top, side).
fn crop_square(levels: &[crate::radar::Level]) -> (u32, u32, u32) {
    let Some(first) = levels.first() else {
        return (0, 0, 1);
    };
    let (w, h) = first.image.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for l in levels {
        for (x, y, p) in l.image.enumerate_pixels() {
            if p.0[3] > 16 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 < x0 || y1 < y0 {
        return (0, 0, w.min(h));
    }
    let side = ((x1 - x0).max(y1 - y0) + 24).min(w.min(h));
    let cx = (x0 + x1) / 2;
    let cy = (y0 + y1) / 2;
    let left = cx.saturating_sub(side / 2).min(w - side);
    let top = cy.saturating_sub(side / 2).min(h - side);
    (left, top, side)
}

/// Puts a radar PNG on the app background and converts it to opaque BGRA.
fn to_render_image(mut img: image::RgbaImage) -> RenderImage {
    let bg = [0x0d_u32, 0x0f, 0x14];
    for px in img.pixels_mut() {
        let [r, g, b, a] = px.0;
        let a = a as u32;
        let mix = |c: u8, bgc: u32| ((c as u32 * a + bgc * (255 - a)) / 255) as u8;
        px.0 = [mix(b, bg[2]), mix(g, bg[1]), mix(r, bg[0]), 0xff];
    }
    RenderImage::new(vec![image::Frame::new(img)])
}

/// Draws the map from every position players stood on during the match,
/// shaded by height. No game files needed, and it lines up exactly.
fn build_map_image(data: &MatchData) -> (RenderImage, MapView) {
    let points: Vec<[f32; 3]> = data
        .frames
        .iter()
        .step_by(2)
        .flat_map(|f| f.players.iter().map(|p| p.pos))
        .collect();

    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    let (mut min_z, mut max_z) = (f32::MAX, f32::MIN);
    for p in &points {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
        min_z = min_z.min(p[2]);
        max_z = max_z.max(p[2]);
    }
    if points.is_empty() {
        (min_x, max_x, min_y, max_y, min_z, max_z) = (-1.0, 1.0, -1.0, 1.0, 0.0, 1.0);
    }
    let size = (max_x - min_x).max(max_y - min_y) * 1.08 + 1.0;
    let cx = (min_x + max_x) / 2.0;
    let cy = (min_y + max_y) / 2.0;
    let view = MapView {
        min_x: cx - size / 2.0,
        max_y: cy + size / 2.0,
        size,
    };

    // Highest point seen in each cell, splatted a little so walkways are solid.
    let mut height = vec![f32::NAN; GRID * GRID];
    let r = 2i32;
    for p in &points {
        let gx = ((p[0] - view.min_x) / size * GRID as f32) as i32;
        let gy = ((view.max_y - p[1]) / size * GRID as f32) as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r * r + 1 {
                    continue;
                }
                let (x, y) = (gx + dx, gy + dy);
                if x < 0 || y < 0 || x >= GRID as i32 || y >= GRID as i32 {
                    continue;
                }
                let h = &mut height[y as usize * GRID + x as usize];
                if h.is_nan() || p[2] > *h {
                    *h = p[2];
                }
            }
        }
    }

    let z_span = (max_z - min_z).max(1.0);
    let bg = [0x0d, 0x0f, 0x14];
    let edge = [0x55, 0x60, 0x78];
    let mut buf = image::RgbaImage::new(GRID as u32, GRID as u32);
    for y in 0..GRID {
        for x in 0..GRID {
            let h = height[y * GRID + x];
            let rgb = if h.is_nan() {
                // Outline cells next to the walkable area.
                let near = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    nx >= 0
                        && ny >= 0
                        && (nx as usize) < GRID
                        && (ny as usize) < GRID
                        && !height[ny as usize * GRID + nx as usize].is_nan()
                });
                if near {
                    edge
                } else {
                    bg
                }
            } else {
                let t = ((h - min_z) / z_span).clamp(0.0, 1.0);
                let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
                [lerp(0x22, 0x3c), lerp(0x27, 0x46), lerp(0x33, 0x5c)]
            };
            // RenderImage wants BGRA.
            buf.put_pixel(x as u32, y as u32, image::Rgba([rgb[2], rgb[1], rgb[0], 0xff]));
        }
    }
    (RenderImage::new(vec![image::Frame::new(buf)]), view)
}

fn team_color(t: Team) -> u32 {
    match t {
        Team::T => T_COLOR,
        Team::Ct => CT_COLOR,
        Team::Unknown => color::MUTED,
    }
}

fn clock(ticks: f32, rate: f32) -> String {
    let s = (ticks / rate).max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A circle centred on (x, y).
fn circle(x: f32, y: f32, r: f32) -> Div {
    div()
        .absolute()
        .left(px(x - r))
        .top(px(y - r))
        .w(px(r * 2.0))
        .h(px(r * 2.0))
        .rounded_full()
}

impl AimApp {
    pub fn render_replay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(replay) = &self.replay else {
            return div().into_any_element();
        };
        match &replay.load {
            ReplayLoad::Loading => panel()
                .child("Loading the replay. Reading the demo takes a few seconds…")
                .into_any_element(),
            ReplayLoad::Failed(e) => panel()
                .text_color(c(color::BAD))
                .child(format!("Couldn't load the replay: {e}"))
                .into_any_element(),
            ReplayLoad::Ready(r) => self.render_replay_ready(r, cx).into_any_element(),
        }
    }

    fn render_replay_ready(&self, r: &ReplayData, cx: &mut Context<Self>) -> impl IntoElement {
        let me = self.me();
        let rate = r.data.tick_rate;
        let tick = r.tick as u32;
        let (start, end) = r.round_range();
        let view = r.view;

        // --- Map layers ---
        let mut layers: Vec<gpui::AnyElement> = Vec::new();
        layers.push(
            img(ImageSource::Render(r.levels[r.level].img.clone()))
                .absolute()
                .left_0()
                .top_0()
                .size(px(MAP_PX))
                .into_any_element(),
        );

        for n in &r.data.nades {
            let shown_until = match n.kind {
                NadeKind::Smoke | NadeKind::Fire => n.end_tick,
                _ => n.tick + (0.5 * rate) as u32,
            };
            if tick < n.tick || tick > shown_until || n.tick < start {
                continue;
            }
            let (x, y) = view.to_px(n.pos);
            let (radius, fill) = match n.kind {
                NadeKind::Smoke => (144.0, 0xb4bac4a0),
                NadeKind::Fire => (120.0, 0xff6a2a70),
                NadeKind::Flash => (60.0, 0xffffffb0),
                NadeKind::He => (90.0, 0xff3b3b80),
            };
            layers.push(
                circle(x, y, view.units_to_px(radius).max(4.0))
                    .bg(rgba(fill))
                    .when(!r.on_level(n.pos[2]), |d| d.opacity(0.3))
                    .into_any_element(),
            );
        }

        // Bomb: latest event in this round up to now.
        if let Some(b) = r
            .data
            .bomb
            .iter()
            .rfind(|b| b.tick >= start && b.tick <= tick)
        {
            if let Some(pos) = b.pos {
                let (x, y) = view.to_px(pos);
                let (fill, label) = match b.kind {
                    BombKind::Planted => (color::BAD, "C4"),
                    BombKind::Defused => (color::GOOD, "Defused"),
                    BombKind::Exploded => (0xff8800, "Boom"),
                };
                layers.push(
                    div()
                        .absolute()
                        .left(px(x - 7.0))
                        .top(px(y - 7.0))
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().w(px(14.)).h(px(14.)).rounded_sm().bg(c(fill)))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(c(fill))
                                .child(label),
                        )
                        .into_any_element(),
                );
            }
        }

        // Deaths so far this round.
        for k in r.data.kills.iter().filter(|k| k.tick >= start && k.tick <= tick) {
            if let Some(pos) = r.last_pos(k.victim, k.tick) {
                let (x, y) = view.to_px(pos);
                let mine = Some(k.victim) == me;
                layers.push(
                    div()
                        .absolute()
                        .left(px(x - 6.0))
                        .top(px(y - 9.0))
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(c(if mine { 0xffffff } else { 0x9097a5 }))
                        .when(!r.on_level(pos[2]), |d| d.opacity(0.3))
                        .child("✕")
                        .into_any_element(),
                );
            }
        }

        // Living players.
        if let Some(frame) = r.frame(tick) {
            for p in &frame.players {
                let (x, y) = view.to_px(p.pos);
                let is_me = Some(p.id) == me;
                let flashed = r.data.blinds.iter().any(|b| {
                    b.victim == p.id
                        && tick >= b.tick
                        && (tick - b.tick) as f32 <= b.seconds * rate
                });
                let yaw = p.yaw.to_radians();
                let (dx, dy) = (yaw.cos(), -yaw.sin());
                let col = team_color(p.team);
                let fade = if r.on_level(p.pos[2]) { 1.0 } else { 0.3 };
                layers.push(
                    circle(x + dx * 11.0, y + dy * 11.0, 2.5)
                        .bg(c(col))
                        .opacity(fade)
                        .into_any_element(),
                );
                layers.push(
                    circle(x, y, 7.0)
                        .bg(c(col))
                        .border_2()
                        .border_color(c(if is_me { 0xffffff } else { 0x111318 }))
                        .when(flashed, |d| d.bg(rgba(0xffffffd0)))
                        .opacity(fade)
                        .into_any_element(),
                );
                let name = r.name(p.id);
                let name: String = name.chars().take(12).collect();
                layers.push(
                    div()
                        .absolute()
                        .left(px(x + 9.0))
                        .top(px(y - 16.0))
                        .text_xs()
                        .whitespace_nowrap()
                        .text_color(c(if is_me { 0xffffff } else { 0xc9ced8 }))
                        .when(is_me, |d| d.font_weight(FontWeight::BOLD))
                        .opacity(fade)
                        .child(format!("{name} {}", p.health))
                        .into_any_element(),
                );
            }
        }

        let map = div()
            .relative()
            .flex_none()
            .size(px(MAP_PX))
            .overflow_hidden()
            .rounded_lg()
            .border_1()
            .border_color(c(color::BORDER))
            .children(layers);

        // --- Side panel: round info and kill feed ---
        let round = &r.data.rounds[r.round.min(r.data.rounds.len().saturating_sub(1))];
        let winner = match round.winner {
            Team::T => "T won",
            Team::Ct => "CT won",
            Team::Unknown => "",
        };
        let alive = |team: Team| {
            r.frame(tick)
                .map_or(0, |f| f.players.iter().filter(|p| p.team == team).count())
        };
        let feed = r
            .data
            .kills
            .iter()
            .filter(|k| k.tick >= start && k.tick <= tick)
            .map(|k| {
                let mine = Some(k.attacker) == me || Some(k.victim) == me;
                let side_of = |id: SteamId| {
                    r.frame(k.tick.saturating_sub(1))
                        .and_then(|f| f.players.iter().find(|p| p.id == id))
                        .map_or(Team::Unknown, |p| p.team)
                };
                let mut extra = String::new();
                if k.headshot {
                    extra.push_str(" HS");
                }
                if k.wallbang {
                    extra.push_str(" wall");
                }
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(mine, |d| d.bg(c(color::PANEL_HOVER)))
                    .child(div().text_color(c(color::MUTED)).child(clock((k.tick - start) as f32, rate)))
                    .child(div().text_color(c(team_color(side_of(k.attacker)))).child(r.name(k.attacker).to_string()))
                    .child(div().text_color(c(color::MUTED)).child(format!("{}{extra}", pretty_weapon(&k.weapon))))
                    .child(div().text_color(c(team_color(side_of(k.victim)))).child(r.name(k.victim).to_string()))
            });

        let level_buttons = (r.levels.len() > 1).then(|| {
            div().flex().gap_1().children(r.levels.iter().enumerate().map(|(i, l)| {
                button_owned(format!("level-{i}"), l.label)
                    .when(i == r.level, |d| {
                        d.border_color(c(color::ACCENT)).text_color(c(color::ACCENT))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.with_replay(cx, |r| r.level = i);
                    }))
            }))
        });

        let info = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap_3()
            .children(level_buttons)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("Round {}", r.round + 1)),
                    )
                    .child(div().text_color(c(color::MUTED)).child(format!(
                        "{} / {}{}",
                        clock(tick.saturating_sub(start) as f32, rate),
                        clock((end - start) as f32, rate),
                        if winner.is_empty() { String::new() } else { format!(" · {winner}") }
                    )))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(div().text_color(c(T_COLOR)).child(format!("T alive {}", alive(Team::T))))
                            .child(div().text_color(c(CT_COLOR)).child(format!("CT alive {}", alive(Team::Ct)))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(c(color::MUTED)).child("Kills"))
                    .children(feed),
            );

        section("Replay")
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_start()
                    .child(map)
                    .child(info),
            )
            .child(self.render_timeline(r, cx))
            .child(note(&match &r.radar_error {
                None => "Circles: grey smoke, orange fire, white flash, red HE. A white ring marks you, a white fill means flashed. On Nuke and Vertigo, players on the other level are faded.".to_string(),
                Some(e) => format!("Couldn't get the radar image ({e}), so the map is drawn from where players walked. Put {map}.png and {map}.txt from the game's overviews in the app's radars folder to use your own.", map = r.data.map),
            }))
    }

    fn render_timeline(&self, r: &ReplayData, cx: &mut Context<Self>) -> impl IntoElement {
        let me = self.me();
        let (start, end) = r.round_range();
        let span = (end - start).max(1) as f32;
        let frac = (r.tick - start as f32) / span;

        let rounds = div().flex().flex_wrap().gap_1().children(
            r.data.rounds.iter().enumerate().map(|(i, round)| {
                let selected = i == r.round;
                div()
                    .id(SharedString::from(format!("round-{i}")))
                    .w(px(28.))
                    .py_1()
                    .flex()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .border_1()
                    .border_color(c(if selected { color::ACCENT } else { color::BORDER }))
                    .border_b_2()
                    .border_color(c(if selected {
                        color::ACCENT
                    } else {
                        team_color(round.winner)
                    }))
                    .when(selected, |d| d.text_color(c(color::ACCENT)))
                    .hover(|s| s.bg(c(color::PANEL_HOVER)))
                    .child(format!("{}", i + 1))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.with_replay(cx, |r| r.set_round(i));
                    }))
            }),
        );

        // Kill markers per segment: your kill, your death, anything else.
        let seg_ticks = span / SEGMENTS as f32;
        let mut marks = vec![None; SEGMENTS];
        for k in r.data.kills.iter().filter(|k| k.tick >= start && k.tick <= end) {
            let s = (((k.tick - start) as f32 / seg_ticks) as usize).min(SEGMENTS - 1);
            let m = if Some(k.victim) == me {
                color::BAD
            } else if Some(k.attacker) == me {
                color::GOOD
            } else {
                0x8a91a0
            };
            if marks[s].is_none() || m != 0x8a91a0 {
                marks[s] = Some(m);
            }
        }
        let bar = div()
            .flex()
            .h(px(28.))
            .w_full()
            .rounded_md()
            .overflow_hidden()
            .bg(c(color::PANEL))
            .border_1()
            .border_color(c(color::BORDER))
            .cursor_pointer()
            .children((0..SEGMENTS).map(|s| {
                let f = (s as f32 + 0.5) / SEGMENTS as f32;
                let played = f <= frac;
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .when(played, |d| d.bg(rgba(0xf0a02040)))
                    .when_some(marks[s], |d, m| {
                        d.child(div().h(px(14.)).w_full().bg(c(m)))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.with_replay(cx, |r| r.seek_fraction(f));
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            this.with_replay(cx, |r| r.seek_fraction(f));
                        }
                    }))
            }));

        let play_label = if r.playing { "❚❚ Pause" } else { "▶ Play" };
        let n_rounds = r.data.rounds.len();
        let controls = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                button_owned("replay-prev".into(), "◀ Round")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.with_replay(cx, |r| r.set_round(r.round.saturating_sub(1)));
                    })),
            )
            .child(
                button_owned("replay-play".into(), play_label)
                    .border_color(c(color::ACCENT))
                    .text_color(c(color::ACCENT))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.with_replay(cx, |r| r.toggle_play());
                    })),
            )
            .child(
                button_owned("replay-next".into(), "Round ▶")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.with_replay(cx, |r| {
                            if r.round + 1 < n_rounds {
                                r.set_round(r.round + 1)
                            }
                        });
                    })),
            )
            .child(div().w(px(12.)))
            .children(SPEEDS.iter().map(|&s| {
                let selected = (r.speed - s).abs() < 0.01;
                button_owned(format!("speed-{s}"), &format!("{s}×"))
                    .when(selected, |d| {
                        d.border_color(c(color::ACCENT)).text_color(c(color::ACCENT))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.with_replay(cx, |r| r.speed = s);
                    }))
            }))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .gap_3()
                    .text_xs()
                    .text_color(c(color::MUTED))
                    .child(div().text_color(c(color::GOOD)).child("■ your kill"))
                    .child(div().text_color(c(color::BAD)).child("■ your death"))
                    .child("■ other kill"),
            );

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(rounds)
            .child(bar)
            .child(controls)
    }
}

/// Starts the playback timer for the open replay.
pub fn start_ticker(cx: &mut Context<AimApp>) -> Task<()> {
    cx.spawn(async move |this, cx| loop {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(FRAME_MS))
            .await;
        let alive = this.update(cx, |this, cx| {
            if let Some(Replay {
                load: ReplayLoad::Ready(r),
                ..
            }) = &mut this.replay
            {
                if r.playing {
                    r.advance(FRAME_MS as f32 / 1000.0);
                    cx.notify();
                }
            }
        });
        if alive.is_err() {
            return;
        }
    })
}
