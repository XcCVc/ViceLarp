//! Glass's backdrop: the scene behind the whole window, under the sidebar,
//! the page and the bar at its foot, all of it meshes made in code (no
//! image, no shader). Back to front: a sky of five stops coloured by the
//! hour (the skyline's own sky, `ui::skyline::palette`, so the two agree),
//! deep at the top and hot at the horizon, with a vignette; stars; large
//! blooms of light that drift, swell and change shape; two aurora curtains
//! high up; rays from the horizon's glow that sweep and breathe; haze at
//! three depths, each drifting at its own speed; a far city, its lights
//! twinkling; a lit grid floor running toward the viewer, its horizon line
//! bright, the sky and sun shimmering in it; and, nearest, soft bokeh
//! discs rising and, on a rainy day, slanting streaks. Around the Play
//! page's hero the backdrop is shaded, so it never fights the skyline, and
//! under the page's text (and the cards and rows that hold it) a soft,
//! wide shade keeps every line readable.
//!
//! Each layer shifts up to 20 points against the pointer, the nearer ones
//! more, each on its own spring. A page picked moves the blooms a little
//! and turns their hue, settling in about 600 ms. Its lights take the
//! player's accent.
//!
//! What it costs ([`pace`]): it moves only while it is used (the pointer
//! moved, a key, a page picked or the window back in front, within the last
//! [`STILL_AFTER`] seconds), the window is in front and not minimized, the
//! game is not running, motion is not reduced and `moving_background` is
//! on: 30 frames a second. Otherwise it is one still picture and asks for
//! no frame at all. While the game runs, and under the Play page (its own
//! scene covers it), it sleeps: only the field, the hero's shade and the
//! shade under the text are drawn, its lights are neither built nor drawn,
//! and the shade is built again only when the page's text moves. The field is built once a size and sky; the moving
//! layers are rebuilt in place, their buffers kept, only on a frame where
//! something in them moved. Every point and particle sits in a fixed-size
//! array made from one seed.

use std::cell::RefCell;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2, layers::ShapeIdx, pos2, vec2};

use super::super::{qol, skyline};
use super::tokens;
use crate::motion;
use crate::skyline_scene::{self as scene, Phase, Rng, Sky};

/// The colour the backdrop's lights take from the player's accent (Glass's
/// accent setting).
fn accent() -> Color32 {
    tokens::accent()
}

// ------------------------------------------------------------------ pace ---

/// Frames a second while the backdrop moves.
pub const LIVE_FPS: f32 = 30.0;
/// Seconds with nothing touched (no move of the pointer, no key, no page
/// picked, the window not just back in front) before it stands still.
pub const STILL_AFTER: f32 = 6.0;

/// How the backdrop is drawn this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Moving, [`LIVE_FPS`] frames a second.
    Live,
    /// One still picture; no frame is asked for.
    Still,
}

impl Pace {
    /// When the next frame is wanted (none: when something else asks).
    pub fn next_frame(self) -> Option<Duration> {
        match self {
            Pace::Live => Some(Duration::from_secs_f32(1.0 / LIVE_FPS)),
            Pace::Still => None,
        }
    }
}

/// What the pace is decided by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Watch {
    pub focused: bool,
    pub minimized: bool,
    pub game_running: bool,
    pub reduce_motion: bool,
    /// `launcher.ini`'s `moving_background`.
    pub moving: bool,
    /// Seconds since the pointer last moved, a key was pressed, a page
    /// was picked or the window came back in front.
    pub idle: f32,
}

/// The backdrop moves only while it is used: in a window in front, not
/// minimized, with the game not running, motion not reduced and the setting
/// on, and until nothing has been touched for [`STILL_AFTER`] seconds.
pub fn pace(w: Watch) -> Pace {
    let may = qol::in_front(w.minimized, w.focused) && !w.game_running && !w.reduce_motion && w.moving;
    // An idle time that is not a number stands it still too.
    if may && w.idle < STILL_AFTER { Pace::Live } else { Pace::Still }
}

// --------------------------------------------------------------- palette ---

pub const BLOOMS: usize = 5;
/// The sky's colours from the window's top down to the horizon.
pub const SKY_STOPS: usize = 5;

/// The backdrop's colours for one sky. The sky and the ground are opaque;
/// light (the blooms, the aurora, the glow and its rays, the haze, the
/// horizon's line, the grid, the city's lights) is additive: premultiplied
/// with no alpha, so it adds to what is under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// The sky, the skyline's own stops: deep at the top, through violet
    /// and magenta, to the hot band over the horizon.
    pub sky: [Color32; SKY_STOPS],
    /// The ground under the horizon: at the horizon and at the window's foot.
    pub ground: [Color32; 2],
    /// Each bloom's light at its middle: the sky's upper colour, the
    /// accent, the sun's glow, the glow along the water line, the sky's
    /// deep colour.
    pub blooms: [Color32; BLOOMS],
    /// The aurora's curtain at its bright foot and toward its top.
    pub aurora: [Color32; 2],
    /// The hot glow where the city meets the horizon, the rays fanning up
    /// from it, and the haze drifting across.
    pub glow: Color32,
    pub rays: Color32,
    pub haze: Color32,
    /// The horizon's neon line, and the grid's lines at their brightest.
    pub horizon: Color32,
    pub grid: Color32,
    /// The far city's towers (a haze over the glow).
    pub towers: Color32,
    /// Its lights: warm rooms, cool ones, a few in the accent.
    pub lights: [Color32; 3],
    /// The share of its lights that are on (as the skyline's windows), and
    /// how bright the stars are.
    pub lit: f32,
    pub stars: f32,
    /// The rain's streaks, on a rainy day.
    pub rain: Option<Color32>,
}

/// How bright (luma, 0 to 255, added) each light is at its peak. The page's
/// text is kept readable by the cover under it ([`TEXT_COVER`]), not by
/// holding these down.
pub const BLOOM_LUMA: f32 = 50.0;
pub const AURORA_LUMA: f32 = 46.0;
pub const GLOW_LUMA: f32 = 60.0;
pub const RAY_LUMA: f32 = 28.0;
pub const HAZE_LUMA: f32 = 16.0;
pub const HORIZON_LUMA: f32 = 130.0;
pub const GRID_LUMA: f32 = 80.0;
pub const LIGHT_LUMA: f32 = 150.0;
pub const STAR_LUMA: f32 = 150.0;
pub const DISC_LUMA: f32 = 30.0;
pub const RAIN_LUMA: f32 = 30.0;

/// How much of what is behind the far city its towers hide: a haze, not
/// a wall.
pub const TOWER_SHADE: f32 = 0.55;

/// The deepest the field goes: the ground's foot and the corners.
pub const DEEP: Color32 = Color32::from_rgb(0x07, 0x05, 0x11);

/// How each hour weighs its colours.
struct Mood {
    /// How much of the skyline's sky the field takes (the rest is
    /// [`DEEP`]): day's bright blue is taken least.
    sky: f32,
    /// Each bloom's share of [`BLOOM_LUMA`].
    weights: [f32; BLOOMS],
    aurora: f32,
    /// The aurora's foot in the water line's glow (else Tide's cool
    /// green-blue), its top in the sun's glow (else the sky's).
    foot_warm: bool,
    top_sun: bool,
    /// The grid's lines: which bloom's colour they lean to from the
    /// accent, and how far; how much of the water line's glow the
    /// horizon takes over the sun's.
    grid: (usize, f32),
    horizon_warm: f32,
}

fn mood(phase: Phase) -> Mood {
    match phase {
        // Purple, cyan and pink.
        Phase::Night => Mood {
            sky: 0.95,
            weights: [1.0, 0.8, 0.75, 0.0, 0.9],
            aurora: 1.0,
            foot_warm: false,
            top_sun: true,
            grid: (2, 0.45),
            horizon_warm: 0.15,
        },
        // Warm gold.
        Phase::Dawn => Mood {
            sky: 0.62,
            weights: [0.55, 0.25, 0.7, 1.0, 0.5],
            aurora: 0.7,
            foot_warm: true,
            top_sun: false,
            grid: (3, 0.9),
            horizon_warm: 0.7,
        },
        // Soft blue.
        Phase::Day => Mood {
            // The Play hero's day sky is a bright azure; this much of it
            // keeps the window's top deep enough for white text.
            sky: 0.30,
            weights: [0.95, 0.55, 0.25, 0.15, 0.9],
            aurora: 0.55,
            foot_warm: false,
            top_sun: false,
            grid: (2, 0.1),
            horizon_warm: 0.5,
        },
        // Orange and magenta.
        Phase::Dusk => Mood {
            sky: 0.75,
            weights: [0.6, 0.3, 0.95, 0.9, 0.65],
            aurora: 0.85,
            foot_warm: true,
            top_sun: true,
            grid: (2, 0.75),
            horizon_warm: 0.55,
        },
    }
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Luma (0 to 255) of a colour's channels, by Rec. 709's weights: near
/// how light the eye reads it, so each hue's light has the same strength.
fn luma(c: Color32) -> f32 {
    0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b())
}

/// `c` as light that adds `level` of luma: its hue kept, its strength set.
pub fn light(c: Color32, level: f32) -> Color32 {
    let l = luma(c);
    let top = f32::from(c.r().max(c.g()).max(c.b()));
    if l <= 0.0 || !level.is_finite() || level <= 0.0 {
        return Color32::TRANSPARENT;
    }
    let k = (level / l).min(255.0 / top);
    let ch = |v: u8| (f32::from(v) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(ch(c.r()), ch(c.g()), ch(c.b()), 0)
}

/// Light `c` at `k` of its strength.
fn dim(c: Color32, k: f32) -> Color32 {
    let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 0.0 };
    let ch = |v: u8| (f32::from(v) * k + 0.5) as u8;
    Color32::from_rgba_premultiplied(ch(c.r()), ch(c.g()), ch(c.b()), ch(c.a()))
}

