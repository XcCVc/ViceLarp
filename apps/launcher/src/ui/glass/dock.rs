//! Glass's dock: the sidebar as a slab of tinted glass floating a few
//! points in from the window's edges, lit from the top, with a thick rim
//! catching the light along its inner edge and a long soft shadow onto the
//! page. It holds still.
//!
//! What is on it: the mark and the name, the pages with their group
//! captions, and a glass pill on the page on show that slides there once
//! when the page changes. The rows take Glass's light (`fx`) under the
//! pointer: a soft plate, a spotlight following the pointer and a ripple
//! from the point pressed. At rest the dock asks for no frame. With Reduce
//! motion the pill is on its page at once.
//!
//! The pure parts (the pill's slide, the slab's glass, contrast) are plain
//! functions, tested below; `App::dock` draws with them.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, Id, Key, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui,
    Vec2, epaint::RectShape, pos2, vec2,
};

use super::super::{App, PAGES, Page, anim, markpaint, page_keys, tabdots, widgets as classic};
use super::depth;
use super::fx;
use super::shell;
use super::tokens::*;
use super::touch;
use super::widgets as glass;
use crate::icon_art as art;
use crate::motion;

// ------------------------------------------------------------- the slab ---

/// How far the slab floats in from the sidebar's edges.
pub const INSET: f32 = 8.0;
/// The slab's corners.
pub const SLAB_R: f32 = 20.0;
/// The glass's tint (a step up from the night), cooler at the top where the
/// light falls on it, and how much of it there is: a tenth of what is
/// behind shows through.
pub const SLAB_TINT: Color32 = Color32::from_rgb(0x15, 0x11, 0x2C);
pub const SLAB_TINT_TOP: Color32 = Color32::from_rgb(0x19, 0x14, 0x38);
pub const SLAB_ALPHA: f32 = 0.90;
/// White along the top of the glass, gone this far down (points).
pub const TOP_LIGHT: f32 = 0.03;
pub const LIGHT_FALL: f32 = 260.0;
/// The captions over the groups: secondary text, which keeps 4.5:1 on the
/// glass whatever is behind it.
pub const CAPTION_INK: Color32 = TEXT_2;
/// The rows start this far below the slab's top.
const NAV_TOP: f32 = 66.0;

/// How far down the light from the top has fallen `dy` points below the
/// slab's top: 1 at the top, 0 from [`LIGHT_FALL`] on.
fn fall(dy: f32) -> f32 {
    let lit = (1.0 - dy / LIGHT_FALL).clamp(0.0, 1.0);
    lit * lit
}

/// The white the top's light adds `dy` points below the slab's top.
pub fn top_light_at(dy: f32) -> f32 {
    TOP_LIGHT * fall(dy)
}

/// The slab's tint `dy` points below its top.
fn tint_at(dy: f32) -> Color32 {
    mix(SLAB_TINT, SLAB_TINT_TOP, fall(dy))
}

/// The slab's colour (opaque) `dy` points below its top, its light
/// included, over `behind`.
#[cfg(test)]
pub fn glass_at(behind: Color32, dy: f32) -> Color32 {
    let a = SLAB_ALPHA;
    let t = tint_at(dy);
    let ch = |t: u8, b: u8| (f32::from(t) * a + f32::from(b) * (1.0 - a)).round() as u8;
    let c = Color32::from_rgb(ch(t.r(), behind.r()), ch(t.g(), behind.g()), ch(t.b(), behind.b()));
    lit(c, top_light_at(dy))
}

/// `c` (opaque) with white at `share` over it.
#[cfg(test)]
pub fn lit(c: Color32, share: f32) -> Color32 {
    let s = share.clamp(0.0, 1.0);
    let ch = |v: u8| (f32::from(v) * (1.0 - s) + 255.0 * s).round() as u8;
    Color32::from_rgb(ch(c.r()), ch(c.g()), ch(c.b()))
}

