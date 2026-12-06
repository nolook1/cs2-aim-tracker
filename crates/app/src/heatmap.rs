//! Heatmaps on the radar: where you spend time, kill, die, win fights, get
//! killed from, deal damage and throw utility. Works for one match or many.

use std::sync::Arc;

use aim_core::heat::{HeatPoints, Pos};
use gpui::{
    div, img, prelude::*, px, ClickEvent, Context, FontWeight, ImageSource, RenderImage,
    SharedString,
};

use crate::radar;
use crate::ui::{button_owned, c, color, note, panel, section};
use crate::{AimApp, Scope, Side};

/// Size of the heatmap on screen.
const MAP_PX: f32 = 640.0;
/// Heat grid cell size in world units (a bit more than a player's width).
const CELL: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HeatLayer {
    #[default]
    Presence,
    Kills,
    Deaths,
    Fights,
    KilledFrom,
    Damage,
    Utility,
}

impl HeatLayer {
    pub const ALL: [HeatLayer; 7] = [
        HeatLayer::Presence,
        HeatLayer::Kills,
        HeatLayer::Deaths,
        HeatLayer::Fights,
        HeatLayer::KilledFrom,
        HeatLayer::Damage,
        HeatLayer::Utility,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HeatLayer::Presence => "Where you play",
            HeatLayer::Kills => "Where you get kills",
            HeatLayer::Deaths => "Where you die",
            HeatLayer::Fights => "Where you win fights",
            HeatLayer::KilledFrom => "Where you're killed from",
            HeatLayer::Damage => "Where you deal damage",
            HeatLayer::Utility => "Your utility",
        }
    }

    fn explain(self) -> &'static str {
        match self {
            HeatLayer::Presence => "Where you spend your time alive. Brighter means more time.",
            HeatLayer::Kills => "Where you were standing when you got a kill.",
            HeatLayer::Deaths => "Where you died.",
            HeatLayer::Fights => {
                "Kills against deaths by area: green where you get more kills than you die, red where you die more."
            }
            HeatLayer::KilledFrom => {
                "Where the enemy stood when they killed you. Look out for these angles."
            }
            HeatLayer::Damage => "Where you were standing when your bullets hit an enemy.",
            HeatLayer::Utility => {
                "Where your grenades went off: grey smoke, orange fire, yellow flash, red HE."
            }
        }
    }
}

pub enum HeatState {
    Loading,
    Failed(String),
    Ready {
        img: Arc<RenderImage>,
        /// Level button labels (more than one on Nuke and Vertigo).
        levels: Vec<&'static str>,
        /// Events or samples drawn.
        count: usize,
        /// Set when the real radar couldn't be loaded.
        radar_error: Option<String>,
    },
}

pub struct HeatCache {
    pub key: String,
    pub state: HeatState,
}

/// What to draw, gathered on the UI thread and drawn in the background.
struct Job {
    map: String,
    layer: HeatLayer,
    level: usize,
    points: HeatPoints,
}

impl AimApp {
    /// The map shown in the heatmap and the matches it draws from.
    pub fn heat_sources(&self) -> Option<(String, Vec<&crate::storage::DemoSummary>)> {
        match self.scope {
            Scope::Demo(i) => {
                let s = self.demos.get(i)?.summary()?;
                Some((s.map.clone(), vec![s]))
            }
            Scope::All => {
                let map = self
                    .map_filter
                    .clone()
                    .or_else(|| self.maps_played().into_iter().next())?;
                let me = self.settings.me;
                let it = self
                    .demos_by_date()
                    .into_iter()
                    .filter_map(|i| self.demos[i].summary())
                    .filter(|s| me.is_none_or(|id| s.has_player(id)))
                    .filter(|s| s.map == map);
                let v = match self.settings.last_n {
                    Some(n) => it.take(n as usize).collect(),
                    None => it.collect(),
                };
                Some((map, v))
            }
            Scope::Faceit => None,
        }
    }