/// An opaque colour darkened to `k`.
fn shade(c: Color32, k: f32) -> Color32 {
    let ch = |v: u8| (f32::from(v) * k.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(ch(c.r()), ch(c.g()), ch(c.b()))
}

/// The backdrop's colours under `sky`, its lights in `accent`.
pub fn field(sky: Sky, accent: Color32) -> Field {
    let pal = skyline::palette(sky);
    let m = mood(sky.phase);
    let wet = if sky.rain { 0.72 } else { 1.0 };
    let deep = |c: [u8; 3], k: f32| tokens::mix(DEEP, rgb(c), k * if sky.rain { 0.85 } else { 1.0 });
    let colours = [rgb(pal.sky[4].1), accent, rgb(pal.sun_glow[0].0), rgb(pal.horizon[1].0), rgb(pal.sky[3].1)];
    let foot = if m.foot_warm { colours[3] } else { tokens::TIDE };
    let top = if m.top_sun { colours[2] } else { colours[0] };
    let hot = tokens::mix(colours[2], colours[3], m.horizon_warm);
    // The upper stops lean to the violet under them, so the top is never
    // one flat colour.
    let sky_stops: [Color32; SKY_STOPS] = std::array::from_fn(|i| {
        let c = deep(pal.sky[i + 1].1, m.sky);
        if i < 2 { tokens::mix(c, deep(pal.sky[3].1, m.sky), 0.3 - 0.12 * i as f32) } else { c }
    });
    Field {
        sky: sky_stops,
        ground: [shade(sky_stops[SKY_STOPS - 1], 0.42), DEEP],
        blooms: std::array::from_fn(|i| light(colours[i], BLOOM_LUMA * m.weights[i] * wet)),
        aurora: [light(foot, AURORA_LUMA * m.aurora * wet), light(top, AURORA_LUMA * 0.75 * m.aurora * wet)],
        glow: light(hot, GLOW_LUMA * wet),
        rays: light(tokens::mix(hot, Color32::WHITE, 0.2), RAY_LUMA * wet),
        haze: light(tokens::mix(colours[0], hot, 0.5), HAZE_LUMA * if sky.rain { 1.4 } else { 1.0 }),
        horizon: light(tokens::mix(hot, Color32::WHITE, 0.35), HORIZON_LUMA),
        grid: light(tokens::mix(accent, colours[m.grid.0], m.grid.1), GRID_LUMA),
        towers: tokens::fade(shade(sky_stops[0], 0.5), TOWER_SHADE),
        lights: [
            light(Color32::from_rgb(0xFF, 0xC0, 0x6A), LIGHT_LUMA),
            light(Color32::from_rgb(0x9C, 0xDE, 0xFF), LIGHT_LUMA),
            light(accent, LIGHT_LUMA),
        ],
        lit: pal.windows.max(0.12),
        stars: pal.stars,
        rain: sky.rain.then(|| light(rgb(pal.rain.0), RAIN_LUMA)),
    }
}

// ---------------------------------------------------------------- things ---

pub const STARS: usize = 130;
pub const LIGHTS: usize = 220;
pub const TOWERS: usize = 44;
pub const DISCS: usize = 16;
pub const DROPS: usize = 64;
pub const RAYS: usize = 15;

/// The seed the backdrop's things are made from.
pub const SEED: u64 = scene::SEED ^ 0x0BAC_CD20_B000_0001;

/// A star (`y` a share of the window's height), or one of the far city's
/// lights (`y` a share of its tower's height above the horizon).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Dot {
    x: f32,
    y: f32,
    size: f32,
    level: f32,
    phase: f32,
    /// A light's colour: 0 warm, 1 cool, 2 the accent.
    hue: u8,
    glow: bool,
}

/// A far tower: its left and width (shares of the width), its height (a
/// share of the city's band).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Block {
    x: f32,
    w: f32,
    h: f32,
}

/// A bokeh disc: where it starts (shares of the window), its radius
/// (points), the bloom it takes its colour from, and how fast it rises
/// (window heights a second).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Disc {
    x: f32,
    y: f32,
    r: f32,
    bloom: u8,
    level: f32,
    rise: f32,
    phase: f32,
}

/// A raindrop's streak: where across it falls (a share of the width),
/// where in its fall it starts (0 to 1), how fast (falls a second), how
/// long (points) and how bright.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Drop {
    x: f32,
    start: f32,
    speed: f32,
    length: f32,
    level: f32,
}

/// A ray of light fanning up from the horizon's glow: its lean from
/// straight up (radians), half its width (radians), how bright, and how
/// fast and from where it swells and fades.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ray {
    lean: f32,
    half: f32,
    level: f32,
    speed: f32,
    phase: f32,
}

/// Everything in the backdrop that is placed: fixed in number, the same
/// at every start.
#[derive(Clone, Debug, PartialEq)]
pub struct Things {
    stars: [Dot; STARS],
    towers: [Block; TOWERS],
    lights: [Dot; LIGHTS],
    discs: [Disc; DISCS],
    drops: [Drop; DROPS],
    rays: [Ray; RAYS],
}

pub fn things() -> Things {
    let mut rng = Rng::new(SEED);
    let stars = std::array::from_fn(|_| Dot {
        x: rng.unit(),
        y: rng.range(0.02, 0.85),
        size: rng.range(0.9, 2.0),
        level: rng.range(0.25, 1.0),
        phase: rng.range(0.0, TAU),
        hue: 0,
        glow: false,
    });
    // The far city: towers side by side from past the left edge, taller
    // right of the middle.
    let mut x = -0.03;
    let towers: [Block; TOWERS] = std::array::from_fn(|_| {
        let w = rng.range(0.012, 0.034);
        let at = x + w * 0.5;
        let tall = 0.3 + 0.7 * (-((at - 0.62) / 0.22).powi(2)).exp().max(0.45 * (-((at - 0.22) / 0.1).powi(2)).exp());
        let b = Block { x, w, h: (tall * rng.range(0.45, 1.0)).clamp(0.15, 1.0) };
        x += w + if rng.chance(0.3) { rng.range(0.0, 0.006) } else { 0.0 };
        b
    });
    let lights = std::array::from_fn(|_| {
        let t = towers[(rng.next() % TOWERS as u64) as usize];
        let hue = match rng.unit() {
            r if r < 0.6 => 0,
            r if r < 0.9 => 1,
            _ => 2,
        };
        Dot {
            x: t.x + t.w * rng.range(0.15, 0.85),
            y: t.h * rng.range(0.04, 0.9),
            size: rng.range(1.0, 2.0),
            level: rng.range(0.4, 1.0),
            phase: rng.range(0.0, TAU),
            hue,
            glow: rng.chance(0.14),
        }
    });
    // The nearest bokeh: a few big soft discs, more small ones.
    let discs = std::array::from_fn(|i| Disc {
        x: rng.range(0.02, 0.98),
        y: rng.unit(),
        r: if i % 4 == 0 { rng.range(48.0, 84.0) } else { rng.range(14.0, 40.0) },
        bloom: (i % BLOOMS) as u8,
        level: rng.range(0.5, 1.0),
        rise: rng.range(0.006, 0.016),
        phase: rng.range(0.0, TAU),
    });
    let drops = std::array::from_fn(|_| Drop {
        x: rng.range(-0.05, 1.15),
        start: rng.unit(),
        speed: rng.range(0.45, 0.7),
        length: rng.range(28.0, 64.0),
        level: rng.range(0.35, 1.0),
    });
    let rays = std::array::from_fn(|i| {
        let u = (i as f32 + rng.range(0.2, 0.8)) / RAYS as f32;
        Ray {
            lean: (u - 0.5) * 2.7,
            half: rng.range(0.018, 0.05),
            level: rng.range(0.45, 1.0),
            speed: rng.range(0.35, 0.9),
            phase: rng.range(0.0, TAU),
        }
    });
    Things { stars, towers, lights, discs, drops, rays }
}

// -------------------------------------------------------------- movement ---

/// The parallax depths: what shifts with the pointer, and how far.
pub const KINDS: usize = 6;
const K_STARS: usize = 0;
const K_BLOOMS: usize = 1;
const K_AURORA: usize = 2;
const K_CITY: usize = 3;
const K_FLOOR: usize = 4;
const K_NEAR: usize = 5;

/// How far (points) each depth shifts with the pointer at the window's
/// edge, across (up and down a little less): the stars, the blooms, the
/// aurora, the far city (and the grid's far end), the grid's near edge,
/// and the bokeh and the rain.
pub const DEPTH: [f32; KINDS] = [3.0, 8.0, 6.0, 5.0, 15.0, 20.0];
/// None shifts further than this.
pub const MAX_SHIFT: f32 = 20.0;
/// Up and down is this share of across.
const SHIFT_Y: f32 = 0.6;
/// Each depth's spring, radians a second: the nearer, the quicker.
const RATE: [f32; KINDS] = [3.5, 4.0, 4.0, 4.5, 6.5, 7.5];

const _: () = {
    let mut i = 0;
    while i < KINDS {
        assert!(DEPTH[i] > 0.0 && DEPTH[i] <= MAX_SHIFT);
        i += 1;
    }
};

/// A critically damped spring on the pointer's pull, -1 to 1 each way:
/// it eases toward its target without a jump, and lands on it exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: [f32; 2],
    pub v: [f32; 2],
}