/// WCAG contrast between two opaque colours, 1 to 21.
#[cfg(test)]
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn lum(c: Color32) -> f32 {
        let ch = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// White at `share` (premultiplied).
fn light(share: f32) -> Color32 {
    let a = (share.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_premultiplied(a, a, a, a)
}

/// `src` over `dst`, both premultiplied.
fn over(src: Color32, dst: Color32) -> Color32 {
    let k = 1.0 - f32::from(src.a()) / 255.0;
    let ch = |s: u8, d: u8| (f32::from(s) + f32::from(d) * k).round().min(255.0) as u8;
    Color32::from_rgba_premultiplied(ch(src.r(), dst.r()), ch(src.g(), dst.g()), ch(src.b(), dst.b()), ch(src.a(), dst.a()))
}

/// The points round a rounded rect, clockwise from the top-left corner's
/// start, `steps` on each corner's arc.
fn outline(rect: Rect, radius: f32, steps: usize, out: &mut Vec<Pos2>) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let corners = [
        (pos2(rect.left() + r, rect.top() + r), PI),
        (pos2(rect.right() - r, rect.top() + r), 1.5 * PI),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 0.5 * PI),
    ];
    let n = steps.max(1);
    for (c, start) in corners {
        for i in 0..=n {
            let a = start + FRAC_PI_2 * i as f32 / n as f32;
            out.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
}

/// A band `width` wide inside the edge of a rounded rect, each point's
/// colour at the edge from `edge`, fading to nothing inward.
fn edge_band(rect: Rect, radius: f32, width: f32, edge: impl Fn(Pos2) -> Color32) -> Mesh {
    let mut outer = Vec::with_capacity(44);
    outline(rect, radius, 10, &mut outer);
    let mut inner = Vec::with_capacity(44);
    outline(rect.shrink(width), (radius - width).max(0.0), 10, &mut inner);
    let mut m = Mesh::default();
    m.reserve_vertices(outer.len() * 2);
    m.reserve_triangles(outer.len() * 2);
    for (o, i) in outer.iter().zip(&inner) {
        m.colored_vertex(*o, edge(*o));
        m.colored_vertex(*i, Color32::TRANSPARENT);
    }
    let n = outer.len() as u32;
    for k in 0..n {
        let (a, b) = (2 * k, 2 * ((k + 1) % n));
        m.add_triangle(a, a + 1, b);
        m.add_triangle(a + 1, b + 1, b);
    }
    m
}

/// A rounded rect filled top to bottom by `colour` (by y), as a mesh of
/// bands: its top corners' arc, `stops` (points, any order) and its bottom
/// corners' arc.
fn rounded_fill(rect: Rect, radius: f32, stops: &[f32], colour: impl Fn(f32) -> Color32) -> Mesh {
    use std::f32::consts::FRAC_PI_2;
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let (top, bottom) = (rect.top(), rect.bottom());
    let mut levels: Vec<(f32, f32)> = Vec::with_capacity(24 + stops.len());
    for k in 0..=9 {
        let a = FRAC_PI_2 * k as f32 / 9.0;
        levels.push((top + r - r * a.cos(), r - r * a.sin()));
    }
    let mut inner: Vec<f32> = stops.iter().copied().filter(|y| *y > top + r + 1.0 && *y < bottom - r - 1.0).collect();
    inner.sort_by(f32::total_cmp);
    for y in inner {
        if levels.last().is_none_or(|l| y > l.0 + 1.0) {
            levels.push((y, 0.0));
        }
    }
    for k in 0..=9 {
        let a = FRAC_PI_2 * k as f32 / 9.0;
        levels.push((bottom - r + r * a.sin(), r - r * a.cos()));
    }
    let mut m = Mesh::default();
    m.reserve_vertices(levels.len() * 2);
    m.reserve_triangles(levels.len() * 2);
    for (y, inset) in &levels {
        let c = colour(*y);
        m.colored_vertex(pos2(rect.left() + inset, *y), c);
        m.colored_vertex(pos2(rect.right() - inset, *y), c);
    }
    for k in 0..levels.len().saturating_sub(1) as u32 {
        let (a, b) = (2 * k, 2 * k + 2);
        m.add_triangle(a, a + 1, b);
        m.add_triangle(a + 1, b + 1, b);
    }
    m
}

/// How thick the slab shows: its side, below and to the right of its face.
pub const THICK: Vec2 = vec2(4.0, 6.0);

/// The slab's glass at rest, as one mesh: its side (the thickness showing
/// below and to the right, dark, a line of light along its lower edge), the
/// tinted face lit from the top and shaded at the foot, a bevel lit along
/// the top and left and shaded along the bottom and right, the 1 pt rim,
/// and a line of light caught inside the inner (right) edge. Built once for
/// a slab and kept.
pub fn slab_mesh(slab: Rect) -> Mesh {
    let r = SLAB_R.min(slab.width() / 2.0).min(slab.height() / 2.0);
    let (top, h) = (slab.top(), slab.height().max(1.0));
    // The side: the face's shape pushed down and right, darker the lower.
    let side = slab.translate(THICK);
    let mut m = rounded_fill(side, r, &[side.top() + h * 0.5], |y| {
        let u = ((y - side.top()) / h).clamp(0.0, 1.0);
        mix(Color32::from_rgb(0x2C, 0x24, 0x56), Color32::from_rgb(0x0C, 0x09, 0x1C), u)
    });
    m.append(edge_band(side, r, 1.5, |q| {
        let low = ((q.y - (side.bottom() - r - 6.0)) / (r + 6.0)).clamp(0.0, 1.0);
        let right = ((q.x - (side.right() - r)) / r).clamp(0.0, 1.0);
        light(0.20 * low.max(right * 0.7))
    }));
    // The face.
    let stops = [top + 40.0, top + 80.0, top + 130.0, top + 190.0, top + LIGHT_FALL, top + h * 0.5, top + h * 0.78, top + h * 0.9, top + h * 0.97];
    m.append(rounded_fill(slab, r, &stops, |y| {
        let u = ((y - top) / h).clamp(0.0, 1.0);
        let foot = ((u - 0.78) / 0.22).clamp(0.0, 1.0);
        let tint = tint_at(y - top).gamma_multiply(SLAB_ALPHA);
        over(light(top_light_at(y - top)), over(shadow(0.16 * foot), tint))
    }));
    // The bevel: lit along the top and the left, shaded along the bottom
    // and the right, 4 pt in.
    let reach = r + 4.0;
    m.append(edge_band(slab, r, 4.0, |q| {
        let up = ((slab.top() + reach - q.y) / reach).clamp(0.0, 1.0);
        let left = ((slab.left() + reach - q.x) / reach).clamp(0.0, 1.0);
        let down = ((q.y - (slab.bottom() - reach)) / reach).clamp(0.0, 1.0);
        let right = ((q.x - (slab.right() - reach)) / reach).clamp(0.0, 1.0);
        let along = ((q.y - top) / h).clamp(0.0, 1.0);
        let lit = (0.36 * up * (1.0 - 0.55 * ((q.x - slab.left()) / slab.width()).clamp(0.0, 1.0))).max(0.27 * left * (1.0 - 0.7 * along));
        let dark = 0.6 * down.max(right * 0.8);
        if lit >= dark * 0.6 { light(lit) } else { shadow(dark) }
    }));
    let mut out = Vec::with_capacity(2);
    depth::rim(&mut out, slab, r, 0.32, 0.10, 0.36);
    for s in out {
        if let Shape::Mesh(more) = s {
            m.append_ref(&more);
        }
    }
    // Light caught inside the inner edge: a thin white line a few points
    // in, brightest at the top.
    let x = slab.right() - 5.0;
    let (y0, y1) = (top + r + 2.0, slab.bottom() - r - 2.0);
    if y1 > y0 {
        let ink = |share: f32| fade(Color32::WHITE, 0.7 * share);
        let base = m.vertices.len() as u32;
        for (y, a) in [(y0, 0.0), (y0 + 30.0, 0.45), (top + h * 0.45, 0.18), (y1, 0.0)] {
            m.colored_vertex(pos2(x - 1.0, y), ink(a));
            m.colored_vertex(pos2(x + 1.0, y), ink(a));
        }
        for k in 0..3u32 {
            let o = base + 2 * k;
            m.add_triangle(o, o + 1, o + 2);
            m.add_triangle(o + 1, o + 3, o + 2);
        }
    }
    m
}

// -------------------------------------------------------------- the pill ---

/// The pill's slide to a page picked.
pub const SLIDE_SECS: f32 = 0.22;

/// The pill's top: one short eased slide to the row picked, never past it,
/// and still once there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    from: f32,
    to: f32,
    since: f64,
}

impl Slide {
    pub fn at(top: f32) -> Self {
        Self { from: top, to: top, since: f64::NEG_INFINITY }
    }

    fn share(&self, now: f64) -> f32 {
        let t = ((now - self.since) as f32 / SLIDE_SECS).clamp(0.0, 1.0);
        if t.is_finite() { motion::ease_out(t) } else { 1.0 }
    }

    /// Where its top is at `now`.
    pub fn value(&self, now: f64) -> f32 {
        let k = self.share(now);
        if k >= 1.0 { self.to } else { self.from + (self.to - self.from) * k }
    }

    /// Sends it to `top` from where it is; with Reduce motion it is there
    /// at once.
    pub fn go(&mut self, top: f32, now: f64, reduced: bool) {
        if reduced {
            *self = Self::at(top);
            return;
        }
        if (top - self.to).abs() <= f32::EPSILON {
            return;
        }
        self.from = self.value(now);
        self.to = top;
        self.since = now;
    }

    pub fn moving(&self, now: f64) -> bool {
        self.share(now) < 1.0
    }
}

// ----------------------------------------------------------------- icons ---

/// The pages' icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Play,
    Mods,
    Runs,
    Graphics,
    Controls,
    Language,
    Tools,
    About,
}