    /// Starts drawing the heatmap if what should be shown changed.
    pub fn ensure_heat(&mut self, cx: &mut Context<Self>) {
        let Some(me) = self.settings.me else {
            return;
        };
        let Some((map, sources)) = self.heat_sources() else {
            return;
        };
        let mut points = HeatPoints::default();
        for s in &sources {
            if let Some(h) = s.heat.get(&me) {
                if self.side != Side::Ct {
                    points.merge(&h.t);
                }
                if self.side != Side::T {
                    points.merge(&h.ct);
                }
            }
        }
        let key = format!(
            "{map}|{:?}|{}|{}|{me}|{}|{}",
            self.heat_layer,
            self.side.label(),
            self.heat_level,
            sources.len(),
            points.presence.len()
        );
        if self.heat.as_ref().is_some_and(|h| h.key == key) {
            return;
        }
        self.heat = Some(HeatCache {
            key: key.clone(),
            state: HeatState::Loading,
        });
        let job = Job {
            map,
            layer: self.heat_layer,
            level: self.heat_level,
            points,
        };
        let task = cx.background_executor().spawn(async move { draw(job) });
        cx.spawn(async move |this, cx| {
            let state = task.await;
            this.update(cx, |this, cx| {
                if let Some(h) = this.heat.as_mut().filter(|h| h.key == key) {
                    h.state = state;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn render_heatmap(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.settings.me.is_none() {
            return panel()
                .child("Pick yourself on the Stats tab first.")
                .into_any_element();
        }
        let n_matches = self.heat_sources().map_or(0, |s| s.1.len());

        let map_view = match self.heat.as_ref().map(|h| &h.state) {
            Some(HeatState::Ready { img: image, .. }) => div()
                .flex_none()
                .size(px(MAP_PX))
                .rounded_lg()
                .overflow_hidden()
                .border_1()
                .border_color(c(color::BORDER))
                .child(img(ImageSource::Render(image.clone())).size(px(MAP_PX)))
                .into_any_element(),
            Some(HeatState::Failed(e)) => panel()
                .w(px(MAP_PX))
                .text_color(c(color::BAD))
                .child(format!("Couldn't draw the heatmap: {e}"))
                .into_any_element(),
            _ => panel()
                .w(px(MAP_PX))
                .h(px(MAP_PX))
                .flex()
                .items_center()
                .justify_center()
                .text_color(c(color::MUTED))
                .child("Drawing…")
                .into_any_element(),
        };

        let (levels, count, radar_error) = match self.heat.as_ref().map(|h| &h.state) {
            Some(HeatState::Ready {
                levels,
                count,
                radar_error,
                ..
            }) => (levels.clone(), *count, radar_error.clone()),
            _ => (Vec::new(), 0, None),
        };

        let layer_buttons = div().flex().flex_col().gap_1().children(HeatLayer::ALL.map(|l| {
            let selected = self.heat_layer == l;
            div()
                .id(SharedString::from(format!("heat-{l:?}")))
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(c(if selected { color::ACCENT } else { color::BORDER }))
                .when(selected, |d| d.text_color(c(color::ACCENT)).bg(c(color::PANEL)))
                .cursor_pointer()
                .hover(|s| s.bg(c(color::PANEL_HOVER)))
                .child(l.label())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.heat_layer = l;
                    cx.notify();
                }))
        }));

        let level_buttons = (levels.len() > 1).then(|| {
            div().flex().gap_1().children(levels.iter().enumerate().map(|(i, label)| {
                button_owned(format!("heat-level-{i}"), label)
                    .when(i == self.heat_level, |d| {
                        d.border_color(c(color::ACCENT)).text_color(c(color::ACCENT))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.heat_level = i;
                        cx.notify();
                    }))
            }))
        });

        let what = match self.heat_layer {
            HeatLayer::Presence => "seconds",
            HeatLayer::Damage => "hits",
            HeatLayer::Utility => "grenades",
            HeatLayer::Fights => "kills and deaths",
            HeatLayer::Kills => "kills",
            _ => "deaths",
        };
        let side_panel = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap_3()
            .children(level_buttons)
            .child(layer_buttons)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(self.heat_layer.label()))
                    .child(div().text_color(c(color::MUTED)).child(self.heat_layer.explain()))
                    .child(div().text_color(c(color::MUTED)).child(format!(
                        "{count} {what} from {n_matches} {}",
                        if n_matches == 1 { "match" } else { "matches" }
                    ))),
            );

        section("Heatmap")
            .child(div().flex().gap_4().items_start().child(map_view).child(side_panel))
            .when_some(radar_error, |d, e| {
                d.child(note(&format!(
                    "Couldn't get the radar image ({e}), so only the heat is shown."
                )))
            })
            .into_any_element()
    }
}