impl Spring {
    /// `dt` seconds toward `target` at `rate` (radians a second).
    pub fn step(&mut self, target: [f32; 2], dt: f32, rate: f32) {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        if dt == 0.0 {
            return;
        }
        let decay = (-rate * dt).exp();
        for i in 0..2 {
            let goal = if target[i].is_finite() { target[i].clamp(-1.0, 1.0) } else { 0.0 };
            // The exact step of x'' = -rate² e - 2 rate x': stable at any dt.
            let e = self.x[i] - goal;
            let c = self.v[i] + rate * e;
            let mut x = goal + (e + c * dt) * decay;
            let mut v = (self.v[i] - rate * c * dt) * decay;
            if !x.is_finite() || !v.is_finite() {
                (x, v) = (goal, 0.0);
            }
            if x.abs() > 1.0 {
                (x, v) = (x.clamp(-1.0, 1.0), 0.0);
            }
            if (x - goal).abs() < 1e-4 && v.abs() < 1e-3 {
                (x, v) = (goal, 0.0);
            }
            self.x[i] = x;
            self.v[i] = v;
        }
    }

    /// How far (points) a layer at `kind`'s depth is shifted: away from
    /// the pointer.
    pub fn shift(&self, kind: usize) -> Vec2 {
        let d = DEPTH[kind.min(KINDS - 1)];
        vec2(-self.x[0] * d, -self.x[1] * d * SHIFT_Y)
    }
}

/// Where the blooms sit and how far their hue is turned on a page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    /// Shares of the window's size.
    pub offset: Vec2,
    /// Each bloom's colour this far toward the next one's.
    pub hue: f32,
}

/// How far a page moves the blooms (a share of the window), turns their
/// hue, and how long the change takes to settle.
pub const POSE_REACH: f32 = 0.045;
pub const POSE_HUE: f32 = 0.3;
pub const POSE_SECS: f32 = 0.6;

/// The blooms' pose on the `page`th page: Play at home, each other page a
/// step round a circle (the golden angle, so neighbours differ).
pub fn pose(page: usize) -> Pose {
    if page == 0 {
        return Pose::default();
    }
    let a = page as f32 * 2.399_963;
    Pose {
        offset: vec2(a.cos(), a.sin()) * POSE_REACH,
        hue: POSE_HUE * (page as f32 * 0.618_034).fract(),
    }
}

/// A change of pose under way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub from: Pose,
    pub to: Pose,
    pub since: f64,
}

impl Turn {
    /// How far it has come at `now`: 0 to 1 over [`POSE_SECS`], on the
    /// spring.
    pub fn progress(&self, now: f64) -> f32 {
        motion::progress((now - self.since) as f32, POSE_SECS)
    }

    pub fn at(&self, now: f64) -> Pose {
        let t = self.progress(now);
        if t >= 1.0 {
            return self.to;
        }
        let t = motion::spring(t);
        Pose {
            offset: self.from.offset + (self.to.offset - self.from.offset) * t,
            hue: motion::lerp(self.from.hue, self.to.hue, t),
        }
    }
}

// ----------------------------------------------------------------- shape ---

/// Points round a circle, made once.
const AROUND: usize = 32;

fn ring() -> [Vec2; AROUND] {
    std::array::from_fn(|i| {
        let a = TAU * i as f32 / AROUND as f32;
        vec2(a.cos(), a.sin())
    })
}

/// A soft round light at `c`, `r` across and down: `rings` of (share of
/// the radius, colour), the middle first. Every `step`th point of the
/// circle is used.
fn fan(m: &mut Mesh, circle: &[Vec2; AROUND], c: Pos2, r: Vec2, rings: &[(f32, Color32)], step: usize) {
    fan_turned(m, circle, c, r, 0.0, rings, step);
}

/// [`fan`], its axes turned `turn` radians.
fn fan_turned(m: &mut Mesh, circle: &[Vec2; AROUND], c: Pos2, r: Vec2, turn: f32, rings: &[(f32, Color32)], step: usize) {
    let n = (AROUND / step.max(1)) as u32;
    let base = m.vertices.len() as u32;
    let (sin, cos) = turn.sin_cos();
    m.colored_vertex(c, rings[0].1);
    for &(t, col) in &rings[1..] {
        for k in 0..n as usize {
            let d = circle[k * step.max(1)];
            let (x, y) = (d.x * r.x * t, d.y * r.y * t);
            m.colored_vertex(c + vec2(x * cos - y * sin, x * sin + y * cos), col);
        }
    }
    for i in 0..n {
        m.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % n);
    }
    for ring in 0..rings.len() as u32 - 2 {
        let (a, b) = (base + 1 + ring * n, base + 1 + (ring + 1) * n);
        for i in 0..n {
            let j = (i + 1) % n;
            m.add_triangle(a + i, b + i, b + j);
            m.add_triangle(a + i, b + j, a + j);
        }
    }
}

/// A soft line through `pts`, its colour at each point, its core `half`
/// wide each side, fading to nothing a point further.
fn line<const N: usize>(m: &mut Mesh, pts: [(Pos2, Color32); N], half: f32) {
    let base = m.vertices.len() as u32;
    for i in 0..N {
        let before = pts[i.saturating_sub(1)].0;
        let after = pts[(i + 1).min(N - 1)].0;
        let d = (after - before).normalized();
        let n = vec2(-d.y, d.x) * (half + 0.8);
        let (p, c) = pts[i];
        m.colored_vertex(p - n, Color32::TRANSPARENT);
        m.colored_vertex(p, c);
        m.colored_vertex(p + n, Color32::TRANSPARENT);
    }
    for i in 0..N as u32 - 1 {
        let (a, b) = (base + 3 * i, base + 3 * (i + 1));
        for k in 0..2 {
            m.add_triangle(a + k, b + k, b + k + 1);
            m.add_triangle(a + k, b + k + 1, a + k + 1);
        }
    }
}

/// A small soft square of light, `size` across (fainter when under a
/// point).
fn dot(m: &mut Mesh, c: Pos2, size: f32, col: Color32) {
    let s = size.max(1.0) * 0.5;
    let col = if size < 1.0 { dim(col, size) } else { col };
    let base = m.vertices.len() as u32;
    for (d, colour) in [(s, col), (s + 0.9, Color32::TRANSPARENT)] {
        m.colored_vertex(c + vec2(-d, -d), colour);
        m.colored_vertex(c + vec2(d, -d), colour);
        m.colored_vertex(c + vec2(d, d), colour);
        m.colored_vertex(c + vec2(-d, d), colour);
    }
    m.add_triangle(base, base + 1, base + 2);
    m.add_triangle(base, base + 2, base + 3);
    for i in 0..4 {
        let j = (i + 1) % 4;
        m.add_triangle(base + i, base + 4 + i, base + 4 + j);
        m.add_triangle(base + i, base + 4 + j, base + j);
    }
}

/// A rectangle, `top` colour at its top, `foot` at its foot.
fn block(m: &mut Mesh, r: Rect, top: Color32, foot: Color32) {
    let base = m.vertices.len() as u32;
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.right_bottom(), foot);
    m.colored_vertex(r.left_bottom(), foot);
    m.add_triangle(base, base + 1, base + 2);
    m.add_triangle(base, base + 2, base + 3);
}

/// Points round a rounded rect, `steps` + 1 on each corner, into `out`.
fn rounded(r: Rect, radius: f32, out: &mut [Pos2; 4 * (HALO_STEPS + 1)]) {
    let rad = radius.min(r.width() * 0.5).min(r.height() * 0.5).max(0.0);
    let corners = [
        (pos2(r.left() + rad, r.top() + rad), 0.5 * TAU),
        (pos2(r.right() - rad, r.top() + rad), 0.75 * TAU),
        (pos2(r.right() - rad, r.bottom() - rad), 0.0),
        (pos2(r.left() + rad, r.bottom() - rad), 0.25 * TAU),
    ];
    for (k, (c, start)) in corners.into_iter().enumerate() {
        for i in 0..=HALO_STEPS {
            let a = start + 0.25 * TAU * i as f32 / HALO_STEPS as f32;
            out[k * (HALO_STEPS + 1) + i] = c + vec2(a.cos(), a.sin()) * rad;
        }
    }
}

const HALO_STEPS: usize = 6;
/// The shade round the hero: how far out each ring is and how dark.
const HALO: [(f32, f32); 4] = [(0.0, 0.5), (18.0, 0.3), (42.0, 0.1), (72.0, 0.0)];

// ------------------------------------------------------------------ draw ---

/// Where the far horizon sits, as a share of the window's height, and how
/// tall the far city stands over it.
pub const HORIZON: f32 = 0.72;
pub const CITY: f32 = 0.075;

/// What a frame of the moving layers shows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    window: Rect,
    sidebar: f32,
    bar: f32,
    clock: f32,
    shift: [Vec2; KINDS],
    pose: Pose,
    field: Field,
}

/// Where across the window the eye rests: the middle of the page, right of
/// the sidebar. The glow, its rays and the grid's far point sit under it.
fn middle(window: Rect, sidebar: f32) -> f32 {
    let side = sidebar.clamp(0.0, window.width() * 0.5);
    window.left() + side + (window.width() - side) * 0.5
}