impl Glyph {
    fn of(page: Page) -> Self {
        match page {
            Page::Play => Glyph::Play,
            Page::Mods => Glyph::Mods,
            Page::Runs => Glyph::Runs,
            Page::Graphics => Glyph::Graphics,
            Page::Controls => Glyph::Controls,
            Page::Language => Glyph::Language,
            Page::Tools => Glyph::Tools,
            Page::About => Glyph::About,
        }
    }
}

/// An icon in relief: a dark copy below and right, a light one above and
/// left, then the icon.
fn embossed(out: &mut Vec<Shape>, g: Glyph, c: Pos2, size: f32, ink: Color32) {
    paint_glyph(out, g, c + vec2(0.6, 1.1), size, shadow(0.85));
    paint_glyph(out, g, c - vec2(0.5, 0.6), size, light(0.14));
    paint_glyph(out, g, c, size, ink);
}

/// Paints `g` centred on `c`, about `size` across, in thin strokes of
/// `ink`. Still: the icons do not move.
fn paint_glyph(out: &mut Vec<Shape>, g: Glyph, c: Pos2, size: f32, ink: Color32) {
    use std::f32::consts::{PI, TAU};
    let h = size / 2.0;
    let s = Stroke::new((size / 11.0).max(1.2), ink);
    match g {
        Glyph::Play => {
            let (a, b, d) = (pos2(c.x - h * 0.6, c.y - h * 0.85), pos2(c.x + h * 0.85, c.y), pos2(c.x - h * 0.6, c.y + h * 0.85));
            out.push(Shape::closed_line(vec![a, b, d], s));
        }
        Glyph::Mods => out.extend(classic::sparkles(c, h, 0.0, s)),
        Glyph::Runs => {
            let hub = c + vec2(0.0, h * 0.3);
            let arc: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = PI * (1.0 + i as f32 / 16.0);
                    hub + vec2(a.cos(), a.sin()) * h
                })
                .collect();
            out.push(Shape::line(arc, s));
            let a = (-0.55f32).atan2(0.5);
            let tip = hub + vec2(a.cos(), a.sin()) * h * 0.743;
            out.push(Shape::line_segment([hub, tip], s));
        }
        Glyph::Graphics => {
            let screen = Rect::from_center_size(c - vec2(0.0, h * 0.2), vec2(size, size * 0.64));
            out.push(Shape::rect_stroke(screen, 1.5, s, egui::StrokeKind::Middle));
            out.push(Shape::line_segment([pos2(c.x, screen.max.y), pos2(c.x, c.y + h)], s));
            out.push(Shape::line_segment([pos2(c.x - h * 0.45, c.y + h), pos2(c.x + h * 0.45, c.y + h)], s));
        }
        Glyph::Controls => {
            let body = Rect::from_center_size(c, vec2(size * 1.1, size * 0.66));
            let mut pts = Vec::with_capacity(20);
            outline(body, size * 0.3, 4, &mut pts);
            out.push(Shape::closed_line(pts, s));
            let l = c - vec2(h * 0.5, 0.0);
            let (dx, dy) = (vec2(h * 0.22, 0.0), vec2(0.0, h * 0.22));
            out.push(Shape::line_segment([l - dx, l + dx], s));
            out.push(Shape::line_segment([l - dy, l + dy], s));
            out.push(Shape::circle_stroke(c + vec2(h * 0.5, 0.0), size * 0.07, s));
        }
        Glyph::Language => {
            out.push(Shape::circle_stroke(c, h, s));
            out.push(Shape::line_segment([c - vec2(h, 0.0), c + vec2(h, 0.0)], s));
            // The meridian: an upright ellipse.
            let rx = h * 0.45;
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = TAU * i as f32 / 24.0;
                    c + vec2(a.cos() * rx, a.sin() * h)
                })
                .collect();
            out.push(Shape::line(pts, s));
        }
        Glyph::Tools => {
            for (i, knob) in [0.3f32, -0.25, 0.1].iter().enumerate() {
                let y = c.y - h * 0.7 + i as f32 * h * 0.7;
                let x = (c.x + knob * size).clamp(c.x - h, c.x + h);
                out.push(Shape::line_segment([pos2(c.x - h, y), pos2(c.x + h, y)], s));
                out.push(Shape::line_segment([pos2(x, y - h * 0.22), pos2(x, y + h * 0.22)], s));
            }
        }
        Glyph::About => {
            out.push(Shape::circle_stroke(c, h, s));
            out.push(Shape::line_segment([c - vec2(0.0, h * 0.1), c + vec2(0.0, h * 0.5)], s));
            out.push(Shape::line_segment([c - vec2(0.0, h * 0.5), c - vec2(0.0, h * 0.38)], s));
        }
    }
}