/// Draws the heatmap over the radar. Runs off the UI thread.
fn draw(job: Job) -> HeatState {
    match draw_inner(job) {
        Ok(s) => s,
        Err(e) => HeatState::Failed(format!("{e:#}")),
    }
}

fn draw_inner(job: Job) -> anyhow::Result<HeatState> {
    let all_pts: Vec<Pos> = match job.layer {
        HeatLayer::Presence => job.points.presence.clone(),
        HeatLayer::Kills => job.points.kills.clone(),
        HeatLayer::Deaths => job.points.deaths.clone(),
        HeatLayer::Fights => [job.points.kills.clone(), job.points.deaths.clone()].concat(),
        HeatLayer::KilledFrom => job.points.killed_from.clone(),
        HeatLayer::Damage => job.points.damage.clone(),
        HeatLayer::Utility => job.points.nades.iter().map(|n| [n[0], n[1], n[2]]).collect(),
    };

    // Base image and its world transform.
    let (base, min_x, max_y, size, labels, ranges, radar_error) =
        match radar::load_cropped(&job.map) {
            Ok(r) => {
                let n = r.levels.len();
                let labels: Vec<&'static str> =
                    r.levels.iter().map(|l| radar::level_label(n, &l.name)).collect();
                let ranges: Vec<(f32, f32)> = r.levels.iter().map(|l| (l.min_z, l.max_z)).collect();
                let level = job.level.min(n - 1);
                let base = r.levels[level].image.clone();
                (base, r.min_x, r.max_y, r.size, labels, ranges, None)
            }
            Err(e) => {
                // No radar: frame the points on a plain background.
                let presence = &job.points.presence;
                let src = if presence.is_empty() { &all_pts } else { presence };
                let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                for p in src {
                    x0 = x0.min(p[0] as f32);
                    x1 = x1.max(p[0] as f32);
                    y0 = y0.min(p[1] as f32);
                    y1 = y1.max(p[1] as f32);
                }
                if src.is_empty() {
                    (x0, x1, y0, y1) = (-1000.0, 1000.0, -1000.0, 1000.0);
                }
                let size = (x1 - x0).max(y1 - y0) * 1.1 + 1.0;
                let base = image::RgbaImage::from_pixel(640, 640, image::Rgba([0, 0, 0, 0]));
                let (cxw, cyw) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                (
                    base,
                    cxw - size / 2.0,
                    cyw + size / 2.0,
                    size,
                    vec!["Map"],
                    vec![(f32::MIN, f32::MAX)],
                    Some(format!("{e:#}")),
                )
            }
        };
    let (lo, hi) = ranges[job.level.min(ranges.len() - 1)];
    let on_level = |p: &[i16]| (p[2] as f32) >= lo && (p[2] as f32) < hi;

    let w = base.width() as usize;
    let to_img = |x: f32, y: f32| ((x - min_x) / size * w as f32, (max_y - y) / size * w as f32);

    // Dim the radar so the heat stands out, on the app background.
    let mut out = image::RgbaImage::new(w as u32, w as u32);
    let bg = [0x0d as f32, 0x0f as f32, 0x14 as f32];
    for (o, p) in out.pixels_mut().zip(base.pixels()) {
        let a = p.0[3] as f32 / 255.0;
        let mut rgb = [0f32; 3];
        for i in 0..3 {
            rgb[i] = (p.0[i] as f32 * 0.55) * a + bg[i] * (1.0 - a);
        }
        o.0 = [rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, 255];
    }

    let count;
    if job.layer == HeatLayer::Utility {
        let nades: Vec<&[i16; 4]> = job.points.nades.iter().filter(|n| on_level(&n[..])).collect();
        count = nades.len();
        let r = (w as f32 / 110.0).max(4.0);
        for n in nades {
            let (x, y) = to_img(n[0] as f32, n[1] as f32);
            let col = match n[3] {
                0 => [0x9a, 0xa0, 0xaa],
                1 => [0xff, 0x9a, 0x1a],
                2 => [0xff, 0xf6, 0x9a],
                _ => [0xe0, 0x30, 0x30],
            };
            disc(&mut out, x, y, r, col, 0.8);
        }
    } else {
        // Accumulate on a coarse grid, then blur.
        let g = ((size / CELL).ceil() as usize).max(8);
        let grid_of = |pts: &[Pos]| -> Vec<f32> {
            let mut grid = vec![0f32; g * g];
            for p in pts.iter().filter(|p| on_level(&p[..])) {
                let gx = ((p[0] as f32 - min_x) / size * g as f32) as isize;
                let gy = ((max_y - p[1] as f32) / size * g as f32) as isize;
                if gx >= 0 && gy >= 0 && (gx as usize) < g && (gy as usize) < g {
                    grid[gy as usize * g + gx as usize] += 1.0;
                }
            }
            // Kills and deaths are sparse: spread them more than time spent.
            let passes = match job.layer {
                HeatLayer::Presence | HeatLayer::Damage => 2,
                _ => 4,
            };
            blur(&grid, g, passes)
        };
        let sample = |grid: &[f32], fx: f32, fy: f32| -> f32 {
            // Bilinear lookup in grid coordinates.
            let x = (fx - 0.5).clamp(0.0, (g - 1) as f32);
            let y = (fy - 0.5).clamp(0.0, (g - 1) as f32);
            let (x0, y0) = (x.floor() as usize, y.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(g - 1), (y0 + 1).min(g - 1));
            let (tx, ty) = (x - x0 as f32, y - y0 as f32);
            let a = grid[y0 * g + x0] * (1.0 - tx) + grid[y0 * g + x1] * tx;
            let b = grid[y1 * g + x0] * (1.0 - tx) + grid[y1 * g + x1] * tx;
            a * (1.0 - ty) + b * ty
        };

        if job.layer == HeatLayer::Fights {
            let kills: Vec<Pos> = job.points.kills.clone();
            let deaths: Vec<Pos> = job.points.deaths.clone();
            count = kills.iter().chain(&deaths).filter(|p| on_level(&p[..])).count();
            let kg = grid_of(&kills);
            let dg = grid_of(&deaths);
            let total: Vec<f32> = kg.iter().zip(&dg).map(|(k, d)| k + d).collect();
            let norm = percentile_max(&total);
            for y in 0..w {
                for x in 0..w {
                    let fx = x as f32 / w as f32 * g as f32;
                    let fy = y as f32 / w as f32 * g as f32;
                    let (k, d) = (sample(&kg, fx, fy), sample(&dg, fx, fy));
                    let dens = ((k + d) / norm).min(1.0);
                    if dens < 0.04 {
                        continue;
                    }
                    let bal = (k - d) / (k + d).max(1e-6); // -1 (deaths) .. 1 (kills)
                    let col = if bal >= 0.0 {
                        lerp3([0xf0, 0xd0, 0x40], [0x3c, 0xd0, 0x70], bal)
                    } else {
                        lerp3([0xf0, 0xd0, 0x40], [0xf0, 0x40, 0x3c], -bal)
                    };
                    let alpha = smooth(dens, 0.04, 0.35) * 0.8;
                    blend(&mut out, x, y, col, alpha);
                }
            }
        } else {
            count = all_pts.iter().filter(|p| on_level(&p[..])).count();
            let grid = grid_of(&all_pts);
            let norm = percentile_max(&grid);
            for y in 0..w {
                for x in 0..w {
                    let fx = x as f32 / w as f32 * g as f32;
                    let fy = y as f32 / w as f32 * g as f32;
                    let t = (sample(&grid, fx, fy) / norm).min(1.0);
                    if t < 0.03 {
                        continue;
                    }
                    let alpha = smooth(t, 0.03, 0.3) * 0.85;
                    blend(&mut out, x, y, ramp(t), alpha);
                }
            }
        }
    }

    // RenderImage wants BGRA.
    for p in out.pixels_mut() {
        p.0.swap(0, 2);
    }
    Ok(HeatState::Ready {
        img: Arc::new(RenderImage::new(vec![image::Frame::new(out)])),
        levels: labels,
        count,
        radar_error,
    })
}