/// The whole field (opaque): the sky's stops down to the horizon, the
/// ground under it, its edges and corners darkened.
fn build_base(m: &mut Mesh, window: Rect, f: &Field) {
    m.vertices.clear();
    m.indices.clear();
    const COLS: usize = 10;
    // Down the window: the sky's stops (spaced as the skyline spaces them,
    // its top lifted), the horizon, then the ground to the foot.
    const ROWS: [f32; 9] = [0.0, 0.3, 0.55, 0.72, 0.86, 1.0, 1.06, 1.35, 1.0 / HORIZON];
    for &r in &ROWS {
        let v = r * HORIZON;
        let c = if r <= 0.3 {
            tokens::mix(f.sky[0], f.sky[1], r / 0.3)
        } else if r <= 0.55 {
            tokens::mix(f.sky[1], f.sky[2], (r - 0.3) / 0.25)
        } else if r <= 0.72 {
            tokens::mix(f.sky[2], f.sky[3], (r - 0.55) / 0.17)
        } else if r <= 1.0 {
            tokens::mix(f.sky[3], f.sky[4], (r - 0.72) / 0.28)
        } else if r <= 1.06 {
            tokens::mix(f.sky[4], f.ground[0], (r - 1.0) / 0.06)
        } else {
            tokens::mix(f.ground[0], f.ground[1], ((r - 1.06) / (1.0 / HORIZON - 1.06)).clamp(0.0, 1.0))
        };
        for col in 0..=COLS {
            let u = col as f32 / COLS as f32;
            m.colored_vertex(pos2(window.left() + u * window.width(), window.top() + v * window.height()), shade(c, 1.0 - vignette(u, v)));
        }
    }
    let w = COLS as u32 + 1;
    for row in 0..ROWS.len() as u32 - 1 {
        for col in 0..COLS as u32 {
            let a = row * w + col;
            m.add_triangle(a, a + 1, a + w + 1);
            m.add_triangle(a, a + w + 1, a + w);
        }
    }
}

/// How much the field's edges and corners are darkened at (`u`, `v`),
/// shares of the window: none round the middle, most in the corners.
fn vignette(u: f32, v: f32) -> f32 {
    let d = ((u - 0.56) / 0.66).powi(2) + ((v - 0.46) / 0.72).powi(2);
    let k = (VIGNETTE * d).clamp(0.0, VIGNETTE);
    // Faint enough to read as none is none (the recolouring leaves no
    // shade alone that faint).
    if k < 0.1 { 0.0 } else { k }
}

/// The most the corners are darkened.
pub const VIGNETTE: f32 = 0.55;

/// Where a bloom lives (shares of the window), how big it is (shares of
/// the width and the height), how far and how fast it drifts and swells
/// (seconds a round), and how it morphs: its axes trading size and its
/// turn.
struct Home {
    at: (f32, f32),
    size: (f32, f32),
    drift: (f32, f32),
    period: (f32, f32),
    breathe: f32,
    morph: f32,
}

const HOMES: [Home; BLOOMS] = [
    Home { at: (0.3, 0.18), size: (0.55, 0.46), drift: (0.12, 0.07), period: (23.0, 17.0), breathe: 7.0, morph: 11.0 },
    Home { at: (0.84, 0.14), size: (0.46, 0.44), drift: (0.1, 0.08), period: (19.0, 29.0), breathe: 9.0, morph: 13.0 },
    Home { at: (0.78, 0.6), size: (0.5, 0.36), drift: (0.12, 0.05), period: (27.0, 15.0), breathe: 6.0, morph: 9.0 },
    Home { at: (0.22, 0.66), size: (0.46, 0.34), drift: (0.1, 0.05), period: (31.0, 21.0), breathe: 8.0, morph: 12.0 },
    Home { at: (0.56, 0.4), size: (0.66, 0.5), drift: (0.13, 0.08), period: (37.0, 25.0), breathe: 10.0, morph: 15.0 },
];

/// The sky: stars, the blooms, the aurora's curtains, the high haze, and
/// the hot glow on the horizon with its rays, all light.
fn build_sky(m: &mut Mesh, circle: &[Vec2; AROUND], th: &Things, v: &View) {
    m.vertices.clear();
    m.indices.clear();
    let (w, h, o) = (v.window.width(), v.window.height(), v.window.min);
    let f = &v.field;
    let t = v.clock;
    if f.stars > 0.0 {
        let at = v.shift[K_STARS];
        let star = light(Color32::from_rgb(0xE8, 0xE4, 0xFF), STAR_LUMA * f.stars);
        for s in &th.stars {
            let k = s.level * flicker(s.phase, t * 0.6);
            dot(m, o + vec2(s.x * w, s.y * h * HORIZON) + at, s.size, dim(star, k));
        }
    }
    let at = v.shift[K_BLOOMS];
    for (i, home) in HOMES.iter().enumerate() {
        let c = tokens::mix(f.blooms[i], f.blooms[(i + 1) % BLOOMS], v.pose.hue);
        if c == Color32::TRANSPARENT {
            continue;
        }
        let lean = 1.0 + 0.35 * i as f32;
        let x = home.at.0 + v.pose.offset.x * lean + home.drift.0 * (t * TAU / home.period.0 + i as f32).sin();
        let y = home.at.1 + v.pose.offset.y * lean + home.drift.1 * (t * TAU / home.period.1 + 2.0 * i as f32).cos();
        let breath = (t * TAU / home.breathe + i as f32).sin();
        let morph = (t * TAU / home.morph + 1.7 * i as f32).sin();
        let core = dim(c, 0.8 + 0.2 * breath);
        let r = vec2(home.size.0 * w * (1.0 + 0.2 * morph), home.size.1 * h * (1.0 - 0.16 * morph)) * (1.0 + 0.06 * breath);
        let turn = 0.4 * (t * TAU / (home.morph * 1.7) + i as f32).sin();
        let rings = [(0.0, core), (0.2, dim(core, 0.9)), (0.42, dim(core, 0.62)), (0.68, dim(core, 0.27)), (1.0, Color32::TRANSPARENT)];
        fan_turned(m, circle, o + vec2(x * w, y * h) + at, r, turn, &rings, 1);
    }
    // The aurora: two curtains high up, brightest along their wavy feet,
    // fading up into their top colour, in folds and rays that travel.
    let at = v.shift[K_AURORA];
    for (n, (y, height, seed)) in [(0.32f32, 0.3f32, 0.0f32), (0.2, 0.2, 2.7)].into_iter().enumerate() {
        let level = if n == 0 { 1.0 } else { 0.65 };
        curtain(m, o + at, (w, h), (y, height, seed), t, (dim(f.aurora[0], level), dim(f.aurora[1], level)));
    }
    haze_band(m, (o + at, w), (0.46 * h, 0.2 * h), t * 9.0, (0.0041, 0.0093, 0.4), dim(f.haze, 0.7));
    // The hot glow on the horizon, under the eye, and its rays.
    let at = v.shift[K_CITY];
    let sun = pos2(middle(v.window, v.sidebar), o.y + h * HORIZON) + at;
    rays(m, sun, h, &th.rays, t, f.rays);
    let swell = 0.9 + 0.1 * (t * 0.7).sin();
    let glow = dim(f.glow, swell);
    fan(m, circle, sun, vec2(0.42 * w, 0.2 * h), &[(0.0, glow), (0.15, dim(glow, 0.8)), (0.4, dim(glow, 0.38)), (0.7, dim(glow, 0.1)), (1.0, Color32::TRANSPARENT)], 1);
}

/// How far (radians) the rays sweep each way and how long a sweep and a
/// breath take (seconds).
pub const RAY_SWEEP: f32 = 0.16;
pub const RAY_SWEEP_SECS: f32 = 26.0;
pub const RAY_BREATH_SECS: f32 = 7.0;

/// A flicker between dim and full (0.3 to 1), its own speed from `phase`.
fn flicker(phase: f32, t: f32) -> f32 {
    let speed = 0.8 + 2.6 * (phase * 3.7).fract();
    let s = 0.5 + 0.5 * (t * speed + phase).sin();
    0.3 + 0.7 * s * s
}

/// The rays fanning up from `from`, `h` the window's height: each a soft
/// wedge, bright at its foot, swelling and fading on its own and swaying a
/// little.
fn rays(m: &mut Mesh, from: Pos2, h: f32, rays: &[Ray; RAYS], t: f32, c: Color32) {
    if c == Color32::TRANSPARENT {
        return;
    }
    let reach = h * 1.1;
    // The whole fan sweeps slowly side to side and breathes; each ray
    // swells and fades on its own.
    let sweep = RAY_SWEEP * (t * TAU / RAY_SWEEP_SECS).sin();
    let breath = 0.7 + 0.3 * (t * TAU / RAY_BREATH_SECS).sin();
    for r in rays {
        let k = breath * r.level * (0.35 + 0.65 * (0.5 + 0.5 * (t * r.speed + r.phase).sin()));
        let lean = r.lean + sweep + 0.04 * (t * 0.21 + r.phase).sin();
        let at = |a: f32, d: f32| from + vec2(a.sin(), -a.cos()) * d;
        let base = m.vertices.len() as u32;
        m.colored_vertex(from, dim(c, k));
        for (d, share) in [(reach * 0.35, 0.55), (reach, 0.0)] {
            m.colored_vertex(at(lean - r.half, d), Color32::TRANSPARENT);
            m.colored_vertex(at(lean, d), dim(c, k * share));
            m.colored_vertex(at(lean + r.half, d), Color32::TRANSPARENT);
        }
        m.add_triangle(base, base + 1, base + 2);
        m.add_triangle(base, base + 2, base + 3);
        for k in 0..2 {
            let (a, b) = (base + 1 + k, base + 4 + k);
            m.add_triangle(a, b, b + 1);
            m.add_triangle(a, b + 1, a + 1);
        }
    }
}