/// A tip for something in the dock, out to the right of the dock (level
/// with it), so that it never covers another of the dock's items.
fn side_tip(response: &Response, right: f32, text: String) {
    let r = response.rect;
    let anchor = Rect::from_min_max(r.min, pos2(right.max(r.right()), r.bottom()));
    let mut tip = egui::containers::Tooltip::for_enabled(response);
    tip.popup = tip
        .popup
        .anchor(egui::PopupAnchor::ParentRect(anchor))
        .align(egui::RectAlign::RIGHT_START)
        .align_alternatives(&[])
        .gap(10.0);
    let words = text.clone();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
    tip.show(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.label(text);
    });
}

// ------------------------------------------------------------ the state ---

/// What the dock keeps between frames (in egui's memory).
#[derive(Clone)]
struct Dock {
    /// The pill's top, sliding to the row picked.
    slide: Option<Slide>,
    /// The row picked last frame.
    picked: Option<usize>,
    /// The ripple from a row's icon when a key picked its page: the row,
    /// when (a click's ripple is its own, from where it was pressed).
    ripple: Option<(usize, f64)>,
    /// The row clicked last, and when.
    clicked: Option<(usize, f64)>,
    /// The newest run seen (ended, number): a newer one has a dot on Runs.
    runs_seen: Option<(u64, u32)>,
    /// The slab's glass, kept for the slab it was built for.
    slab: Option<(Rect, Arc<Mesh>)>,
    /// The mark, without its V and the V alone, for the rect and scale.
    mark: Option<(Rect, f32, Arc<Mesh>, Arc<Mesh>)>,
    /// The slab's right edge, for the shade on the page.
    edge: f32,
    /// The row with the focus last frame, and when Up or Down was last
    /// pressed (the window's passes).
    focus: Option<usize>,
    walked: u64,
}

impl Default for Dock {
    fn default() -> Self {
        Self { slide: None, picked: None, ripple: None, clicked: None, runs_seen: None, slab: None, mark: None, edge: 0.0, focus: None, walked: 0 }
    }
}

fn key() -> Id {
    Id::unique("g-dock")
}

/// What the focus on the rows asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Walk {
    Stay,
    /// The page of this row.
    Go(usize),
    /// The focus belongs on the row of the page on show.
    Home,
}

/// The focus went from the row `was` to the row `now` (none: elsewhere),
/// with the row `picked` of the page on show; `walked`: by Up or Down.
fn walk(was: Option<usize>, now: Option<usize>, picked: usize, walked: bool) -> Walk {
    match (was, now) {
        (Some(a), Some(b)) if a != b && b != picked && walked => Walk::Go(b),
        (None, Some(b)) if b != picked => Walk::Home,
        _ => Walk::Stay,
    }
}

/// The row of `page`, to give it the focus.
pub fn row_id(page: Page) -> Id {
    let i = shell::nav_layout().0.iter().position(|r| r.0 == page).unwrap_or(0);
    Id::unique(("g-nav", i))
}

fn glide(ctx: &egui::Context, id: Id, target: f32, secs: f32) -> f32 {
    classic::glide_with(ctx, id, target, secs, motion::spring)
}