/// Box blur applied `passes` times (close to a Gaussian).
fn blur(grid: &[f32], g: usize, passes: usize) -> Vec<f32> {
    let mut cur = grid.to_vec();
    for _ in 0..passes {
        let mut next = vec![0f32; g * g];
        for y in 0..g {
            for x in 0..g {
                let mut sum = 0.0;
                let mut n = 0.0;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx >= 0 && ny >= 0 && (nx as usize) < g && (ny as usize) < g {
                            sum += cur[ny as usize * g + nx as usize];
                            n += 1.0;
                        }
                    }
                }
                next[y * g + x] = sum / n;
            }
        }
        cur = next;
    }
    cur
}

/// A high percentile of the non-zero cells, so one hot spot doesn't wash out the rest.
fn percentile_max(grid: &[f32]) -> f32 {
    let mut v: Vec<f32> = grid.iter().copied().filter(|x| *x > 0.0).collect();
    if v.is_empty() {
        return 1.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f32 * 0.98) as usize].max(1e-6)
}

fn smooth(t: f32, a: f32, b: f32) -> f32 {
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn lerp3(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t) as u8)
}

/// Blue → cyan → yellow → red.
fn ramp(t: f32) -> [u8; 3] {
    let stops = [
        [0x30, 0x60, 0xff],
        [0x30, 0xd0, 0xe0],
        [0xf0, 0xe0, 0x40],
        [0xff, 0x40, 0x30],
    ];
    let x = t.clamp(0.0, 1.0) * 3.0;
    let i = (x as usize).min(2);
    lerp3(stops[i], stops[i + 1], x - i as f32)
}

fn blend(img: &mut image::RgbaImage, x: usize, y: usize, col: [u8; 3], a: f32) {
    let p = img.get_pixel_mut(x as u32, y as u32);
    for (ch, c) in p.0.iter_mut().zip(col) {
        *ch = (*ch as f32 * (1.0 - a) + c as f32 * a) as u8;
    }
}

fn disc(img: &mut image::RgbaImage, cx: f32, cy: f32, r: f32, col: [u8; 3], a: f32) {
    let (w, h) = img.dimensions();
    let (x0, x1) = ((cx - r).floor().max(0.0) as u32, (cx + r).ceil().min(w as f32 - 1.0) as u32);
    let (y0, y1) = ((cy - r).floor().max(0.0) as u32, (cy + r).ceil().min(h as f32 - 1.0) as u32);
    if cx + r < 0.0 || cy + r < 0.0 {
        return;
    }
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            if d <= r {
                // Dark outline so white flashes show on light floors.
                let (c2, a2) = if d > r - 1.2 { ([0x10, 0x10, 0x14], 0.9) } else { (col, a) };
                blend(img, x as usize, y as usize, c2, a2);
            }
        }
    }
}