/// A band of haze across the window at `y`, `thick` tall, in drifting
/// lumps: `drift` points along, `(f1, f2, floor)` its lumps' two
/// frequencies (a point) and how faint between them.
fn haze_band(m: &mut Mesh, (o, w): (Pos2, f32), (y, thick): (f32, f32), drift: f32, (f1, f2, floor): (f32, f32, f32), c: Color32) {
    if c == Color32::TRANSPARENT {
        return;
    }
    const COLS: u32 = 40;
    let base = m.vertices.len() as u32;
    for i in 0..=COLS {
        let x = o.x - MAX_SHIFT + (w + 2.0 * MAX_SHIFT) * i as f32 / COLS as f32;
        let a = 0.5 + 0.5 * ((x + drift) * f1).sin();
        let b = 0.5 + 0.5 * ((x + drift * 0.6) * f2 + 1.3).sin();
        let k = floor + (1.0 - floor) * a * b;
        let edge = (i.min(COLS - i) as f32 / 4.0).min(1.0);
        m.colored_vertex(pos2(x, o.y + y - thick * 0.5), Color32::TRANSPARENT);
        m.colored_vertex(pos2(x, o.y + y), dim(c, k * edge));
        m.colored_vertex(pos2(x, o.y + y + thick * 0.5), Color32::TRANSPARENT);
    }
    for i in 0..COLS {
        let (a, b) = (base + 3 * i, base + 3 * (i + 1));
        for k in 0..2 {
            m.add_triangle(a + k, b + k, b + k + 1);
            m.add_triangle(a + k, b + k + 1, a + k + 1);
        }
    }
}

/// One aurora curtain across the window: its foot at `y` (share of the
/// height), `height` tall, folded by `seed`.
fn curtain(m: &mut Mesh, o: Pos2, (w, h): (f32, f32), (y, height, seed): (f32, f32, f32), t: f32, (foot, top): (Color32, Color32)) {
    const COLS: u32 = 72;
    let base = m.vertices.len() as u32;
    let height = height * h;
    for i in 0..=COLS {
        let u = i as f32 / COLS as f32;
        let x = o.x - MAX_SHIFT + u * (w + 2.0 * MAX_SHIFT);
        let wave = (u * 5.1 + t * 0.55 + seed).sin() * 0.5 + (u * 11.3 - t * 0.37 + seed * 2.0).sin() * 0.22;
        let fy = o.y + y * h + wave * height * 0.45;
        let tall = height * (0.75 + 0.25 * (u * 7.7 + t * 0.45 + seed).sin());
        let ends = (u * 6.0).min((1.0 - u) * 6.0).clamp(0.0, 1.0);
        let folds = 0.5 + 0.5 * (u * 9.0 - t * 0.8 + seed).sin();
        let rays = 0.6 + 0.4 * (u * 47.0 + t * 1.3 + seed * 3.0).sin();
        let k = ends * (0.3 + 0.7 * folds * folds) * rays;
        m.colored_vertex(pos2(x, fy + 9.0), Color32::TRANSPARENT);
        m.colored_vertex(pos2(x, fy), dim(foot, k));
        m.colored_vertex(pos2(x, fy - tall * 0.45), dim(tokens::mix(foot, top, 0.6), k * 0.6));
        m.colored_vertex(pos2(x, fy - tall), Color32::TRANSPARENT);
    }
    for i in 0..COLS {
        let (a, b) = (base + 4 * i, base + 4 * (i + 1));
        for k in 0..3 {
            m.add_triangle(a + k, b + k, b + k + 1);
            m.add_triangle(a + k, b + k + 1, a + k + 1);
        }
    }
}

/// A soft horizontal band of light at `y`, `thick` tall (more above than
/// under), brightest a little right of the middle of its run.
fn glow_band(m: &mut Mesh, y: f32, x0: f32, x1: f32, thick: f32, c: Color32) {
    const ALONG: u32 = 12;
    let base = m.vertices.len() as u32;
    for i in 0..=ALONG {
        let u = i as f32 / ALONG as f32;
        let x = x0 + (x1 - x0) * u;
        let k = 0.4 + 0.6 * (-((u - 0.6) / 0.3).powi(2)).exp();
        m.colored_vertex(pos2(x, y - thick * 0.5), Color32::TRANSPARENT);
        m.colored_vertex(pos2(x, y - thick * 0.08), dim(c, k * 0.8));
        m.colored_vertex(pos2(x, y), dim(c, k));
        m.colored_vertex(pos2(x, y + thick * 0.25), Color32::TRANSPARENT);
    }
    for i in 0..ALONG {
        let (a, b) = (base + 4 * i, base + 4 * (i + 1));
        for k in 0..3 {
            m.add_triangle(a + k, b + k, b + k + 1);
            m.add_triangle(a + k, b + k + 1, a + k + 1);
        }
    }
}

/// The far city on the horizon: its towers a haze against the glow, its
/// lights twinkling, as many on as the hour has.
fn build_city(m: &mut Mesh, circle: &[Vec2; AROUND], th: &Things, v: &View) {
    m.vertices.clear();
    m.indices.clear();
    let (w, h, o) = (v.window.width(), v.window.height(), v.window.min);
    let f = &v.field;
    let at = v.shift[K_CITY];
    let hy = o.y + h * HORIZON + at.y;
    let band = h * CITY;
    let span = w + 2.0 * MAX_SHIFT;
    let x_of = |x: f32| o.x - MAX_SHIFT + x * span + at.x;
    let top = dim(f.towers, 0.6);
    for b in &th.towers {
        let r = Rect::from_min_max(pos2(x_of(b.x), hy - b.h * band), pos2(x_of(b.x + b.w), hy + 1.0));
        block(m, r, top, f.towers);
    }
    let t = v.clock;
    haze_band(m, (pos2(o.x + at.x, o.y), w), (h * HORIZON - band * 0.3, band * 0.9), t * 6.0, (0.006, 0.013, 0.35), f.haze);
    for l in &th.lights {
        if l.phase / TAU >= f.lit {
            continue;
        }
        let c = dim(f.lights[usize::from(l.hue.min(2))], l.level * flicker(l.phase, t));
        let p = pos2(x_of(l.x), hy - l.y * band);
        dot(m, p, l.size, c);
        if l.glow {
            fan(m, circle, p, vec2(7.0, 6.0), &[(0.0, dim(c, 0.3)), (1.0, Color32::TRANSPARENT)], 4);
        }
    }
}

/// The grid floor from the far horizon to the window's foot: its glow
/// mirrored under the horizon with a shimmering column under the glow's
/// middle, lines that meet where the eye looks and lines across that run
/// toward the viewer, fading with distance; over it the horizon's neon
/// line and a low haze drifting across.
fn build_floor(m: &mut Mesh, circle: &[Vec2; AROUND], v: &View) {
    m.vertices.clear();
    m.indices.clear();
    let (w, h, o) = (v.window.width(), v.window.height(), v.window.min);
    let (far, near) = (v.shift[K_CITY], v.shift[K_FLOOR]);
    let hy = o.y + h * HORIZON;
    let foot = o.y + h + MAX_SHIFT;
    let deep = foot - hy;
    let cx = middle(v.window, v.sidebar);
    let f = &v.field;
    let t = v.clock;
    // The reflection: the glow, flattened under the horizon, and a column
    // of bars under its middle that shimmer down toward the viewer.
    let glow = pos2(cx, hy) + far;
    fan(m, circle, glow + vec2(0.0, 0.03 * h), vec2(0.36 * w, 0.09 * h), &[(0.0, dim(f.glow, 0.5)), (0.5, dim(f.glow, 0.2)), (1.0, Color32::TRANSPARENT)], 1);
    for k in 0..REFLECTION_BARS {
        let s = ((k as f32 + (t * 0.35).rem_euclid(1.0)) / REFLECTION_BARS as f32).clamp(0.0, 1.0);
        let y = hy + 3.0 + s * s * deep * 0.55;
        let half = w * 0.09 * (1.0 - 0.5 * s) * (0.75 + 0.25 * (t * 1.9 + k as f32 * 1.3).sin());
        let c = dim(f.glow, 0.75 * (1.0 - s) * (1.0 - s));
        let x = cx + far.x + (near.x - far.x) * s;
        line(m, [(pos2(x - half, y), Color32::TRANSPARENT), (pos2(x - half * 0.4, y), c), (pos2(x + half * 0.4, y), c), (pos2(x + half, y), Color32::TRANSPARENT)], 0.6 + 1.2 * s);
    }
    let c = f.grid;
    // Where on the screen a point of the floor `s` of the way down from
    // the horizon (0) to the foot (1) lands, `dx` across at the foot.
    let at = |s: f32, dx: f32| {
        let shift = far + (near - far) * s;
        pos2(cx + dx * s + shift.x, hy + deep * s + shift.y)
    };
    let content = v.sidebar.clamp(0.0, w * 0.5);
    let pitch = ((w - content) / 7.0).max(60.0);
    let reach = ((cx - o.x).max(o.x + w - cx) + MAX_SHIFT) / pitch;
    let n = (reach.ceil() as i32 + 1).min(GRID_HALF);
    for j in -n..=n {
        let dx = j as f32 * pitch;
        line(m, [(at(0.0, dx), dim(c, 0.12)), (at(0.15, dx), dim(c, 0.3)), (at(0.45, dx), dim(c, 0.62)), (at(1.0, dx), c)], 0.5);
    }
    // Across: at depths 1 (the foot) to far, running toward the viewer one
    // step every [`GRID_STEP_SECS`].
    let run = (t / GRID_STEP_SECS).rem_euclid(1.0);
    for k in 0..GRID_ROWS {
        let z = 1.0 + (k as f32 + 1.0 - run) * GRID_DEPTH;
        let s = 1.0 / z;
        let fade = (1.0 - (z - 1.0) / (GRID_ROWS as f32 * GRID_DEPTH)).clamp(0.0, 1.0);
        let k = fade * fade * (0.25 + 0.75 * s);
        if k <= 0.004 {
            continue;
        }
        let y = at(s, 0.0).y;
        let x0 = o.x - MAX_SHIFT;
        let x1 = o.x + w + MAX_SHIFT;
        let shift = (far + (near - far) * s).x;
        let mid = |u: f32| pos2(x0 + (x1 - x0) * u + shift, y);
        line(m, [(mid(0.0), dim(c, k * 0.3)), (mid(0.3), dim(c, k)), (mid(0.7), dim(c, k)), (mid(1.0), dim(c, k * 0.3))], 0.4 + 0.5 * s);
    }
    // The horizon: a bright neon line, brightest under the glow, and its
    // soft glow.
    let y = hy + far.y;
    let x0 = o.x - MAX_SHIFT;
    let x1 = o.x + w + MAX_SHIFT;
    let u = |x: f32| pos2(x, y);
    glow_band(m, y, x0, x1, h * 0.12, dim(f.glow, 0.8));
    line(m, [(u(x0), dim(f.horizon, 0.15)), (u(cx - w * 0.3), dim(f.horizon, 0.5)), (u(cx), f.horizon), (u(cx + w * 0.3), dim(f.horizon, 0.5)), (u(x1), dim(f.horizon, 0.15))], 0.55);
    haze_band(m, (pos2(o.x + near.x, o.y), w), (h * HORIZON + deep * 0.2, deep * 0.32), t * 16.0, (0.0035, 0.0081, 0.3), f.haze);
}