impl App {
    /// The dock, once a frame (the sidebar's panel is `ui`).
    pub(in crate::ui) fn dock(&mut self, ui: &mut Ui) {
        #[cfg(feature = "preview")]
        let started = std::time::Instant::now();
        let ctx = ui.ctx().clone();
        let now = anim::now(&ctx);
        let reduced = anim::reduced(&ctx);
        let mut d: Dock = ctx.data(|m| m.get_temp(key())).unwrap_or_default();
        let side = ui.max_rect();
        let slab = side.shrink(INSET);
        let p = ui.painter().clone();
        let mut busy = false;
        let id = key();
        d.edge = slab.right() - 2.0;

        // The slab: its shadows, then its glass (kept).
        let mut shapes: Vec<Shape> = Vec::with_capacity(64);
        shapes.push(Shape::Rect(
            RectShape::filled(slab.translate(vec2(6.0, 12.0)), corner(SLAB_R), shadow(0.5)).with_blur_width(36.0),
        ));
        shapes.push(Shape::Rect(
            RectShape::filled(slab.translate(vec2(1.0, 3.0)), corner(SLAB_R), shadow(0.42)).with_blur_width(10.0),
        ));
        let glass_mesh = match &d.slab {
            Some((r, m)) if *r == slab => m.clone(),
            _ => {
                let m = Arc::new(slab_mesh(slab));
                d.slab = Some((slab, m.clone()));
                m
            }
        };
        shapes.push(Shape::Mesh(glass_mesh));
        p.extend(std::mem::take(&mut shapes));

        // The mark and the name: where the welcome would land.
        let owned = self.welcome.owns_brand(reduced);
        let mark = Rect::from_center_size(pos2(slab.left() + 28.0, slab.top() + 30.0), vec2(32.0, 32.0));
        self.welcome.slot = Some(mark);
        let word_font = strong(HEADLINE);
        let vice_w = p.layout_no_wrap("Vice".into(), word_font.clone(), TEXT).size().x;
        let larp_w = p.layout_no_wrap("Larp".into(), word_font.clone(), NEON).size().x;
        let brand = Rect::from_min_max(mark.min - vec2(4.0, 4.0), pos2(mark.right() + 14.0 + vice_w + larp_w, mark.bottom() + 4.0));
        let brand_hover = ui.interact(brand, Id::unique("g-wordmark"), Sense::hover());
        if !owned {
            self.paint_mark(&p, &mut d, mark);
        }
        let shown = if owned { 0.0 } else { 1.0 };
        let name_at = pos2(mark.right() + 11.0, mark.center().y);
        let vice = p.text(name_at, Align2::LEFT_CENTER, "Vice", word_font.clone(), fade(TEXT, shown));
        p.text(pos2(vice.right(), name_at.y), Align2::LEFT_CENTER, "Larp", word_font, fade(NEON, shown));
        side_tip(&brand_hover, slab.right(), match self.welcome.summary() {
            Some(lines) => format!("ViceLarp, launcher {}\n\n{lines}", crate::VERSION),
            None => format!("ViceLarp, launcher {}", crate::VERSION),
        });

        // The pages, in their groups.
        let top = slab.top() + NAV_TOP;
        let (rows, captions) = shell::nav_layout();
        let row_left = slab.left() + 8.0;
        let row_w = slab.width() - 16.0;
        let base = |i: usize| Rect::from_min_size(pos2(row_left, top + rows[i].1), vec2(row_w, SIDEBAR_ROW_H));
        for (caption, y) in captions.iter() {
            let next = rows.iter().map(|r| r.1).find(|r| r > y).unwrap_or(y + 24.0);
            let foot = top + next - 5.0;
            let g = p.layout_no_wrap((*caption).to_owned(), strong(CAPTION), CAPTION_INK);
            let w = g.size().x;
            p.galley(pos2(row_left + 12.0, foot - g.size().y), g, CAPTION_INK);
            let (x0, x1) = (row_left + 12.0 + w + 8.0, row_left + row_w - 6.0);
            if x1 > x0 {
                let ly = foot - 6.5;
                let mut m = Mesh::default();
                m.colored_vertex(pos2(x0, ly), white(10));
                m.colored_vertex(pos2(x1, ly), Color32::TRANSPARENT);
                m.colored_vertex(pos2(x1, ly + 1.0), Color32::TRANSPARENT);
                m.colored_vertex(pos2(x0, ly + 1.0), white(10));
                m.add_triangle(0, 1, 2);
                m.add_triangle(0, 2, 3);
                p.add(Shape::mesh(m));
            }
        }

        let picked = rows.iter().position(|r| r.0 == self.page).unwrap_or(0);
        let responses: [Response; 8] = std::array::from_fn(|i| {
            ui.interact(base(i), Id::unique(("g-nav", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
        });

        // A page picked (a click, a key, Ctrl and its number): the pill
        // slides there once.
        let slide = d.slide.get_or_insert_with(|| Slide::at(base(picked).top()));
        if d.picked != Some(picked) {
            slide.go(base(picked).top(), now, reduced || d.picked.is_none());
            // A key picked it: a ripple from its icon (a click's comes from
            // where it was pressed).
            if d.picked.is_some() && !reduced && !d.clicked.is_some_and(|(r, at)| r == picked && now - at < 0.5) {
                d.ripple = Some((picked, now));
            }
            d.picked = Some(picked);
        }
        let slide = *slide;
        busy |= slide.moving(now);
        let pt = slide.value(now);
        pill_shapes(&mut shapes, Rect::from_min_size(pos2(row_left, pt), vec2(row_w, SIDEBAR_ROW_H)));
        p.extend(std::mem::take(&mut shapes));

        let dots = self.tab_dots();
        let wanting = self.trial.wanting();
        let suspects = self.modwatch_finding().map_or(0, |f| f.suspects.len());
        let newest_run = self.settings.runs.iter().map(|r| (r.ended, r.number)).max();
        if d.runs_seen.is_none() || self.page == Page::Runs {
            d.runs_seen = Some(newest_run.unwrap_or((0, 0)));
        }
        let run_unread = newest_run.is_some_and(|n| Some(n) > d.runs_seen);
        let mut go = None;
        for (i, (page, _)) in rows.iter().enumerate() {
            let Some((_, _, name, _)) = PAGES.iter().find(|q| q.0 == *page) else { continue };
            let keys = page_keys(*page);
            let response = &responses[i];
            let selected = i == picked;
            let glyph = Glyph::of(*page);
            let t = touch::touch(ui, response, true, 0.0);
            let plate = base(i);
            if !selected && t.hover > 0.01 {
                depth::surface_shapes(&mut shapes, plate, R_CONTROL, 0.8 * t.hover, fade(white(7), t.hover), depth::Tilt::NONE);
            }
            p.extend(std::mem::take(&mut shapes));
            // Glass's light on it (`fx`): a spotlight following the pointer
            // and a ripple from the point pressed (from its icon when a key
            // picked its page).
            let mut live = t.fx;
            if let Some((row, since)) = d.ripple
                && row == i
                && live.ripple.is_none()
            {
                let age = (now - since) as f32;
                if fx::ripple_at(age).is_some() {
                    busy = true;
                    live.ripple = Some((vec2(20.0 / plate.width().max(1.0), 0.5), age));
                } else {
                    d.ripple = None;
                }
            }
            fx::spot(&p, plate, R_CONTROL, &live, Color32::WHITE);

            // The icon, in the accent on the page on show.
            let ink = if selected { TEXT } else { mix(TEXT_2, TEXT, t.hover) };
            let icon_ink = if selected { accent() } else { ink };
            let icon_at = pos2(plate.left() + 20.0, plate.center().y);
            embossed(&mut shapes, glyph, icon_at, 17.0, icon_ink);
            p.extend(std::mem::take(&mut shapes));
            let font = if selected { strong(BODY) } else { body(BODY) };
            let at = pos2(plate.left() + 40.0, plate.center().y);
            p.text(at + vec2(0.0, 1.0), Align2::LEFT_CENTER, *name, font.clone(), shadow(0.75));
            p.text(at, Align2::LEFT_CENTER, *name, font, ink);

            // Its key, in the row at its right while the pointer (or the
            // keyboard's focus) is on it; what wants a look there to its
            // left: the Mods count, a dot on Runs for a run not seen yet,
            // the page's dot.
            let mut right = plate.right() - 8.0;
            let key_t = glide(&ctx, id.with(("key", i)), if response.hovered() || response.has_focus() { 1.0 } else { 0.0 }, HOVER);
            if key_t > 0.01 {
                let chip = key_chip(&p, pos2(right, plate.center().y), keys, key_t);
                right = chip.left() - 4.0;
            }
            let mut dot_x = right - 6.0;
            let count = if *page == Page::Mods { wanting.total() + suspects } else { 0 };
            if count > 0 {
                let badge = badge(&p, pos2(right - 2.0, plate.center().y), count);
                let mut words = wanting.words();
                if suspects > 0 {
                    if !words.is_empty() {
                        words.push_str(" · ");
                    }
                    words.push_str(&match suspects {
                        1 => "1 mod named by Autopilot for mods".to_owned(),
                        n => format!("{n} mods named by Autopilot for mods"),
                    });
                }
                side_tip(&ui.interact(badge, Id::unique("g-mods-badge"), Sense::hover()), slab.right(), words);
                dot_x = badge.left() - 8.0;
            }
            if *page == Page::Runs && run_unread {
                let c = pos2(right - 6.0, plate.center().y);
                p.circle_filled(c, 3.5, accent());
                let dot = ui.interact(Rect::from_center_size(c, vec2(16.0, 16.0)), Id::unique("g-runs-dot"), Sense::hover());
                side_tip(&dot, slab.right(), "A new run: its report is on the Runs page".to_owned());
                dot_x = c.x - 14.0;
            }
            tabdots::paint(&p, &ctx, response.id, pos2(dot_x, plate.center().y), dots.of(*page));
            glass::focus_ring(ui, response, plate, R_CONTROL);
            if response.clicked() {
                go = Some(*page);
                d.clicked = Some((i, now));
            }
        }

        // The arrows (and a pad's) walk the rows by the window's own focus,
        // and the page goes with it; sideways goes on into the page. Coming
        // back from the page lands on its own row, and changes nothing.
        let pass = ctx.cumulative_pass_nr();
        if self.padnav.moves(pass) || ctx.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)) {
            d.walked = pass;
        }
        let focus = responses.iter().position(Response::has_focus);
        match walk(d.focus, focus, picked, pass.saturating_sub(d.walked) <= 2) {
            Walk::Stay => {}
            Walk::Go(row) => go = go.or(Some(rows[row].0)),
            Walk::Home => ctx.memory_mut(|m| m.request_focus(responses[picked].id)),
        }
        d.focus = focus;

        if let Some(page) = go {
            self.go(page, &ctx);
        }
        let foot = base(rows.len() - 1).bottom() + 24.0;
        self.padnav.hints(&ctx, &p, slab, foot, self.pad_drawn());
        if busy {
            ctx.request_repaint();
        }
        ctx.data_mut(|m| m.insert_temp(key(), d));

        #[cfg(feature = "preview")]
        {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *ON.get_or_init(|| std::env::var_os("LARPCITY_PREVIEW_FRAMES").is_some()) {
                eprintln!("dock {:.1}", started.elapsed().as_secs_f64() * 1e6);
            }
        }
    }

    /// The mark with depth: its tile in layers behind it (the sides darker),
    /// the scene, and the V standing out of it on its own sides. Still.
    fn paint_mark(&self, p: &Painter, d: &mut Dock, mark: Rect) {
        let ppp = p.ctx().pixels_per_point();
        let (scene, v) = match &d.mark {
            Some((r, s, a, b)) if *r == mark && *s == ppp => (a.clone(), b.clone()),
            _ => {
                let without_v = markpaint::Parts { white: 0.0, neon: 0.0, ..markpaint::Parts::WHOLE };
                let only_v = markpaint::Parts { tile: 0.0, ring: 0.0, sun: 0.0, skyline: 0.0, grid: 0.0, palms: 0.0, white: 1.0, neon: 1.0 };
                let a = Arc::new(markpaint::mesh(mark, &without_v, 1.0, ppp));
                let b = Arc::new(markpaint::mesh(mark, &only_v, 1.0, ppp));
                d.mark = Some((mark, ppp, a.clone(), b.clone()));
                (a, b)
            }
        };
        let size = mark.width();
        // The sides go away from the light (top left).
        let side = vec2(0.55, 0.8);
        let tile = mark.shrink(art::INSET * size);
        let radius = art::RADIUS * size;
        let ink = Color32::from_rgb(art::INK[0], art::INK[1], art::INK[2]);
        let violet = Color32::from_rgb(art::VIOLET[0], art::VIOLET[1], art::VIOLET[2]);
        let mut out = Vec::with_capacity(12);
        out.push(Shape::Rect(RectShape::filled(tile.translate(side * 4.0), corner(radius), shadow(0.55)).with_blur_width(7.0)));
        for k in (1..=3).rev() {
            let shade = mix(ink, violet, 0.34 - 0.07 * k as f32);
            out.push(Shape::rect_filled(tile.translate(side * k as f32 * 0.85), corner(radius), shade));
        }
        out.push(Shape::Mesh(scene));
        // The V's own sides, under it.
        let white_side = mix(Color32::from_rgb(art::WHITE_FOOT[0], art::WHITE_FOOT[1], art::WHITE_FOOT[2]), ink, 0.62);
        let neon_side = mix(violet, ink, 0.5);
        for k in (1..=2).rev() {
            let off = side * 0.55 * k as f32;
            for (arm, colour) in [(art::NEON_ARM, neon_side), (art::WHITE_ARM, white_side)] {
                let pts: Vec<Pos2> = arm.iter().map(|&(x, y)| mark.min + vec2(x, y) * size + off).collect();
                out.push(Shape::convex_polygon(pts, colour, Stroke::NONE));
            }
        }
        out.push(Shape::Mesh(v));
        p.extend(out);
    }
}

/// The picked page's pill: a glass capsule with a thin lamp of the accent
/// at its left end; lighter at the top, a bright top edge and a darker
/// foot. No glow round it.
fn pill_shapes(out: &mut Vec<Shape>, pill: Rect) {
    depth::shadow(out, pill, R_CONTROL, &elevation(1.5), Vec2::ZERO);
    let (top, h) = (pill.top(), pill.height().max(1.0));
    let tint = accent();
    out.push(Shape::mesh(rounded_fill(pill, R_CONTROL, &[top + h * 0.45], |y| {
        let u = ((y - top) / h).clamp(0.0, 1.0);
        mix(fade(mix(tint, Color32::WHITE, 0.2), 0.22), fade(tint, 0.08), u)
    })));
    let lamp = Rect::from_center_size(pos2(pill.left() + 5.5, pill.center().y), vec2(3.0, (pill.height() * 0.46).max(6.0)));
    out.push(Shape::rect_filled(lamp, corner(1.5), tint));
    depth::rim(out, pill, R_CONTROL, 0.40, 0.08, 0.22);
}

/// A row's key ("Ctrl+4") in a small dark capsule, its right edge at
/// `right_center`, at `shown` (0 to 1) of its opacity. Gives its rect.
fn key_chip(p: &Painter, right_center: Pos2, keys: &str, shown: f32) -> Rect {
    let g = p.layout_no_wrap(keys.to_owned(), strong(CAPTION - 1.0), TEXT_2);
    let w = g.size().x + 12.0;
    let rect = Rect::from_min_size(pos2(right_center.x - w, right_center.y - 9.0), vec2(w, 18.0));
    p.rect_filled(rect, corner(6.0), fade(shadow(0.45), shown));
    p.rect_stroke(rect, corner(6.0), Stroke::new(1.0, fade(white(12), shown)), egui::StrokeKind::Inside);
    p.galley(rect.center() - g.size() / 2.0, g, fade(TEXT_2, shown));
    rect
}

/// A count in a pill of the accent, its right edge at `right_center`.
/// Gives its rect.
fn badge(p: &Painter, right_center: Pos2, count: usize) -> Rect {
    let words = if count > 99 { "99+".to_owned() } else { count.to_string() };
    let tint = accent();
    let g = p.layout_no_wrap(words, strong(CAPTION - 0.5), tint);
    let w = (g.size().x + 12.0).max(20.0);
    let rect = Rect::from_min_size(pos2(right_center.x - w, right_center.y - 9.0), vec2(w, 18.0));
    p.rect_filled(rect, pill(18.0), fade(tint, 0.16));
    p.rect_stroke(rect, pill(18.0), Stroke::new(1.0, fade(tint, 0.28)), egui::StrokeKind::Inside);
    p.galley(rect.center() - g.size() / 2.0, g, tint);
    rect
}

/// The dock's long shadow on the page beside it: painted over the page and
/// the bar at its foot, after them, strongest at the dock's edge. It comes
/// in down the window's first part, so it has no corner on a bright sky.
pub fn cast_shadow(ui: &Ui) {
    let ctx = ui.ctx();
    let Some(d) = ctx.data(|m| m.get_temp::<Dock>(key())) else { return };
    let edge = d.edge;
    let window = ctx.content_rect();
    let reach = 64.0;
    let mut m = Mesh::default();
    const STEPS: u32 = 6;
    let rows = SHADOW_ROWS.map(|(y, share)| (window.top() + y, share));
    let down = rows.into_iter().chain([(window.bottom().max(rows[rows.len() - 1].0), 1.0)]);
    let mut count = 0;
    for (y, share) in down {
        for k in 0..=STEPS {
            let u = k as f32 / STEPS as f32;
            m.colored_vertex(pos2(edge + reach * u, y), shadow(SHADOW_DARK * share * (1.0 - u) * (1.0 - u)));
        }
        count += 1;
    }
    let wide = STEPS + 1;
    for row in 0..count - 1 {
        for k in 0..STEPS {
            let o = row * wide + k;
            m.add_triangle(o, o + 1, o + wide);
            m.add_triangle(o + 1, o + wide + 1, o + wide);
        }
    }
    ui.painter().add(Shape::mesh(m));
}

/// The shadow at the dock's edge, and how much of it there is at each
/// height down the window (points, share): eased in, whole from the last on.
const SHADOW_DARK: f32 = 0.34;
const SHADOW_ROWS: [(f32, f32); 5] = [(0.0, 0.0), (70.0, 0.1), (150.0, 0.4), (240.0, 0.8), (320.0, 1.0)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pill_slides_once_to_the_pick_and_stays() {
        let mut s = Slide::at(0.0);
        s.go(200.0, 1.0, false);
        let mut last = 0.0f32;
        for k in 0..=40 {
            let y = s.value(1.0 + k as f64 * 0.01);
            // One short slide: on its way all along, never past the pick.
            assert!(y >= last - 1e-4 && (0.0..=200.0).contains(&y), "{k}: {y}");
            last = y;
        }
        let end = 1.0 + f64::from(SLIDE_SECS);
        assert_eq!(s.value(end), 200.0);
        assert!(s.moving(1.05) && !s.moving(end));
        assert!(SLIDE_SECS <= 0.25);
        // Sent on half way, it goes on from where it is: no jump.
        let mut s = Slide::at(0.0);
        s.go(200.0, 0.0, false);
        let x = s.value(0.1);
        s.go(-50.0, 0.1, false);
        assert!((s.value(0.1) - x).abs() < 1e-3);
        assert_eq!(s.value(5.0), -50.0);
        // With Reduce motion it is there at once.
        let mut s = Slide::at(0.0);
        s.go(300.0, 2.0, true);
        assert_eq!(s.value(2.0), 300.0);
        assert!(!s.moving(2.0));
    }

    #[test]
    fn ctrl_and_a_number_opens_the_nth_page_down_the_dock() {
        use super::super::super::{key_order, page_keys_in};
        // Glass: the sidebar's order, top to bottom, is the keys' order, and
        // each row's chip names the key that opens it.
        let (rows, _) = shell::nav_layout();
        assert_eq!(key_order(true), rows.map(|r| r.0));
        for (i, (page, _)) in rows.iter().enumerate() {
            assert_eq!(page_keys_in(*page, true), format!("Ctrl+{}", i + 1));
        }
        assert!(
            key_order(true)
                == [Page::Play, Page::Mods, Page::Runs, Page::Graphics, Page::Controls, Page::Language, Page::Tools, Page::About]
        );
        assert_eq!(page_keys_in(Page::Graphics, true), "Ctrl+4");
        assert_eq!(page_keys_in(Page::Language, true), "Ctrl+6");
        assert_eq!(page_keys_in(Page::Tools, true), "Ctrl+7");
        // Classic: its tabs' order, which its tooltips already name.
        for (i, (page, _, _, keys)) in PAGES.iter().enumerate() {
            assert_eq!(key_order(false)[i], *page);
            assert_eq!(page_keys_in(*page, false), *keys);
        }
    }

    #[test]
    fn both_looks_list_the_pages_in_the_sidebars_groups_order() {
        use super::super::super::{PAGES, key_order};
        // Play / Mods, Runs / Graphics, Controls, Language / Tools, About:
        // Classic's tabs as Glass's sidebar, so a key opens the same page.
        assert_eq!(key_order(false), key_order(true));
        // Each page's launcher.ini key stays with its page.
        for (page, ..) in PAGES {
            assert_eq!(crate::ui::qol::page_of_key(crate::ui::qol::page_key(page)), page);
        }
        assert_eq!(crate::ui::qol::page_key(Page::Language), "language");
        assert_eq!(crate::ui::qol::page_key(Page::Tools), "tools");
    }

    #[test]
    fn text_on_the_translucent_dock_keeps_its_contrast_whatever_shows_through() {
        // The rows and captions (the first caption is over 100 pt down):
        // through the glass the night, bright night scenes, or the worst,
        // white; lit by the top's light where they are.
        for behind in [BAY_NIGHT, SODIUM, TIDE, Color32::WHITE] {
            for dy in [100.0, 160.0, 300.0, 800.0] {
                let bg = glass_at(behind, dy);
                for (ink, name) in [(TEXT, "text"), (TEXT_2, "secondary"), (CAPTION_INK, "caption")] {
                    let c = contrast(ink, bg);
                    assert!(c >= 4.5, "{name} over {behind:?} {dy} pt down: {c:.2}");
                }
            }
        }
        // The name at the top: "Vice" over anything, "Larp" in Neon over the
        // night and a bright night sky.
        let violet = Color32::from_rgb(art::VIOLET[0], art::VIOLET[1], art::VIOLET[2]);
        for dy in [16.0, 30.0, 44.0] {
            for behind in [BAY_NIGHT, violet, Color32::WHITE] {
                let c = contrast(TEXT, glass_at(behind, dy));
                assert!(c >= 4.5, "Vice over {behind:?}: {c:.2}");
            }
            for behind in [BAY_NIGHT, violet] {
                let c = contrast(NEON, glass_at(behind, dy));
                assert!(c >= 4.5, "Larp over {behind:?}: {c:.2}");
            }
        }
        // The glass lets something through, but only a little.
        const { assert!(SLAB_ALPHA < 1.0 && SLAB_ALPHA >= 0.85) };
        assert_ne!(glass_at(Color32::WHITE, 400.0), glass_at(Color32::BLACK, 400.0));
        assert!((contrast(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 0.01);
        // Lit from the top: lighter there than lower down.
        assert!(glass_at(BAY_NIGHT, 0.0).g() > glass_at(BAY_NIGHT, 400.0).g());
    }

    #[test]
    fn the_slab_is_one_valid_mesh_inside_the_slab() {
        let slab = Rect::from_min_size(pos2(8.0, 8.0), vec2(216.0, 840.0));
        let m = slab_mesh(slab);
        assert!(m.is_valid() && !m.is_empty());
        let with_side = slab.union(slab.translate(THICK));
        assert!(with_side.expand(0.01).contains_rect(m.calc_bounds()), "{:?}", m.calc_bounds());
        // It fits the inset it floats in.
        const { assert!(THICK.x < INSET && THICK.y < INSET) };
        // Lit from the top: lighter near the top than in the middle.
        assert!(glass_at(BAY_NIGHT, 30.0).r() >= glass_at(BAY_NIGHT, slab.height() / 2.0).r());
        // Small and kept: a few hundred points.
        assert!(m.vertices.len() < 900, "{}", m.vertices.len());
    }

    #[test]
    fn up_and_down_turn_the_page_once_and_coming_back_from_it_turns_none() {
        // One row at a time, the page with it.
        assert_eq!(walk(Some(3), Some(4), 3, true), Walk::Go(4));
        assert_eq!(walk(Some(4), Some(4), 4, true), Walk::Stay);
        // Tab only walks; the page waits for Enter.
        assert_eq!(walk(Some(3), Some(4), 3, false), Walk::Stay);
        // Off the page to its left: its own row, whichever was nearest.
        assert_eq!(walk(None, Some(2), 3, false), Walk::Home);
        assert_eq!(walk(None, Some(2), 3, true), Walk::Home);
        assert_eq!(walk(None, Some(3), 3, true), Walk::Stay);
        assert_eq!(walk(Some(3), None, 3, true), Walk::Stay);
    }
}