/// The bars of the glow's reflection on the floor.
const REFLECTION_BARS: usize = 14;

/// The grid: at most this many lines each side of the middle; rows
/// across, their spacing in depth, and how long each takes to come one
/// row nearer.
const GRID_HALF: i32 = 12;
const GRID_ROWS: usize = 12;
const GRID_DEPTH: f32 = 0.55;
const GRID_STEP_SECS: f32 = 1.6;

/// Nearest: bokeh discs drifting up, the rain, and over all of it the
/// darkened edges.
fn build_near(m: &mut Mesh, circle: &[Vec2; AROUND], th: &Things, v: &View) {
    m.vertices.clear();
    m.indices.clear();
    let (w, h, o) = (v.window.width(), v.window.height(), v.window.min);
    let at = v.shift[K_NEAR];
    let t = v.clock;
    for d in &th.discs {
        let c = light(v.field.blooms[usize::from(d.bloom) % BLOOMS], DISC_LUMA * d.level);
        if c == Color32::TRANSPARENT {
            continue;
        }
        let y = (d.y - t * d.rise).rem_euclid(1.3) - 0.15;
        let x = d.x + 0.02 * (t * 0.3 + d.phase).sin();
        let breath = 0.6 + 0.4 * (t * 0.7 + d.phase).sin();
        let c = dim(c, breath);
        let soft = 1.0 + 7.0 / d.r;
        let rings = [(0.0, dim(c, 0.55)), (0.7, dim(c, 0.72)), (0.93, c), (soft, Color32::TRANSPARENT)];
        fan(m, circle, o + vec2(x * w, y * h) + at, Vec2::splat(d.r), &rings, 1);
    }
    if let Some(rain) = v.field.rain {
        const SLANT: f32 = 0.16;
        for d in &th.drops {
            let fall = (d.start + d.speed * t * 0.9).rem_euclid(1.0);
            let top = fall * (h + d.length) - d.length;
            let foot = top + d.length;
            let x = d.x * w;
            let a = o + vec2(x - SLANT * top, top) + at;
            let b = o + vec2(x - SLANT * foot, foot) + at;
            line(m, [(a, Color32::TRANSPARENT), (b, dim(rain, d.level))], 0.4);
        }
    }
    // The edges and corners darkened over every light, as a lens does.
    const COLS: usize = 8;
    const ROWS: usize = 6;
    let base = m.vertices.len() as u32;
    for row in 0..=ROWS {
        let v = row as f32 / ROWS as f32;
        for col in 0..=COLS {
            let u = col as f32 / COLS as f32;
            m.colored_vertex(pos2(o.x + u * w, o.y + v * h), tokens::shadow(vignette(u, v)));
        }
    }
    let wide = COLS as u32 + 1;
    for row in 0..ROWS as u32 {
        for col in 0..COLS as u32 {
            let a = base + row * wide + col;
            m.add_triangle(a, a + 1, a + wide + 1);
            m.add_triangle(a, a + wide + 1, a + wide);
        }
    }
}

/// The shade round the hero, so the backdrop never fights it, at `shown`
/// of its strength (the page's fade).
fn build_halo(m: &mut Mesh, hero: Option<Rect>, shown: f32) {
    m.vertices.clear();
    m.indices.clear();
    let Some(r) = hero else { return };
    shaded(m, r, skyline::RADIUS, &HALO.map(|(out, a)| (out, faint_none(a * shown))));
}

/// A shade's darkness, faint enough to read as none made none (see
/// `vignette`).
fn faint_none(a: f32) -> f32 {
    if a < 0.1 { 0.0 } else { a }
}

/// A dark rounded patch over `r`: `rings` of (how far out, how dark), the
/// first the inside's.
fn shaded(m: &mut Mesh, r: Rect, radius: f32, rings: &[(f32, f32)]) {
    let mut pts = [Pos2::ZERO; 4 * (HALO_STEPS + 1)];
    let n = pts.len() as u32;
    let base = m.vertices.len() as u32;
    m.colored_vertex(r.center(), tokens::shadow(rings[0].1));
    for &(out, a) in rings {
        rounded(r.expand(out), radius + out, &mut pts);
        let c = if a > 0.0 { tokens::shadow(a) } else { Color32::TRANSPARENT };
        for p in pts {
            m.colored_vertex(p, c);
        }
    }
    for i in 0..n {
        m.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % n);
    }
    for ring in 0..rings.len() as u32 - 1 {
        let (a, b) = (base + 1 + ring * n, base + 1 + (ring + 1) * n);
        for i in 0..n {
            let j = (i + 1) % n;
            m.add_triangle(a + i, b + i, b + j);
            m.add_triangle(a + i, b + j, a + j);
        }
    }
}

// ----------------------------------------------------------------- cover ---

/// The most text and surfaces the cover is laid under in a frame (the
/// rest go without; a page holds far fewer).
pub const COVERS: usize = 192;

/// How dark the cover is right under text standing on the backdrop, and
/// under a surface (a card, a control) that holds text: high in the sky,
/// and from a little over the horizon down (its glow, line and grid are
/// the brightest the backdrop gets). A page's text and cards share one
/// column of it ([`build_column`]); what stands away from the column has
/// its own, fading out softly over [`COVER_FADE`]. The backdrop may be as
/// bright as it likes beside the text, never under it.
pub const TEXT_COVER: [f32; 2] = [0.82, 0.88];
pub const SURFACE_COVER: [f32; 2] = [0.78, 0.86];

/// Where the low cover begins: this share of the window's height over the
/// horizon (less the most a layer moves).
pub const LOW_ZONE: f32 = 0.14;

/// The top of the low zone in `window`.
pub fn low_zone(window: Rect) -> f32 {
    window.top() + window.height() * (HORIZON - LOW_ZONE) - MAX_SHIFT
}

/// The cover's darkness at `r`: the low one if `r` reaches the low zone.
fn cover_level(levels: [f32; 2], r: Rect, zone: f32) -> f32 {
    if r.bottom() >= zone { levels[1] } else { levels[0] }
}

/// What the cover lies under: text, or a surface holding it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cover {
    Text(Rect),
    Surface(Rect),
}

/// The text and the surfaces in `shapes` the cover goes under, into `out`
/// (at most [`COVERS`]): every piece of text not inside a surface, and
/// every unblurred filled rectangle big enough to hold text, apart from
/// the window's panels (wider or taller than `panel`).
pub fn covers<'a>(shapes: impl Iterator<Item = (&'a Rect, &'a Shape)>, panel: Vec2, out: &mut Vec<Cover>) {
    out.clear();
    fn walk(shape: &Shape, clip: Rect, panel: Vec2, out: &mut Vec<Cover>) {
        match shape {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, panel, out)),
            Shape::Text(t) => {
                let r = t.visual_bounding_rect().intersect(clip);
                if r.is_positive() && out.len() < COVERS {
                    out.push(Cover::Text(r));
                }
            }
            Shape::Rect(r) if r.fill.a() > 0 && r.blur_width <= 0.0 => {
                let rect = r.rect.intersect(clip);
                let fits = rect.width() >= 24.0 && rect.height() >= 18.0 && rect.width() < panel.x && rect.height() < panel.y;
                if rect.is_positive() && fits && out.len() < COVERS {
                    out.push(Cover::Surface(rect));
                }
            }
            _ => {}
        }
    }
    for (clip, shape) in shapes {
        walk(shape, *clip, panel, out);
    }
    // Text on a surface is covered by the surface's cover.
    let mut i = 0;
    while i < out.len() {
        let inside = match out[i] {
            Cover::Text(r) => out.iter().any(|c| matches!(c, Cover::Surface(s) if s.expand(1.0).contains_rect(r))),
            Cover::Surface(_) => false,
        };
        if inside {
            out.swap_remove(i);
        } else {
            i += 1;
        }
    }
}

/// The cover's shape round text, and round a surface: the core's margin
/// beyond it, and how far out each step of its fade is (with how much of
/// its darkness is left there).
const TEXT_MARGIN: Vec2 = vec2(10.0, 5.0);
const COVER_FADE: [(f32, f32); 4] = [(10.0, 0.72), (26.0, 0.4), (48.0, 0.14), (72.0, 0.0)];
const SURFACE_FADE: [(f32, f32); 3] = [(10.0, 0.5), (26.0, 0.16), (44.0, 0.0)];

/// How far out of its content the page's column stays whole, and how far out
/// it has faded to nothing: at least [`COLUMN_OUT`], and over all the room
/// beside it up to [`COLUMN_FAR`] (a short fade beside much room read as a
/// dark box with blurred sides).
const COLUMN_WHOLE: f32 = 24.0;
const COLUMN_OUT: f32 = 220.0;
const COLUMN_FAR: f32 = 640.0;
/// The fade's steps.
const COLUMN_STEPS: usize = 9;
/// Beside a column with less room than the first the page is shaded to its
/// edge, and from the second on the backdrop is whole there: a thin bright
/// strip down each side of a full page is no view of anything.
const SIDE_ROOM: (f32, f32) = (120.0, 340.0);

/// The column's fade beside `room` points: how far out each step is, and how
/// much of its darkness is left there.
fn column_fade(room: f32) -> [(f32, f32); COLUMN_STEPS] {
    let far = room.clamp(COLUMN_OUT, COLUMN_FAR);
    let least = egui::remap_clamp(room, SIDE_ROOM.0..=SIDE_ROOM.1, 1.0..=0.0);
    std::array::from_fn(|k| {
        let t = k as f32 / (COLUMN_STEPS - 1) as f32;
        (egui::lerp(COLUMN_WHOLE..=far, t), (1.0 - t * t * (3.0 - 2.0 * t)).max(least))
    })
}
/// A surface at least this wide is one of the page's cards.
const CARD_MIN_W: f32 = 180.0;

/// The page's column: from the left of its cards to their right, and from
/// the page's top to the foot of the last thing standing in it. None on a
/// page with neither. `parts`: from where to where a page in parts reaches.
fn column(covers: &[Cover], page: Rect, parts: Option<(f32, f32)>) -> Option<Rect> {
    let cards = covers.iter().filter_map(|c| match *c {
        Cover::Surface(r) if r.width() >= CARD_MIN_W && page.contains(r.center()) => Some(r),
        _ => None,
    });
    let cards = cards.reduce(Rect::union);
    // A page in parts is shaded as wide as they are and to its foot,
    // whatever was drawn first: a full page (a drawn keyboard) has more than
    // [`COVERS`] pieces, so its cards may not be among them.
    if let Some((l, r)) = parts {
        let (l, r) = cards.map_or((l, r), |c| (l.min(c.left()), r.max(c.right())));
        return Some(Rect::from_x_y_ranges(l..=r, page.y_range()));
    }
    let cards = cards?;
    let foot = covers.iter().map(rect_of).filter(|r| in_column(*r, cards) && page.contains(r.center())).fold(cards.bottom(), |y, r| y.max(r.bottom()));
    Some(Rect::from_x_y_ranges(cards.x_range(), page.top()..=foot.min(page.bottom())))
}

/// Drops from `covers` what stands on `scene` (a page's own scene, which
/// hides the backdrop under it).
pub fn drop_under(scene: Option<Rect>, covers: &mut Vec<Cover>) {
    if let Some(scene) = scene {
        covers.retain(|c| !scene.contains(rect_of(c).center()));
    }
}

fn rect_of(c: &Cover) -> Rect {
    match *c {
        Cover::Text(r) | Cover::Surface(r) => r,
    }
}

/// `r` stands in the column `col` from side to side.
fn in_column(r: Rect, col: Rect) -> bool {
    r.left() >= col.left() - COLUMN_WHOLE && r.right() <= col.right() + COLUMN_WHOLE
}

/// The shade under a page: one even column behind its cards, their
/// headings and the gaps between, fading out at both sides and under the
/// last of them, so the backdrop stays whole beside it. (A patch under each
/// piece of text read as smudges.) As dark as text needs, and as low text
/// needs from the low zone down.
fn build_column(m: &mut Mesh, col: Rect, zone: f32, page: Rect, shown: f32) {
    const N: usize = COLUMN_STEPS;
    let mut across = [(0.0, 0.0); 2 * N];
    let mut down = [0.0; 3 + N];
    let left = column_fade(col.left() - page.left());
    let right = column_fade(page.right() - col.right());
    let foot = column_fade(COLUMN_OUT.max(page.bottom() - col.bottom()));
    for k in 0..N {
        across[N - 1 - k] = (col.left() - left[k].0, left[k].1);
        across[N + k] = (col.right() + right[k].0, right[k].1);
        down[3 + k] = col.bottom() + foot[k].0;
    }
    // The darkness of the top holds to a little over the low zone, and is
    // the low zone's from its top.
    let ease = 90.0;
    down[..3].copy_from_slice(&[page.top(), zone - ease, zone]);
    let level = |y: f32| egui::lerp(TEXT_COVER[0]..=SURFACE_COVER[1].max(TEXT_COVER[1]), egui::remap_clamp(y, zone - ease..=zone, 0.0..=1.0));
    // In order down the page, and none past its foot.
    down.sort_by(f32::total_cmp);
    let share_at = |y: f32| {
        let past = y - col.bottom();
        if past <= COLUMN_WHOLE {
            return 1.0;
        }
        foot.windows(2).find(|w| past <= w[1].0).map_or(0.0, |w| egui::remap(past, w[0].0..=w[1].0, w[0].1..=w[1].1))
    };
    let base = m.vertices.len() as u32;
    for y in down {
        let y = y.clamp(page.top(), page.bottom());
        for &(x, side) in &across {
            let a = faint_none(level(y) * share_at(y) * side * shown);
            let c = if a > 0.0 { tokens::shadow(a) } else { Color32::TRANSPARENT };
            m.colored_vertex(pos2(x.clamp(page.left(), page.right()), y), c);
        }
    }
    let wide = across.len() as u32;
    for row in 0..down.len() as u32 - 1 {
        for k in 0..wide - 1 {
            let a = base + row * wide + k;
            m.add_triangle(a, a + 1, a + wide + 1);
            m.add_triangle(a, a + wide + 1, a + wide);
        }
    }
}

fn build_cover(m: &mut Mesh, covers: &[Cover], zone: f32, page: Rect, parts: Option<(f32, f32)>, shown: f32) {
    m.vertices.clear();
    m.indices.clear();
    let col = column(covers, page, parts);
    if let Some(col) = col {
        build_column(m, col, zone, page, shown);
    }
    for c in covers {
        // What stands in the column has its shade there.
        if col.is_some_and(|col| page.contains(rect_of(c).center()) && in_column(rect_of(c), col)) {
            continue;
        }
        let (r, radius, a, fade): (Rect, f32, f32, &[(f32, f32)]) = match *c {
            Cover::Text(r) => {
                let r = r.expand2(TEXT_MARGIN);
                (r, r.height() * 0.5, cover_level(TEXT_COVER, r, zone), &COVER_FADE)
            }
            Cover::Surface(r) => (r, 12.0, cover_level(SURFACE_COVER, r, zone), &SURFACE_FADE),
        };
        // The page's own comes in as it fades in; the bar's is always there.
        let a = if page.contains(r.center()) { a * shown } else { a };
        let mut rings = [(0.0, faint_none(a)); 5];
        for (k, &(out, share)) in fade.iter().enumerate() {
            rings[k + 1] = (out, faint_none(a * share));
        }
        shaded(m, r, radius, &rings[..=fade.len()]);
    }
}

// ----------------------------------------------------------------- state ---

/// What the window tells the backdrop each frame.
#[derive(Clone, Copy, Debug)]
pub struct Inputs {
    /// The sidebar's width (the grid's middle is the page's), and the foot
    /// bar's height (the grid is brightest under it, where no page is).
    pub sidebar: f32,
    pub bar: f32,
    /// The page on show (its place in the window's order).
    pub page: usize,
    pub sky: Sky,
    /// The Play page's hero, when it was drawn this frame.
    pub hero: Option<Rect>,
    /// Whether the backdrop's lights are drawn: not under a page that has
    /// its own scene (Play's, edge to edge).
    pub lights: bool,
    /// That page's scene, when it was drawn this frame: nothing it covers
    /// needs a shade.
    pub scene: Option<Rect>,
    /// From where to where a page in parts reaches (`bench`).
    pub parts: Option<(f32, f32)>,
    /// The game starting or running.
    pub game_running: bool,
    pub reduce_motion: bool,
    /// `launcher.ini`'s `moving_background`.
    pub moving: bool,
    /// How far the page has faded in (0 to 1, as it turns): the shade
    /// under its text and round its hero come in with it.
    pub shown: f32,
}

/// One frame's input from the window, for [`Backdrop::tick`].
#[derive(Clone, Copy, Debug)]
pub struct Tick {
    pub now: f64,
    pub window: Rect,
    /// The pointer moved or a key went down this frame.
    pub touched: bool,
    pub pointer: Option<Pos2>,
    pub focused: bool,
    pub minimized: bool,
}

/// The layers, back to front.
pub const LAYERS: usize = 7;

/// Which layers are the backdrop's lights (the sky, the city, the floor and
/// the near things), put out while the game runs; the field, the hero's
/// shade and the cover under the text stay.
pub const LIGHT_LAYERS: [bool; LAYERS] = [false, true, true, true, true, false, false];

/// The places kept for the backdrop's layers at the very start of the
/// frame, under everything; filled once the page is drawn.
pub struct Slots([ShapeIdx; LAYERS]);

impl Slots {
    pub fn reserve(p: &Painter) -> Self {
        Slots(std::array::from_fn(|_| p.add(Shape::Noop)))
    }
}

/// The backdrop across frames: its things, its meshes (each built again
/// only when what it shows changed), its clock, springs and pose.
pub struct Backdrop {
    things: Things,
    circle: [Vec2; AROUND],
    /// The field, the sky, the far city, the floor, the near things, the
    /// hero's shade and the cover under the text.
    meshes: [Arc<Mesh>; LAYERS],
    cover_for: Vec<Cover>,
    cover_window: Rect,
    cover_shown: f32,
    cover_parts: Option<(f32, f32)>,
    base_for: Option<(Rect, [Color32; SKY_STOPS], [Color32; 2])>,
    view_for: Option<View>,
    halo_for: Option<(Option<Rect>, f32)>,
    field_for: Option<(Sky, Color32)>,
    field: Field,
    clock: f32,
    last: Option<f64>,
    touched_at: f64,
    springs: [Spring; KINDS],
    target: [f32; 2],
    page: Option<usize>,
    /// Whether the window was in front last frame: coming back wakes it.
    focused: bool,
    turn: Turn,
    pace: Pace,
    asleep: bool,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            things: things(),
            circle: ring(),
            meshes: std::array::from_fn(|_| Arc::new(Mesh::default())),
            cover_for: Vec::with_capacity(COVERS),
            cover_window: Rect::NOTHING,
            cover_shown: 1.0,
            cover_parts: None,
            base_for: None,
            view_for: None,
            halo_for: None,
            field_for: None,
            field: field(Sky::default(), accent()),
            clock: 0.0,
            last: None,
            touched_at: 0.0,
            springs: [Spring::default(); KINDS],
            target: [0.0, 0.0],
            page: None,
            focused: false,
            turn: Turn::default(),
            pace: Pace::Still,
            asleep: false,
        }
    }
}

impl Backdrop {
    /// One frame's clockwork: the pace, then (while it may move) the
    /// clock, the springs after the pointer and the page's turn. Gives the
    /// pace. A touch, a page picked or the window back in front wakes it.
    pub fn tick(&mut self, t: Tick, inputs: &Inputs) -> Pace {
        let dt = self.last.map_or(0.0, |last| (t.now - last) as f32);
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.last = Some(t.now);
        let page_picked = self.page.is_some_and(|p| p != inputs.page);
        let back_in_front = t.focused && !self.focused;
        self.focused = t.focused;
        if t.touched || page_picked || back_in_front || self.touched_at > t.now {
            self.touched_at = t.now;
        }
        let pace = pace(Watch {
            focused: t.focused,
            minimized: t.minimized,
            // Its lights out (a page with its own scene) stand it still too.
            game_running: inputs.game_running || !inputs.lights,
            reduce_motion: inputs.reduce_motion,
            moving: inputs.moving,
            idle: (t.now - self.touched_at) as f32,
        });
        self.pace = pace;
        let moving = pace != Pace::Still;
        // A page picked: the blooms move to its pose, gliding while the
        // backdrop moves, at once when it is still.
        if self.page != Some(inputs.page) {
            let to = pose(inputs.page);
            let from = if moving && self.page.is_some() { self.turn.at(t.now) } else { to };
            self.turn = Turn { from, to, since: t.now };
            self.page = Some(inputs.page);
        }
        if !moving {
            self.turn.from = self.turn.to;
            return pace;
        }
        self.clock += dt;
        if let Some(p) = t.pointer {
            let c = t.window.center();
            self.target = scene::pull((p.x, p.y), (c.x, c.y), (t.window.width() * 0.5, t.window.height() * 0.5));
        }
        for (k, s) in self.springs.iter_mut().enumerate() {
            s.step(self.target, dt, RATE[k]);
        }
        pace
    }

    /// Builds what changed for `window` under `sky` (with the hero's shade
    /// round `hero` and the cover under `covers`), keeping the buffers.
    /// Gives whether anything was built.
    pub fn build(&mut self, window: Rect, now: f64, inputs: &Inputs, covers: &[Cover]) -> bool {
        // While the game runs, or under a page with its own scene, only
        // the field, the hero's shade and the cover are drawn: the lights
        // are neither built nor drawn.
        self.asleep = inputs.game_running || !inputs.lights;
        let accent = accent();
        if self.field_for != Some((inputs.sky, accent)) {
            self.field = field(inputs.sky, accent);
            self.field_for = Some((inputs.sky, accent));
        }
        let mut built = false;
        let key = (window, self.field.sky, self.field.ground);
        if self.base_for != Some(key) {
            build_base(Arc::make_mut(&mut self.meshes[0]), window, &self.field);
            self.base_for = Some(key);
            built = true;
        }
        let view = View {
            window,
            sidebar: inputs.sidebar,
            bar: inputs.bar,
            clock: self.clock,
            shift: std::array::from_fn(|k| self.springs[k].shift(k)),
            pose: self.turn.at(now),
            field: self.field,
        };
        if !self.asleep && self.view_for != Some(view) {
            let [_, sky, city, floor, near, _, _] = &mut self.meshes;
            build_sky(Arc::make_mut(sky), &self.circle, &self.things, &view);
            build_city(Arc::make_mut(city), &self.circle, &self.things, &view);
            build_floor(Arc::make_mut(floor), &self.circle, &view);
            build_near(Arc::make_mut(near), &self.circle, &self.things, &view);
            self.view_for = Some(view);
            built = true;
        }
        let shown = inputs.shown.clamp(0.0, 1.0);
        if self.halo_for != Some((inputs.hero, shown)) {
            build_halo(Arc::make_mut(&mut self.meshes[5]), inputs.hero, shown);
            self.halo_for = Some((inputs.hero, shown));
            built = true;
        }
        if self.cover_for != covers || self.cover_window != window || self.cover_shown != shown || self.cover_parts != inputs.parts {
            let page = Rect::from_min_max(pos2(window.left() + inputs.sidebar, window.top()), pos2(window.right(), window.bottom() - inputs.bar));
            build_cover(Arc::make_mut(&mut self.meshes[6]), covers, low_zone(window), page, inputs.parts, shown);
            self.cover_window = window;
            self.cover_shown = shown;
            self.cover_parts = inputs.parts;
            self.cover_for.clear();
            self.cover_for.extend_from_slice(covers);
            built = true;
        }
        built
    }

    /// Layer `i` as it is drawn this frame: none when it is empty, or
    /// while the game runs when it is one of the lights.
    pub fn shown(&self, i: usize) -> Option<&Arc<Mesh>> {
        let mesh = self.meshes.get(i)?;
        (!mesh.is_empty() && !(self.asleep && LIGHT_LAYERS[i])).then_some(mesh)
    }
}

thread_local! {
    /// The window's backdrop (one window, drawn on one thread).
    static BACKDROP: RefCell<Option<Backdrop>> = const { RefCell::new(None) };
    /// This frame's text and surfaces, kept from frame to frame.
    static COVERED: RefCell<Vec<Cover>> = RefCell::new(Vec::with_capacity(COVERS));
}

/// Whether this frame's input touched the window: the pointer moved, a key
/// went down, a click or a turn of the wheel.
fn touched(i: &egui::InputState) -> bool {
    i.events.iter().any(|e| {
        matches!(
            e,
            egui::Event::PointerMoved(_)
                | egui::Event::MouseMoved(_)
                | egui::Event::Key { pressed: true, .. }
                | egui::Event::Text(_)
                | egui::Event::PointerButton { .. }
                | egui::Event::MouseWheel { .. }
        )
    })
}

/// What the last frame's backdrop took (the preview's frame lines).
#[cfg(feature = "preview")]
pub static DRAW_MICROS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The backdrop, painted into `slots`, once a frame after the page: moved
/// if it may, built where it changed, and the next frame asked for at its
/// pace (none when it is still).
pub fn paint(ctx: &egui::Context, p: &Painter, slots: &Slots, inputs: Inputs) {
    #[cfg(feature = "preview")]
    let started = std::time::Instant::now();
    let tick = ctx.input(|i| Tick {
        now: i.time,
        window: i.viewport_rect(),
        touched: touched(i),
        pointer: i.pointer.latest_pos(),
        focused: i.focused,
        minimized: i.viewport().minimized.unwrap_or(false),
    });
    let panel = vec2(tick.window.width() - inputs.sidebar - 0.5, tick.window.height() - 0.5);
    let (pace, _built) = BACKDROP.with_borrow_mut(|b| {
        let b = b.get_or_insert_with(Backdrop::default);
        let pace = b.tick(tick, &inputs);
        let built = COVERED.with_borrow_mut(|out| {
            ctx.graphics(|g| match g.get(p.layer_id()) {
                Some(list) => covers(list.all_entries().map(|c| (&c.clip_rect, &c.shape)), panel, out),
                None => out.clear(),
            });
            drop_under(inputs.scene, out);
            b.build(tick.window, tick.now, &inputs, out)
        });
        for (i, slot) in slots.0.iter().enumerate() {
            p.set(*slot, b.shown(i).map_or(Shape::Noop, |mesh| Shape::Mesh(Arc::clone(mesh))));
        }
        (pace, built)
    });
    if let Some(after) = pace.next_frame() {
        ctx.request_repaint_after(after);
    }
    #[cfg(feature = "preview")]
    {
        let took = started.elapsed().as_micros() as u64;
        DRAW_MICROS.store(took, std::sync::atomic::Ordering::Relaxed);
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ON.get_or_init(|| std::env::var_os("LARPCITY_PREVIEW_FRAMES").is_some()) {
            let what = if _built { " built" } else { "" };
            eprintln!("backdrop {:.3} ms {pace:?}{what}", took as f64 / 1000.0);
        }
    }
}

/// The foot bar's glass over the backdrop: its fill as it was, some of the
/// backdrop (the grid's near end) let through.
pub const BAR_SHOWS: f32 = 0.4;

/// `fill` letting `shows` of what is under it through.
pub fn glass(fill: Color32, shows: f32) -> Color32 {
    fill.gamma_multiply(1.0 - shows.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests;
