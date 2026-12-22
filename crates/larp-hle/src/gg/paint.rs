//! The GG menus' picture: a [`Model`] (what a menu shows at one moment of
//! its animation, plain data) painted into straight RGBA pixels for the
//! overlay (`larp_gpu::overlay::show_gg`).
//!
//! The look is the launcher's: near black, one accent, hairlines between
//! rows, section names in spaced capitals, quiet grey for what matters
//! less. The panel is a column as tall as the output, docked to a side of
//! it, so the game stays in view beside it. Where everything sits is
//! [`Layout`]'s to say, for the painting and for anything that points at
//! the panel alike.
//!
//! Shapes are drawn here, by their signed distance, smoothed over a pixel;
//! letters come from a [`Glyphs`] as coverage masks (GDI on Windows,
//! `super::gdi`), so text is blended like any shape. The pixels are kept
//! premultiplied in f32 while drawing and made straight 8-bit at the end.
//!
//! Every measure is in reference pixels (a 1080-line output at 100 %) times
//! the layout's `k`.

#![allow(clippy::too_many_arguments)] // drawing calls name their box, ink and alpha

use std::collections::HashMap;

pub(super) type Rgb = (u8, u8, u8);

/// The panel's margin: from its sides to its text.
const M: f32 = 24.0;
/// The header: the menu's name and the live figures.
const HEADER_H: f32 = 56.0;
/// A line of page names, the room above and below the lines, and the gap
/// between two names.
const TAB_LINE: f32 = 26.0;
const TAB_PAD: f32 = 8.0;
const TAB_GAP: f32 = 18.0;
/// At most this many lines of page names, and names.
const MAX_TAB_LINES: usize = 4;
pub(super) const MAX_TABS: usize = 24;
/// The page's name and count.
const TITLE_H: f32 = 60.0;
/// The Home page's card, above its list, and the gap under it.
const CARD_H: f32 = 84.0;
const CARD_GAP: f32 = 8.0;
/// From one row of the list to the next (a hairline closes each).
const ROW_STEP: f32 = 42.0;
/// The description of the chosen row, and the key hints under it.
const ABOUT_H: f32 = 136.0;
const FOOTER_H: f32 = 44.0;
/// The panel's width: this share of the output's, within these bounds.
const WIDTH_SHARE: f32 = 0.28;
const MIN_W: f32 = 440.0;
const MAX_W: f32 = 640.0;
/// The panel is never shorter than this (the scale gives way first).
const MIN_H: f32 = 640.0;
/// The room around the notices shown while the menu is closed.
const TOAST_PAD: f32 = 8.0;

/// The launcher's palette (`apps/launcher/src/palette.rs`).
const BG: Rgb = (0x0E, 0x0D, 0x0C);
const PANEL: Rgb = (0x16, 0x15, 0x13);
const RAISED: Rgb = (0x1F, 0x1D, 0x1A);
const HAIRLINE: Rgb = (0x2A, 0x27, 0x24);
const EDGE: Rgb = (0x3B, 0x37, 0x32);
const EDGE_HI: Rgb = (0x5C, 0x56, 0x4E);
pub(super) const TEXT: Rgb = (0xED, 0xE8, 0xE0);
pub(super) const SOFT: Rgb = (0xC9, 0xC3, 0xB9);
pub(super) const WEAK: Rgb = (0xA3, 0x9D, 0x93);
pub(super) const FAINT: Rgb = (0x6E, 0x69, 0x60);
/// The launcher's one accent (its Play button).
pub(super) const AMBER: Rgb = (0xF5, 0xA5, 0x24);
pub(super) const GOOD: Rgb = (0x5B, 0xD1, 0x8B);
pub(super) const WARN: Rgb = AMBER;
pub(super) const BAD: Rgb = (0xFF, 0x5D, 0x5D);

/// A box in reference pixels from the panel's top left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn mid(&self) -> f32 {
        (self.y0 + self.y1) / 2.0
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    /// Whether `inner` lies in this box.
    #[cfg(test)]
    fn holds(&self, inner: &Rect) -> bool {
        inner.x0 >= self.x0 && inner.x1 <= self.x1 && inner.y0 >= self.y0 && inner.y1 <= self.y1
    }
}

/// Where the panel's parts sit for an output: the one place that says so,
/// for the painting and for anything that points at the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    /// The picture's pixels to one reference pixel.
    pub k: f32,
    /// The picture's size: the panel's width, the output's height.
    pub pw: u32,
    pub ph: u32,
    /// How many lines the page names take.
    pub tab_lines: usize,
    /// Whether the Home page's card stands above the list.
    pub card: bool,
}

impl Layout {
    /// The panel for the output `out` (width in the high half, height in
    /// the low; 0 while unknown) at the size preference's `scale`: as tall
    /// as the output, about 28 % of its width.
    pub fn fit(out: u64, scale: f32) -> Layout {
        let (ow, oh) = if out == 0 {
            (1920.0, 1080.0)
        } else {
            (((out >> 32) as f32).max(1.0), ((out & 0xFFFF_FFFF) as f32).max(1.0))
        };
        // At most 1.6: a 4K panel at 2x is four times the pixels for no gain.
        let mut k = (oh / 1080.0 * scale).clamp(0.4, 1.6);
        // Room for the header, a few rows, the description and the footer.
        k = k.min(oh / MIN_H);
        // Never more than 60 % of a narrow output.
        k = k.min(ow * 0.6 / MIN_W);
        // Down to a 64th, so no cap above is passed by the rounding.
        let k = ((k * 64.0).floor() / 64.0).max(1.0 / 64.0);
        let w = (ow * WIDTH_SHARE / k).clamp(MIN_W, MAX_W);
        Layout {
            k,
            pw: ((w * k).round() as u32).clamp(1, ow as u32),
            ph: oh as u32,
            tab_lines: 1,
            card: false,
        }
    }

    /// The same panel with its page names on `tab_lines` lines and the card or none.
    pub fn with(mut self, tab_lines: usize, card: bool) -> Layout {
        self.tab_lines = tab_lines.clamp(1, MAX_TAB_LINES);
        self.card = card;
        self
    }

    /// The panel's width and height in reference pixels.
    pub fn w(&self) -> f32 {
        self.pw as f32 / self.k
    }

    pub fn h(&self) -> f32 {
        self.ph as f32 / self.k
    }

    #[cfg(test)]
    fn panel(&self) -> Rect {
        Rect { x0: 0.0, y0: 0.0, x1: self.w(), y1: self.h() }
    }

    /// The menu's name and the live figures.
    pub fn header(&self) -> Rect {
        Rect { x0: 0.0, y0: 0.0, x1: self.w(), y1: HEADER_H }
    }

    /// The page names' lines.
    pub fn tabs(&self) -> Rect {
        let y0 = HEADER_H + TAB_PAD;
        Rect { x0: M, y0, x1: self.w() - M, y1: y0 + self.tab_lines as f32 * TAB_LINE }
    }

    /// The page's name and its count.
    pub fn title(&self) -> Rect {
        let y0 = self.tabs().y1 + TAB_PAD;
        Rect { x0: M, y0, x1: self.w() - M, y1: y0 + TITLE_H }
    }

    /// The Home page's card.
    pub fn card(&self) -> Option<Rect> {
        let y0 = self.title().y1 + CARD_GAP;
        self.card.then(|| Rect { x0: M, y0, x1: self.w() - M, y1: y0 + CARD_H })
    }

    /// The list's room, from side to side of the panel.
    pub fn list(&self) -> Rect {
        let y0 = self.card().map_or(self.title().y1, |c| c.y1 + CARD_GAP);
        Rect { x0: 0.0, y0, x1: self.w(), y1: self.about().y0.max(y0 + ROW_STEP) }
    }

    /// How many whole rows the list shows at once.
    pub fn visible_rows(&self) -> usize {
        let l = self.list();
        ((l.y1 - l.y0) / ROW_STEP).floor().max(1.0) as usize
    }

    /// Row `i`'s box with the list scrolled to `scroll` (both in rows; a
    /// fraction is a row on its way).
    pub fn row(&self, i: f32, scroll: f32) -> Rect {
        let l = self.list();
        let y0 = l.y0 + (i - scroll) * ROW_STEP;
        Rect { x0: l.x0, y0, x1: l.x1, y1: y0 + ROW_STEP }
    }

    /// The row of `count` under the point `(x, y)` with the list scrolled to `scroll`.
    pub fn row_at(&self, x: f32, y: f32, scroll: f32, count: usize) -> Option<usize> {
        let l = self.list();
        let shown = Rect { y1: l.y0 + self.visible_rows() as f32 * ROW_STEP, ..l };
        if !shown.contains(x, y) {
            return None;
        }
        let i = ((y - l.y0) / ROW_STEP + scroll).floor();
        (i >= 0.0 && (i as usize) < count).then_some(i as usize)
    }

    /// The description of the chosen row.
    pub fn about(&self) -> Rect {
        let y1 = self.h() - FOOTER_H;
        Rect { x0: M, y0: y1 - ABOUT_H, x1: self.w() - M, y1 }
    }

    /// The key hints.
    pub fn footer(&self) -> Rect {
        Rect { x0: 0.0, y0: self.h() - FOOTER_H, x1: self.w(), y1: self.h() }
    }

    /// The page names' boxes for their `widths` (reference pixels), set one
    /// after the other and onto a new line when one does not fit: the boxes
    /// in `to`, and how many lines they take. Names past the last line stay
    /// on it, cut at the panel's margin.
    pub fn flow_tabs(&self, widths: &[f32], to: &mut [Rect; MAX_TABS]) -> usize {
        let (left, right) = (M, self.w() - M);
        let top = HEADER_H + TAB_PAD;
        let (mut x, mut line) = (left, 0usize);
        for (w, r) in widths.iter().zip(to.iter_mut()) {
            let w = w.min(right - left);
            if x > left && x + w > right && line + 1 < MAX_TAB_LINES {
                x = left;
                line += 1;
            }
            let y0 = top + line as f32 * TAB_LINE;
            *r = Rect { x0: x.min(right), y0, x1: (x + w).min(right), y1: y0 + TAB_LINE };
            x += w + TAB_GAP;
        }
        line + 1
    }

    /// The page name of `rects` under the point `(x, y)`.
    pub fn tab_at(rects: &[Rect], x: f32, y: f32) -> Option<usize> {
        rects.iter().position(|r| r.contains(x, y))
    }
}

/// The layout `fit` with its page names (`labels`) measured and set in
/// lines, and the card or none.
pub(super) fn layout_for<'a, G: Glyphs>(
    fit: Layout,
    labels: impl Iterator<Item = &'a str>,
    card: bool,
    g: &mut Cached<G>,
) -> Layout {
    let mut rects = [Rect::default(); MAX_TABS];
    let lines = tab_rects(&fit, labels, g, &mut rects).1;
    fit.with(lines, card)
}

/// The page names' boxes: how many there are and the lines they take.
pub(super) fn tab_rects<'a, G: Glyphs>(
    lay: &Layout,
    labels: impl Iterator<Item = &'a str>,
    g: &mut Cached<G>,
    to: &mut [Rect; MAX_TABS],
) -> (usize, usize) {
    let f = font(Face::Title, TAB_PX, lay.k);
    let mut widths = [0.0f32; MAX_TABS];
    let mut n = 0;
    for l in labels.take(MAX_TABS) {
        widths[n] = g.caps_width(l, f) / lay.k;
        n += 1;
    }
    (n, lay.flow_tabs(&widths[..n], to))
}

/// The page names' size.
const TAB_PX: f32 = 11.0;

/// Which menu a picture is of: the GG Engine's (F11) or the GG Mod menu's
/// (F9). One look, each its own name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Theme {
    #[default]
    Engine,
    Mod,
}

impl Theme {
    /// The name after "GG".
    fn name(self) -> &'static str {
        match self {
            Theme::Engine => "ENGINE",
            Theme::Mod => "MOD",
        }
    }
}

/// A typeface the menu uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Face {
    /// The wordmark, spaced capitals and figures (the launcher's display face, semibold).
    Title,
    /// The page's name (the same face, light).
    Display,
    Body,
    Semi,
    /// The icon font (stars, checks).
    Icon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Font {
    pub face: Face,
    pub px: u32,
}

/// Letters as coverage: one byte for each pixel of the text's box.
pub(super) struct Mask {
    pub w: usize,
    pub h: usize,
    /// The columns before the pen (room for antialiasing and overhang).
    pub left: usize,
    /// From the box's top to the visual middle of the letters.
    pub center: f32,
    pub cov: Vec<u8>,
    /// How dark an edge is drawn under light letters, pixel by pixel (the size of `cov`);
    /// empty for none (the menus' own faces, or the text's shadow off).
    pub halo: Vec<u8>,
}

/// Where letters come from.
pub(super) trait Glyphs {
    /// How wide `text` is.
    fn width(&mut self, text: &str, font: Font) -> f32;
    /// `text`'s coverage, the pen `left` columns into its box.
    fn mask(&mut self, text: &str, font: Font) -> Option<Mask>;
    /// Whether the icon font is there (else a letter stands for each icon).
    fn icons(&mut self) -> bool;
}

/// Masks drawn once and kept (the menu paints the same words frame after frame).
pub(super) struct Cached<G> {
    pub glyphs: G,
    masks: HashMap<(String, Font), std::rc::Rc<Mask>>,
    widths: HashMap<(String, Font), f32>,
    /// The text's look the masks were made for ([`look_now`]).
    look: (u64, bool),
}

/// What changes every letter's look: the choice of V2's text (font, size, digits, shadow, and
/// the weight and the shadow's strength) and the language's direction.
pub(super) fn look_now() -> (u64, bool) {
    (
        larp_gpu::overlay::text::changes().wrapping_add(larp_core::uifont::more_changes()),
        larp_core::i18n::is_rtl(),
    )
}

impl<G: Glyphs> Cached<G> {
    pub fn new(glyphs: G) -> Self {
        Cached {
            glyphs,
            masks: HashMap::new(),
            widths: HashMap::new(),
            look: look_now(),
        }
    }

    /// Forgets what was made for another look of the text.
    fn renew(&mut self) {
        let now = look_now();
        if now != self.look {
            self.look = now;
            self.masks.clear();
            self.widths.clear();
        }
    }

    fn width(&mut self, text: &str, font: Font) -> f32 {
        self.renew();
        if self.widths.len() > 4096 {
            self.widths.clear();
        }
        if let Some(&w) = self.widths.get(&(text.to_owned(), font)) {
            return w;
        }
        let w = self.glyphs.width(text, font);
        self.widths.insert((text.to_owned(), font), w);
        w
    }

    fn mask(&mut self, text: &str, font: Font) -> Option<std::rc::Rc<Mask>> {
        self.renew();
        if self.masks.len() > 1024 {
            self.masks.clear();
        }
        let key = (text.to_owned(), font);
        if let Some(m) = self.masks.get(&key) {
            return Some(m.clone());
        }
        let m = std::rc::Rc::new(self.glyphs.mask(text, font)?);
        self.masks.insert(key, m.clone());
        Some(m)
    }

    /// How wide `text` is in spaced capitals ([`Cached::caps_mask`]).
    fn caps_width(&mut self, text: &str, font: Font) -> f32 {
        self.renew();
        let key = (caps_key(text), font);
        if let Some(&w) = self.widths.get(&key) {
            return w;
        }
        self.caps_made(key).0
    }

    /// `text` in spaced capitals, as the launcher writes its section and
    /// page names: made once from its letters and kept like any mask.
    fn caps_mask(&mut self, text: &str, font: Font) -> Option<std::rc::Rc<Mask>> {
        self.renew();
        let key = (caps_key(text), font);
        if let Some(m) = self.masks.get(&key) {
            return Some(m.clone());
        }
        if self.widths.contains_key(&key) {
            // Made before, and there was nothing to see.
            return None;
        }
        self.caps_made(key).1
    }

    /// Makes and keeps the spaced capitals of `key` (as [`caps_key`] wrote it).
    fn caps_made(&mut self, key: (String, Font)) -> (f32, Option<std::rc::Rc<Mask>>) {
        if self.widths.len() > 4096 {
            self.widths.clear();
        }
        if self.masks.len() > 1024 {
            self.masks.clear();
        }
        let (width, mask) = spaced_capitals(&mut self.glyphs, &key.0[1..], key.1);
        let mask = mask.map(std::rc::Rc::new);
        self.widths.insert(key.clone(), width);
        if let Some(m) = &mask {
            self.masks.insert(key, m.clone());
        }
        (width, mask)
    }
}

/// The name spaced capitals are kept under: no text begins like it.
fn caps_key(text: &str) -> String {
    let mut key = String::with_capacity(text.len() + 1);
    key.push('\u{1}');
    key.push_str(text);
    key
}

/// Whether `text` can be set letter by letter (else its script joins or
/// reorders its letters, and it is written whole).
fn spaceable(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii() || matches!(c, '…' | '—' | '·' | '×'))
}

/// `text` in capitals with the launcher's letter spacing (0.11 of the
/// size): its width and its coverage.
fn spaced_capitals<G: Glyphs>(glyphs: &mut G, text: &str, font: Font) -> (f32, Option<Mask>) {
    if !spaceable(text) {
        let upper = text.to_uppercase();
        return (glyphs.width(&upper, font), glyphs.mask(&upper, font));
    }
    let track = (font.px as f32 * 0.11).max(0.8);
    let mut letters: Vec<(f32, Mask)> = Vec::new();
    let (mut pen, mut above) = (0.0f32, 0.0f32);
    let mut buf = [0u8; 4];
    for c in text.chars() {
        let letter: &str = c.to_ascii_uppercase().encode_utf8(&mut buf);
        if c != ' '
            && let Some(m) = glyphs.mask(letter, font)
        {
            above = above.max(m.center);
            letters.push((pen, m));
        }
        pen += glyphs.width(letter, font) + track;
    }
    let width = (pen - track).max(0.0);
    if letters.is_empty() {
        return (width, None);
    }
    let above = above.ceil();
    let top = |m: &Mask| (above - m.center).round().max(0.0) as usize;
    let left = letters.iter().map(|(_, m)| m.left).max().unwrap_or(0);
    let at = |x: f32, m: &Mask| x.round() as usize + left - m.left;
    let w = letters.iter().map(|(x, m)| at(*x, m) + m.w).max().unwrap_or(0);
    let h = letters.iter().map(|(_, m)| top(m) + m.h).max().unwrap_or(0);
    let mut cov = vec![0u8; w * h];
    for (x, m) in &letters {
        let (ox, oy) = (at(*x, m), top(m));
        for my in 0..m.h {
            for mx in 0..m.w {
                let to = &mut cov[(oy + my) * w + ox + mx];
                *to = (*to).max(m.cov[my * m.w + mx]);
            }
        }
    }
    (width, Some(Mask { w, h, left, center: above, cov, halo: Vec::new() }))
}

/// A fill: one colour (the look has no gradients).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ink {
    Solid(Rgb),
}

impl Ink {
    fn at(self, _x: f32, _y: f32) -> [f32; 3] {
        let Ink::Solid(c) = self;
        lin(c)
    }

    /// Whether letters in it are light enough to want a dark edge (as the F10 menu decides).
    fn light(self) -> bool {
        let Ink::Solid((r, g, b)) = self;
        u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1000
    }
}

fn lin((r, g, b): Rgb) -> [f32; 3] {
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    ]
}

pub(super) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |a: u8, b: u8| {
        (f32::from(a) + (f32::from(b) - f32::from(a)) * t.clamp(0.0, 1.0)).round() as u8
    };
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Premultiplied pixels being drawn, and the rectangle drawing is kept to.
#[derive(Clone)]
pub(super) struct Px {
    pub w: i32,
    pub h: i32,
    pub px: Vec<[f32; 4]>,
    clip: (i32, i32, i32, i32),
    /// From the leftmost to past the rightmost column letters were put at,
    /// cut or not (the tests see that no text leaves its room).
    #[cfg(test)]
    lettered: Option<(i32, i32)>,
}

impl Px {
    pub fn new(w: u32, h: u32) -> Px {
        let (w, h) = (w.max(1) as i32, h.max(1) as i32);
        Px {
            w,
            h,
            px: vec![[0.0; 4]; (w * h) as usize],
            clip: (0, 0, w, h),
            #[cfg(test)]
            lettered: None,
        }
    }

    fn clip_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.clip = (
            (x0.floor() as i32).max(0),
            (y0.floor() as i32).max(0),
            (x1.ceil() as i32).min(self.w),
            (y1.ceil() as i32).min(self.h),
        );
    }

    fn unclip(&mut self) {
        self.clip = (0, 0, self.w, self.h);
    }

    /// Every pixel of the box `c` at `a`, whatever was there.
    fn set(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgb, a: f32) {
        let [r, g, b] = lin(c);
        let a = a.clamp(0.0, 1.0);
        for y in y0.max(0)..y1.min(self.h) {
            let row = (y * self.w) as usize;
            self.px[row + x0.max(0) as usize..row + x1.min(self.w).max(x0.max(0)) as usize]
                .fill([r * a, g * a, b * a, a]);
        }
    }

    /// `c` over pixel `(x, y)` by `a`.
    #[inline]
    fn put(&mut self, x: i32, y: i32, c: [f32; 3], a: f32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        if x < cx0 || y < cy0 || x >= cx1 || y >= cy1 || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let p = &mut self.px[(y * self.w + x) as usize];
        let keep = 1.0 - a;
        p[0] = c[0] * a + p[0] * keep;
        p[1] = c[1] * a + p[1] * keep;
        p[2] = c[2] * a + p[2] * keep;
        p[3] = a + p[3] * keep;
    }

    /// A shape by its signed distance (negative inside) over its box, smoothed over a pixel.
    fn shape(
        &mut self,
        (x0, y0, x1, y1): (f32, f32, f32, f32),
        ink: Ink,
        a: f32,
        d: impl Fn(f32, f32) -> f32,
    ) {
        if a <= 0.0 {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        for y in (y0.floor() as i32 - 1).max(cy0)..(y1.ceil() as i32 + 1).min(cy1) {
            for x in (x0.floor() as i32 - 1).max(cx0)..(x1.ceil() as i32 + 1).min(cx1) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let cover = (0.5 - d(fx, fy)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.put(x, y, ink.at(fx, fy), a * cover);
                }
            }
        }
    }

    /// A rounded rectangle.
    pub fn rrect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, ink: Ink, a: f32) {
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let (cx, cy, hx, hy) = (
            (x0 + x1) / 2.0,
            (y0 + y1) / 2.0,
            (x1 - x0) / 2.0 - r,
            (y1 - y0) / 2.0 - r,
        );
        self.shape((x0, y0, x1, y1), ink, a, |px, py| {
            rrect_d(px - cx, py - cy, hx, hy, r)
        });
    }

    /// A rounded rectangle's outline `t` thick, inside its edge.
    pub fn rrect_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        r: f32,
        t: f32,
        ink: Ink,
        a: f32,
    ) {
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let (cx, cy, hx, hy) = (
            (x0 + x1) / 2.0,
            (y0 + y1) / 2.0,
            (x1 - x0) / 2.0 - r,
            (y1 - y0) / 2.0 - r,
        );
        self.shape((x0, y0, x1, y1), ink, a, |px, py| {
            let d = rrect_d(px - cx, py - cy, hx, hy, r);
            d.max(-d - t)
        });
    }

    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, ink: Ink, a: f32) {
        self.shape((cx - r, cy - r, cx + r, cy + r), ink, a, |px, py| {
            ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r
        });
    }

    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, ink: Ink, a: f32) {
        self.shape(
            (cx - r - t, cy - r - t, cx + r + t, cy + r + t),
            ink,
            a,
            |px, py| (((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r).abs() - t / 2.0,
        );
    }

    pub fn line(&mut self, (ax, ay): (f32, f32), (bx, by): (f32, f32), t: f32, ink: Ink, a: f32) {
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let r = t / 2.0;
        let b = (
            ax.min(bx) - r,
            ay.min(by) - r,
            ax.max(bx) + r,
            ay.max(by) + r,
        );
        self.shape(b, ink, a, |px, py| {
            let s = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
            ((px - ax - s * dx).powi(2) + (py - ay - s * dy).powi(2)).sqrt() - r
        });
    }

    /// A chevron pointing left or right, its middle at `(x, y)`, `h` high.
    pub fn chevron(&mut self, x: f32, y: f32, h: f32, right: bool, ink: Ink, a: f32) {
        let w = h * 0.5 * if right { 1.0 } else { -1.0 };
        let t = (h * 0.16).max(1.3);
        self.line((x - w / 2.0, y - h / 2.0), (x + w / 2.0, y), t, ink, a);
        self.line((x + w / 2.0, y), (x - w / 2.0, y + h / 2.0), t, ink, a);
    }

    /// Letters with their left edge at `x` and their middle at `mid`.
    pub fn text<G: Glyphs>(
        &mut self,
        g: &mut Cached<G>,
        x: f32,
        mid: f32,
        text: &str,
        font: Font,
        ink: Ink,
        a: f32,
    ) {
        if text.is_empty() || a <= 0.0 {
            return;
        }
        let Some(m) = g.mask(text, font) else { return };
        self.stamp(&m, x, mid, ink, a);
    }

    /// `text` in spaced capitals, its left edge at `x` and its middle at `mid`.
    pub fn caps<G: Glyphs>(
        &mut self,
        g: &mut Cached<G>,
        x: f32,
        mid: f32,
        text: &str,
        font: Font,
        ink: Ink,
        a: f32,
    ) {
        if text.is_empty() || a <= 0.0 {
            return;
        }
        let Some(m) = g.caps_mask(text, font) else { return };
        self.stamp(&m, x, mid, ink, a);
    }

    /// Letters' coverage `m` with its left edge at `x` and its middle at `mid`.
    fn stamp(&mut self, m: &Mask, x: f32, mid: f32, ink: Ink, a: f32) {
        let (ox, oy) = (x.round() as i32 - m.left as i32, (mid - m.center).round() as i32);
        #[cfg(test)]
        if oy < self.clip.3 && oy + m.h as i32 > self.clip.1 {
            let (l, r) = self.lettered.unwrap_or((i32::MAX, i32::MIN));
            self.lettered = Some((l.min(ox), r.max(ox + m.w as i32)));
        }
        // Light letters' dark edge first, under them.
        if m.halo.len() == m.cov.len() && ink.light() {
            let dark = lin((0x14, 0x00, 0x20));
            for (i, &e) in m.halo.iter().enumerate() {
                if e > 0 {
                    let (px, py) = (ox + (i % m.w) as i32, oy + (i / m.w) as i32);
                    self.put(px, py, dark, a * f32::from(e) / 255.0);
                }
            }
        }
        for my in 0..m.h {
            for mx in 0..m.w {
                let c = m.cov[my * m.w + mx];
                if c == 0 {
                    continue;
                }
                let (px, py) = (ox + mx as i32, oy + my as i32);
                self.put(
                    px,
                    py,
                    ink.at(px as f32 + 0.5, py as f32 + 0.5),
                    a * f32::from(c) / 255.0,
                );
            }
        }
    }

    pub fn text_right<G: Glyphs>(
        &mut self,
        g: &mut Cached<G>,
        right: f32,
        mid: f32,
        text: &str,
        font: Font,
        ink: Ink,
        a: f32,
    ) {
        let w = g.width(text, font);
        self.text(g, right - w, mid, text, font, ink, a);
    }

    pub fn text_center<G: Glyphs>(
        &mut self,
        g: &mut Cached<G>,
        cx: f32,
        mid: f32,
        text: &str,
        font: Font,
        ink: Ink,
        a: f32,
    ) {
        let w = g.width(text, font);
        self.text(g, cx - w / 2.0, mid, text, font, ink, a);
    }

    /// The picture as straight RGBA, every pixel's alpha times `fade`.
    pub fn finish(&self, fade: f32) -> Vec<[u8; 4]> {
        let fade = fade.clamp(0.0, 1.0);
        self.px
            .iter()
            .map(|p| {
                let a = p[3] * fade;
                if a <= 1.0 / 512.0 {
                    return [0, 0, 0, 0];
                }
                let un = |c: f32| ((c / p[3]).clamp(0.0, 1.0) * 255.0).round() as u8;
                [
                    un(p[0]),
                    un(p[1]),
                    un(p[2]),
                    (a.min(1.0) * 255.0).round() as u8,
                ]
            })
            .collect()
    }
}

/// A rounded rectangle's signed distance, from its middle, `hx`/`hy` the half size less `r`.
fn rrect_d(px: f32, py: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let (qx, qy) = (px.abs() - hx, py.abs() - hy);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// `text` cut with "…" to fit `room`.
fn fitted<'a, G: Glyphs>(
    g: &mut Cached<G>,
    text: &'a str,
    font: Font,
    room: f32,
) -> std::borrow::Cow<'a, str> {
    cut_to(text, room, |t| g.width(t, font))
}

/// `text` cut with "…" so that its spaced capitals fit `room`.
fn caps_fitted<'a, G: Glyphs>(
    g: &mut Cached<G>,
    text: &'a str,
    font: Font,
    room: f32,
) -> std::borrow::Cow<'a, str> {
    cut_to(text, room, |t| g.caps_width(t, font))
}

/// `text` as it is where `width` says it fits `room`, else its longest
/// beginning that fits with "…" after it (nothing where not even that does).
fn cut_to<'a>(
    text: &'a str,
    room: f32,
    mut width: impl FnMut(&str) -> f32,
) -> std::borrow::Cow<'a, str> {
    if width(text) <= room {
        return text.into();
    }
    let chars: Vec<char> = text.chars().collect();
    for n in (0..chars.len()).rev() {
        let cut = chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
        if width(&cut) <= room {
            return cut.into();
        }
    }
    "".into()
}

/// `text` broken into lines no wider than `room`.
fn wrap<G: Glyphs>(g: &mut Cached<G>, text: &str, font: Font, room: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let cjk = text.chars().any(|c| larp_core::i18n::char_width(c) > 1);
    let pieces: Vec<String> = if cjk {
        text.chars().map(String::from).collect()
    } else {
        text.split_whitespace().map(|w| format!("{w} ")).collect()
    };
    for p in pieces {
        if g.width(p.trim_end(), font) > room {
            // A word wider than the room (a path, a file's name): cut where it fits.
            if !line.trim().is_empty() {
                lines.push(line.trim_end().to_owned());
            }
            line = String::new();
            for c in p.chars() {
                line.push(c);
                if line.chars().count() > 1 && g.width(line.trim_end(), font) > room {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
            continue;
        }
        let next = format!("{line}{p}");
        if !line.is_empty() && g.width(next.trim_end(), font) > room {
            lines.push(line.trim_end().to_owned());
            line = p;
        } else {
            line = next;
        }
    }
    if !line.trim().is_empty() {
        lines.push(line.trim_end().to_owned());
    }
    lines
}

// ------------------------------------------------------------------ model

/// A row's control.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Control {
    /// Off or on.
    Switch,
    /// One of `n` values, at `at`; `slider` when the values are numbers in order.
    Choice { n: usize, at: usize, slider: bool },
    /// Something to run.
    Button,
    /// Shown, not changed.
    Info,
    /// A heading in the list (a mod's name).
    Header,
}

/// A row as painted.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RowView {
    pub label: String,
    pub value: String,
    pub control: Control,
    /// Greyed: not used as things stand, or fixed by the environment.
    pub dim: bool,
    /// A change waits for the next start.
    pub pending: bool,
    /// A change takes effect while the game runs.
    pub live: bool,
    /// Pinned to Favorites.
    pub star: bool,
    /// A warning sign before its name.
    pub warn: bool,
    /// The switch's knob, 0 off to 1 on (animated).
    pub knob: f32,
    /// The slider's fill, 0 to 1 (animated).
    pub fill: f32,
    /// How much the value still glows from its last change, 0 to 1.
    pub flash: f32,
    pub about: String,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TabView {
    pub icon: char,
    /// The letter for the icon when the icon font is missing.
    pub letter: char,
    pub label: String,
    /// What the tab holds (the description box says it while no row is chosen).
    pub about: String,
}

/// The header's live figures.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Chips {
    pub fps: Option<u32>,
    pub gpu: Option<u32>,
}

/// The Home tab's card.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Card {
    pub fps: Option<f32>,
    /// Frames per second, oldest first (the sparkline).
    pub history: Vec<f32>,
    pub lines: Vec<(String, String)>,
}

/// A key hint of the footer: the keys (each drawn as a cap) and what they do.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Hint {
    pub keys: Vec<Cap>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cap {
    Key(String),
    /// A controller face button: Xbox letter in its colour, or a PlayStation shape.
    Face(FaceButton),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FaceButton {
    A,
    B,
    X,
    Y,
    Cross,
    Circle,
    Square,
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToastKind {
    Done,
    Later,
    Info,
    Warn,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ToastView {
    pub text: String,
    pub kind: ToastKind,
    /// 0 to 1 as it comes in, 1 while it stays, back to 0 as it goes.
    pub shown: f32,
}

/// Everything the menu shows at one moment of its animation.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Model {
    pub theme: Theme,
    /// Where everything sits, and the picture's scale.
    pub lay: Layout,
    /// The accent, and a second colour kept with it (the picture uses the first alone).
    pub accent: (Rgb, Rgb),
    /// The ground's opacity.
    pub opacity: f32,
    /// 0 docked left, 1 right, 2 the middle.
    pub side: u8,
    /// The opening, eased, 0 to 1.
    pub open: f32,
    pub tabs: Vec<TabView>,
    pub tab: usize,
    /// The tab pill's place, in tabs (animated).
    pub tab_at: f32,
    /// The list's slide as the tab changes, -1 to 1, 0 at rest.
    pub shift: f32,
    pub title: String,
    pub count: String,
    pub rows: Vec<RowView>,
    pub sel: usize,
    /// The row and the page name under the mouse pointer (lit softly).
    pub hover_row: Option<usize>,
    pub hover_tab: Option<usize>,
    /// The highlight's place, in rows (animated).
    pub sel_at: f32,
    /// The first row shown, in rows (animated).
    pub scroll: f32,
    pub chips: Option<Chips>,
    pub card: Option<Card>,
    pub empty: Option<String>,
    pub hints: Vec<Hint>,
    /// The keys that turn the page, shown beside the page's name.
    pub page_hint: Option<Hint>,
    /// Whether things move on their way (off with the animations switched off).
    pub motion: bool,
    pub toasts: Vec<ToastView>,
    pub version: String,
}

/// The parts of the picture that stay while the menu is open: the ground,
/// the hairlines of its frame and the wordmark, for a layout, accent,
/// opacity, menu and side.
pub(super) struct Base {
    key: (Layout, Rgb, u32, Theme, u8),
    px: Px,
}

fn font(face: Face, px: f32, k: f32) -> Font {
    Font {
        face,
        px: (px * k).round().max(6.0) as u32,
    }
}

/// A hairline's thickness: a whole pixel, two on the largest outputs.
fn hair(k: f32) -> f32 {
    k.round().max(1.0)
}

/// A sharp box on whole pixels.
fn bar(px: &mut Px, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32) {
    px.rrect(x0.round(), y0.round(), x1.round(), y1.round(), 0.0, Ink::Solid(c), a);
}

/// A sharp outline, `t` thick, inside a box on whole pixels.
fn frame(px: &mut Px, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, c: Rgb, a: f32) {
    let (x0, y0, x1, y1) = (x0.round(), y0.round(), x1.round(), y1.round());
    bar(px, x0, y0, x1, y0 + t, c, a);
    bar(px, x0, y1 - t, x1, y1, c, a);
    bar(px, x0, y0 + t, x0 + t, y1 - t, c, a);
    bar(px, x1 - t, y0 + t, x1, y1 - t, c, a);
}

/// What is written on the accent: dark on a light one, white on a dark one.
fn on_accent(c: Rgb) -> Rgb {
    let lum = 0.299 * f32::from(c.0) + 0.587 * f32::from(c.1) + 0.114 * f32::from(c.2);
    if lum > 140.0 { BG } else { (255, 255, 255) }
}

/// The wordmark's font, and the gap between "GG" and the menu's name.
fn wordmark(k: f32) -> (Font, f32) {
    (font(Face::Title, 14.0, k), 6.0 * k)
}

/// Paints `m`: the picture's width, height and straight RGBA pixels.
pub(super) fn paint<G: Glyphs>(
    m: &Model,
    g: &mut Cached<G>,
    base: &mut Option<Base>,
) -> (u32, u32, Vec<[u8; 4]>) {
    let (px, fade) = render(m, g, base);
    (px.w as u32, px.h as u32, px.finish(fade))
}

/// `m` drawn, and how solid the picture is as the menu opens.
fn render<G: Glyphs>(m: &Model, g: &mut Cached<G>, base: &mut Option<Base>) -> (Px, f32) {
    let lay = m.lay;
    let e = ease_out(m.open);
    // The panel slides in from the edge it docks to (up a little in the middle).
    let away = (1.0 - e) * lay.pw as f32;
    let (dx, dy, fade) = match m.side {
        0 => (-away.round() as i32, 0, (e * 1.6).min(1.0)),
        1 => (away.round() as i32, 0, (e * 1.6).min(1.0)),
        _ => (0, ((1.0 - e) * 24.0 * lay.k).round() as i32, e),
    };
    let key = (lay, m.accent.0, (m.opacity * 1000.0) as u32, m.theme, m.side);
    // The base is drawn at rest; while sliding it moves by whole pixels.
    if base.as_ref().is_none_or(|b| b.key != key) {
        *base = Some(Base {
            key,
            px: draw_base(m, g),
        });
    }
    let b = base.as_ref().expect("drawn above");
    let mut px = if (dx, dy) == (0, 0) {
        b.px.clone()
    } else {
        let mut px = Px::new(lay.pw, lay.ph);
        blit(&mut px, &b.px, dx, dy);
        px
    };
    draw_live(m, &mut px, g, dx as f32, dy as f32);
    (px, fade)
}

/// `from` copied into `to`, moved by `(dx, dy)`.
fn blit(to: &mut Px, from: &Px, dx: i32, dy: i32) {
    for y in 0..to.h {
        let sy = y - dy;
        if sy < 0 || sy >= from.h {
            continue;
        }
        for x in 0..to.w {
            let sx = x - dx;
            if sx < 0 || sx >= from.w {
                continue;
            }
            to.px[(y * to.w + x) as usize] = from.px[(sy * from.w + sx) as usize];
        }
    }
}

fn draw_base<G: Glyphs>(m: &Model, g: &mut Cached<G>) -> Px {
    let lay = m.lay;
    let k = lay.k;
    let mut px = Px::new(lay.pw, lay.ph);
    let (w, h) = (lay.pw as f32, lay.ph as f32);
    let hl = hair(k);
    // The ground, and the footer's a shade raised.
    px.set(0, 0, px.w, px.h, BG, m.opacity);
    let foot = (lay.footer().y0 * k).round();
    px.set(0, foot as i32, px.w, px.h, PANEL, m.opacity);
    // Hairlines: under the header, under the page names, over the list,
    // over the description, over the footer.
    let line = |px: &mut Px, x0: f32, x1: f32, y: f32| {
        let y = (y * k).round();
        bar(px, x0, y, x1, y + hl, HAIRLINE, 1.0);
    };
    line(&mut px, 0.0, w, lay.header().y1);
    line(&mut px, 0.0, w, lay.title().y0);
    line(&mut px, M * k, w - M * k, lay.list().y0 - hl / k);
    line(&mut px, 0.0, w, lay.about().y0);
    bar(&mut px, 0.0, foot, w, foot + hl, HAIRLINE, 1.0);
    // The edge the game is beside.
    if m.side != 0 {
        bar(&mut px, 0.0, 0.0, hl, h, EDGE, 1.0);
    }
    if m.side != 1 {
        bar(&mut px, w - hl, 0.0, w, h, EDGE, 1.0);
    }
    // The wordmark.
    let (wf, gap) = wordmark(k);
    let mid = lay.header().mid() * k;
    let gg = g.caps_width("GG", wf);
    px.caps(g, M * k, mid, "GG", wf, Ink::Solid(m.accent.0), 1.0);
    px.caps(g, M * k + gg + gap, mid, m.theme.name(), wf, Ink::Solid(TEXT), 1.0);
    px
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// How far in the row at `slot` of the rows shown has come while the menu
/// is `open` this far (0 to 1): the rows follow the panel in one after the
/// other, and all are in once it is open.
pub(super) fn row_reveal(open: f32, slot: usize) -> f32 {
    if open >= 1.0 {
        return 1.0;
    }
    let delay = 0.25 + 0.05 * slot.min(8) as f32;
    ease_out((open - delay) / (1.0 - delay))
}

/// The highlight's top and bottom rows while it glides from `sel_at` to the
/// chosen row `sel`: it reaches ahead by a part of the way left (never more
/// than half a row), and is one row tall at rest or without motion.
pub(super) fn highlight_span(sel_at: f32, sel: usize, motion: bool) -> (f32, f32) {
    let left = sel as f32 - sel_at;
    if !motion || left.abs() < 0.02 {
        return (sel_at, sel_at);
    }
    let reach = (left * 0.3).clamp(-0.5, 0.5);
    (sel_at + reach.min(0.0), sel_at + reach.max(0.0))
}

/// A value that just changed ticks into place: how far below its line it
/// still is (reference pixels) and how solid, from the row's `flash` (1 at
/// the change, 0 half a second later). At rest, or without motion, in place.
pub(super) fn value_tick(flash: f32, motion: bool) -> (f32, f32) {
    if !motion || flash <= 0.0 {
        return (0.0, 1.0);
    }
    let e = ease_out((1.0 - flash) / 0.4);
    ((1.0 - e) * 6.0, 0.3 + 0.7 * e)
}

/// "`at` / `n`" (the page's place among the pages) written into `buf`:
/// nothing is allocated for it. Numbers past 99 read as 99.
fn page_of(buf: &mut [u8; 7], at: usize, n: usize) -> &str {
    let mut len = 0;
    let mut put = |b: u8| {
        buf[len] = b;
        len += 1;
    };
    for (i, v) in [at.min(99), n.min(99)].into_iter().enumerate() {
        if i == 1 {
            put(b' ');
            put(b'/');
            put(b' ');
        }
        if v >= 10 {
            put(b'0' + (v / 10) as u8);
        }
        put(b'0' + (v % 10) as u8);
    }
    std::str::from_utf8(&buf[..len]).unwrap_or("")
}

/// The face button's colour and what is written or drawn on it.
fn face_button(b: FaceButton) -> (Rgb, &'static str) {
    match b {
        FaceButton::A => ((16, 124, 16), "A"),
        FaceButton::B => ((214, 40, 40), "B"),
        FaceButton::X => ((32, 110, 214), "X"),
        FaceButton::Y => ((230, 170, 20), "Y"),
        FaceButton::Cross => ((124, 178, 232), ""),
        FaceButton::Circle => ((255, 102, 102), ""),
        FaceButton::Square => ((214, 145, 214), ""),
        FaceButton::Triangle => ((64, 226, 160), ""),
    }
}

fn draw_live<G: Glyphs>(m: &Model, px: &mut Px, g: &mut Cached<G>, ox: f32, oy: f32) {
    let lay = m.lay;
    let k = lay.k;
    let w = lay.w();
    let accent = m.accent.0;
    let icons = g.glyphs.icons();
    let hl = hair(k);
    // Reference pixels from the panel's corner to the picture's.
    let x = |v: f32| ox + v * k;
    let y = |v: f32| oy + v * k;

    // The header's live figures, right to left, and the version where it fits.
    let head = lay.header();
    let hmid = y(head.mid());
    let mut chips_left = x(w - M);
    if let Some(chips) = &m.chips {
        let cf = font(Face::Title, 10.5, k);
        let gpu = chips
            .gpu
            .map_or_else(|| "GPU —".to_owned(), |b| format!("GPU {b}%"));
        let gw = g.caps_width(&gpu, cf);
        px.caps(g, chips_left - gw, hmid, &gpu, cf, Ink::Solid(WEAK), 1.0);
        chips_left -= gw + 16.0 * k;
        let (fps, c) = match chips.fps {
            Some(f) => (
                format!("{f} FPS"),
                if f >= 60 {
                    GOOD
                } else if f >= 30 {
                    WARN
                } else {
                    BAD
                },
            ),
            None => ("— FPS".to_owned(), FAINT),
        };
        let fw = g.caps_width(&fps, cf);
        px.caps(g, chips_left - fw, hmid, &fps, cf, Ink::Solid(TEXT), 1.0);
        chips_left -= fw + 8.0 * k;
        bar(px, chips_left - 6.0 * k, hmid - 3.0 * k, chips_left, hmid + 3.0 * k, c, 1.0);
        chips_left -= 6.0 * k;
    }
    let (wf, gap) = wordmark(k);
    let vf = font(Face::Body, 11.0, k);
    let vx = x(M) + g.caps_width("GG", wf) + gap + g.caps_width(m.theme.name(), wf) + 10.0 * k;
    if vx + g.width(&m.version, vf) + 12.0 * k <= chips_left {
        px.text(g, vx, hmid + 1.0 * k, &m.version, vf, Ink::Solid(FAINT), 1.0);
    }

    // The pages by name, the open one lit over a line of the accent.
    let mut rects = [Rect::default(); MAX_TABS];
    let (n, _) = tab_rects(&lay, m.tabs.iter().map(|t| t.label.as_str()), g, &mut rects);
    let tab_font = font(Face::Title, TAB_PX, k);
    for (i, (t, r)) in m.tabs.iter().zip(&rects[..n]).enumerate() {
        if r.x1 - r.x0 < 4.0 {
            continue;
        }
        let near = (1.0 - (i as f32 - m.tab_at).abs()).clamp(0.0, 1.0);
        let near = if m.hover_tab == Some(i) { near.max(0.7) } else { near };
        let label = caps_fitted(g, &t.label, tab_font, (r.x1 - r.x0) * k + 0.5);
        px.caps(
            g,
            x(r.x0),
            y(r.mid()) - 1.0 * k,
            &label,
            tab_font,
            Ink::Solid(mix(WEAK, TEXT, near)),
            1.0,
        );
    }
    if n > 0 {
        let lo = (m.tab_at.floor().max(0.0) as usize).min(n - 1);
        let hi = (lo + 1).min(n - 1);
        let f = (m.tab_at - lo as f32).clamp(0.0, 1.0);
        let (a, b) = (rects[lo], rects[hi]);
        let lerp = |p: f32, q: f32| p + (q - p) * f;
        let uy = y(lerp(a.y1, b.y1)) - 4.0 * k;
        bar(px, x(lerp(a.x0, b.x0)), uy, x(lerp(a.x1, b.x1)), uy + (2.0 * k).max(2.0), accent, 1.0);
    }

    // The page's name, its count at the right.
    let tr = lay.title();
    let tmid = y(tr.mid());
    let shift = m.shift * 26.0 * k;
    let content_a = 1.0 - m.shift.abs();
    let name_font = font(Face::Display, 27.0, k);
    let count_font = font(Face::Body, 12.0, k);
    let room = (tr.x1 - tr.x0) * k;
    let count = fitted(g, &m.count, count_font, room * 0.5);
    let cw = g.width(&count, count_font);
    px.text_right(
        g,
        x(tr.x1) + shift,
        tmid + 4.0 * k,
        &count,
        count_font,
        Ink::Solid(WEAK),
        content_a,
    );
    let name = fitted(g, &m.title, name_font, room - cw - 16.0 * k);
    px.text(g, x(tr.x0) + shift, tmid, &name, name_font, Ink::Solid(TEXT), content_a);
    // Beside the page's name: its place among the pages and the keys that
    // turn the page (they stay put while the page's own text slides).
    let mut hx = x(tr.x0) + g.width(&name, name_font) + 12.0 * k;
    let limit = x(tr.x1) - cw - 14.0 * k;
    if m.tabs.len() > 1 {
        let mut buf = [0u8; 7];
        let place = page_of(&mut buf, m.tab + 1, m.tabs.len());
        let pw = g.width(place, count_font);
        if hx + pw <= limit {
            px.text(g, hx, tmid + 4.0 * k, place, count_font, Ink::Solid(FAINT), 1.0);
            hx += pw + 12.0 * k;
        }
    }
    if let Some(h) = &m.page_hint {
        let cf = font(Face::Semi, 10.0, k);
        let need: f32 = h.keys.iter().map(|c| cap_w(g, c, cf, k) + 4.0 * k).sum();
        if hx + need <= limit {
            for c in &h.keys {
                hx += draw_cap(px, g, c, hx, tmid + 4.0 * k, cf, k) + 4.0 * k;
            }
        }
    }

    // The Home page's card.
    if let (Some(card), Some(r)) = (&m.card, lay.card()) {
        draw_card(
            card,
            px,
            g,
            (x(r.x0) + shift, y(r.y0), x(r.x1) + shift, y(r.y1)),
            k,
            accent,
            content_a,
        );
    }

    // The rows, scrolled, the highlight gliding under them.
    let list = lay.list();
    let (lx0, lx1) = (x(M), x(w - M));
    px.clip_to(x(list.x0), y(list.y0), x(list.x1), y(list.y1));
    if let Some(empty) = &m.empty {
        let ef = font(Face::Body, 13.0, k);
        let lines = wrap(g, empty, ef, lx1 - lx0 - 40.0 * k);
        let mut ly = y((list.y0 + list.y1) / 2.0) - lines.len() as f32 * 10.0 * k;
        for l in lines {
            px.text_center(g, (lx0 + lx1) / 2.0 + shift, ly, &l, ef, Ink::Solid(WEAK), content_a);
            ly += 20.0 * k;
        }
    }
    if !m.rows.is_empty() {
        // It reaches towards the row it is gliding to, and comes in with the rows.
        let (top, bottom) = highlight_span(m.sel_at, m.sel, m.motion);
        let (hy, hb) = (
            y(lay.row(top, m.scroll).y0),
            y(lay.row(bottom, m.scroll).y1) - hl,
        );
        let ha = content_a * row_reveal(m.open, (m.sel_at - m.scroll).max(0.0) as usize);
        // Between the panel's edge lines, not over them.
        let (el, er) = (if m.side != 0 { hl } else { 0.0 }, if m.side != 1 { hl } else { 0.0 });
        bar(px, x(list.x0) + el, hy, x(list.x1) - er, hb, RAISED, ha);
        bar(px, x(list.x0), hy, x(list.x0) + (3.0 * k).max(2.0), hb, accent, ha);
    }
    let label_font = font(Face::Body, 14.0, k);
    let value_font = font(Face::Semi, 13.0, k);
    let first = m.scroll.floor().max(0.0) as usize;
    let last = (m.scroll + lay.visible_rows() as f32 + 1.0).ceil() as usize;
    for (i, r) in m
        .rows
        .iter()
        .enumerate()
        .take(last.min(m.rows.len()))
        .skip(first)
    {
        // The rows follow the panel in, one after the other.
        let reveal = row_reveal(m.open, i - first);
        let content_a = content_a * reveal;
        let rr = lay.row(i as f32, m.scroll);
        let drop = (1.0 - reveal) * 10.0 * k;
        let (ry, rb) = (y(rr.y0) + drop, y(rr.y1) + drop);
        let mid = ((ry + rb) / 2.0 - hl / 2.0).round();
        let chosen = i == m.sel;
        let near = (1.0 - (i as f32 - m.sel_at).abs()).clamp(0.0, 1.0);
        let a = content_a * if r.dim { 0.45 } else { 1.0 };
        let lx = lx0 + shift;
        let right = lx1 + shift;
        // Under the mouse pointer (not the chosen row, nor a heading): lit softly.
        if m.hover_row == Some(i) && !chosen && r.control != Control::Header {
            let (el, er) = (if m.side != 0 { hl } else { 0.0 }, if m.side != 1 { hl } else { 0.0 });
            bar(px, x(list.x0) + el, ry, x(list.x1) - er, rb - hl, RAISED, 0.55 * content_a);
        }
        // The hairline that closes the row.
        bar(px, lx0, rb - hl, lx1, rb, HAIRLINE, content_a);
        if r.control == Control::Header {
            // A section's name in spaced capitals, what it holds at the right.
            let hf = font(Face::Title, 10.5, k);
            let vf = font(Face::Body, 11.0, k);
            let value = fitted(g, &r.value, vf, (right - lx) * 0.5);
            let vw = g.width(&value, vf);
            px.text_right(g, right, mid + 5.0 * k, &value, vf, Ink::Solid(WEAK), content_a);
            let label = caps_fitted(g, &r.label, hf, right - lx - vw - 12.0 * k);
            px.caps(g, lx, mid + 5.0 * k, &label, hf, Ink::Solid(TEXT), content_a);
            continue;
        }
        let mut label_x = lx;
        if r.star {
            let star = if icons { "\u{E735}" } else { "*" };
            px.text(
                g,
                label_x,
                mid,
                star,
                font(Face::Icon, 11.0, k),
                Ink::Solid(accent),
                a,
            );
            label_x += 17.0 * k;
        }
        if r.warn {
            // A warning sign: an amber square with a mark in it.
            let s = (7.0 * k).round();
            let cx = (label_x + s).round();
            bar(px, cx - s, mid - s, cx + s, mid + s, WARN, a);
            px.text_center(g, cx, mid, "!", font(Face::Semi, 11.0, k), Ink::Solid(BG), a);
            label_x += 2.0 * s + 8.0 * k;
        }
        // The control first: what it leaves is the label's.
        let control_w = match &r.control {
            Control::Switch => {
                // The launcher's switch: a track with a square knob.
                let (sw, sh) = ((40.0 * k).round(), (20.0 * k).round());
                let (sl, st) = ((right - sw).round(), (mid - sh / 2.0).round());
                let on = r.knob.clamp(0.0, 1.0);
                let rad = 3.0 * k;
                px.rrect(
                    sl,
                    st,
                    sl + sw,
                    st + sh,
                    rad,
                    Ink::Solid(mix(RAISED, mix(BG, accent, 0.22), on)),
                    a,
                );
                px.rrect_line(
                    sl,
                    st,
                    sl + sw,
                    st + sh,
                    rad,
                    hl,
                    Ink::Solid(mix(EDGE, accent, on)),
                    a,
                );
                let inset = (4.0 * k).round();
                let ks = sh - 2.0 * inset;
                let kx = (sl + inset + (sw - 2.0 * inset - ks) * on).round();
                px.rrect(
                    kx,
                    st + inset,
                    kx + ks,
                    st + inset + ks,
                    2.0 * k,
                    Ink::Solid(mix(WEAK, accent, on)),
                    a,
                );
                sw + 10.0 * k
            }
            Control::Choice { n, at, slider } => {
                // A slider's value has a column of its own, so the lines
                // before it stand under one another; a choice's has what it needs.
                let fit = if *slider && *n > 2 { 86.0 * k } else { (180.0 * k).min((right - lx) * 0.5) };
                let text = fitted(g, &r.value, value_font, fit);
                let tw = g.width(&text, value_font);
                let vw = if *slider && *n > 2 { 120.0 * k } else { tw + 34.0 * k };
                let vl = right - vw;
                let value_c = mix(if chosen { TEXT } else { SOFT }, accent, r.flash);
                // The value sits at the right with the others; chosen, it
                // makes room for the arrows either side of it.
                let room = if chosen && !r.dim { near } else { 0.0 };
                let tr = right - 17.0 * k * room;
                if room > 0.0 {
                    px.chevron(
                        tr - tw - 11.0 * k,
                        mid,
                        9.0 * k,
                        false,
                        Ink::Solid(if *at > 0 || !*slider { SOFT } else { FAINT }),
                        a * room,
                    );
                    px.chevron(
                        right - 4.0 * k,
                        mid,
                        9.0 * k,
                        true,
                        Ink::Solid(if *at + 1 < *n || !*slider {
                            SOFT
                        } else {
                            FAINT
                        }),
                        a * room,
                    );
                }
                // A value that just changed ticks up into its place.
                let (drop, solid) = value_tick(r.flash, m.motion);
                px.text_right(
                    g,
                    tr,
                    mid + drop * k,
                    &text,
                    value_font,
                    Ink::Solid(value_c),
                    a * solid,
                );
                let mut used = vw + 8.0 * k;
                if *slider && *n > 2 {
                    // A line, filled as far as the value, and a mark on it.
                    let bw = (74.0 * k).round();
                    let br = (vl - 6.0 * k).round();
                    let bl = br - bw;
                    let half = (k).max(1.0);
                    bar(px, bl, mid - half, br, mid + half, EDGE, a);
                    let fx = (bl + bw * r.fill.clamp(0.0, 1.0)).round();
                    bar(px, bl, mid - half, fx, mid + half, accent, a);
                    let (mw, mh) = ((2.0 * k).max(1.5), 6.0 * k);
                    bar(
                        px,
                        fx - mw,
                        mid - mh,
                        fx + mw,
                        mid + mh,
                        if chosen { TEXT } else { SOFT },
                        a,
                    );
                    used += bw + 10.0 * k;
                } else if !*slider && *n > 2 && *n <= 8 && chosen {
                    // Marks: which of a few values it is.
                    let step = 8.0 * k;
                    let s = (2.0 * k).max(1.5);
                    let dl = vl - 6.0 * k - step * (*n as f32 - 1.0);
                    for d in 0..*n {
                        let cx = dl + step * d as f32;
                        bar(
                            px,
                            cx - s,
                            mid - s,
                            cx + s,
                            mid + s,
                            if d == *at { accent } else { EDGE_HI },
                            a,
                        );
                    }
                    used += step * *n as f32 + 4.0 * k;
                }
                used
            }
            Control::Button => {
                let text = if r.value.is_empty() { "Open" } else { r.value.as_str() };
                let text = fitted(g, text, value_font, (right - lx) * 0.5);
                let tw = g.width(&text, value_font);
                let bw = (tw + 34.0 * k).round();
                let bl = (right - bw).round();
                let (bt, bb) = ((mid - 13.0 * k).round(), (mid + 13.0 * k).round());
                let rad = 2.0 * k;
                let ink = if chosen {
                    px.rrect(bl, bt, bl + bw, bb, rad, Ink::Solid(accent), a);
                    on_accent(accent)
                } else {
                    px.rrect_line(bl, bt, bl + bw, bb, rad, hl, Ink::Solid(EDGE), a);
                    SOFT
                };
                px.text(g, bl + 13.0 * k, mid, &text, value_font, Ink::Solid(ink), a);
                px.chevron(
                    bl + bw - 12.0 * k,
                    mid,
                    8.0 * k,
                    true,
                    Ink::Solid(if chosen { ink } else { WEAK }),
                    a,
                );
                bw + 10.0 * k
            }
            Control::Info => {
                let text = fitted(g, &r.value, value_font, (220.0 * k).min((right - lx) * 0.5));
                let tw = g.width(&text, value_font);
                px.text_right(g, right, mid, &text, value_font, Ink::Solid(SOFT), a);
                tw + 10.0 * k
            }
            Control::Header => 0.0,
        };
        // "Restart" after the name, where a change waits for the next start.
        let tag = "RESTART";
        let tag_font = font(Face::Title, 9.5, k);
        let tag_w = if r.pending { g.caps_width(tag, tag_font) + 20.0 * k } else { 0.0 };
        let room = right - control_w - label_x - 6.0 * k - tag_w;
        let label = fitted(g, &r.label, label_font, room.max(20.0 * k));
        let lc = if chosen { TEXT } else { mix(SOFT, TEXT, near) };
        px.text(g, label_x, mid, &label, label_font, Ink::Solid(lc), a);
        if r.pending {
            let bx = label_x + g.width(&label, label_font) + 10.0 * k;
            let s = (2.5 * k).max(2.0);
            bar(px, bx, mid - s, bx + 2.0 * s, mid + s, WARN, a);
            px.caps(g, bx + 2.0 * s + 5.0 * k, mid, tag, tag_font, Ink::Solid(WARN), a);
        }
    }
    px.unclip();
    // The scroll bar, when the list is longer than its room.
    let rows_shown = lay.visible_rows() as f32;
    if m.rows.len() as f32 > rows_shown {
        let (top, bottom) = (y(list.y0), y(list.y0 + rows_shown * ROW_STEP));
        let track = bottom - top;
        let thumb = (track * rows_shown / m.rows.len() as f32).max(24.0 * k);
        let at = (m.scroll / (m.rows.len() as f32 - rows_shown)).clamp(0.0, 1.0) * (track - thumb);
        let bx = x(w - 9.0);
        bar(px, bx, top + at, bx + (3.0 * k).max(2.0), top + at + thumb, EDGE_HI, 1.0);
    }

    // The description of the chosen row (of the page, with none).
    let ab = lay.about();
    let (dx0, dx1) = (x(ab.x0), x(ab.x1));
    let amid = y(ab.y0 + 26.0);
    let about_title = font(Face::Semi, 14.0, k);
    let body = font(Face::Body, 12.0, k);
    let line_step = 17.0 * k;
    if m.rows
        .get(m.sel)
        .is_none_or(|r| r.control == Control::Header)
        && let Some(t) = m.tabs.get(m.tab)
    {
        let title = fitted(g, &t.label, about_title, dx1 - dx0);
        px.text(g, dx0, amid, &title, about_title, Ink::Solid(TEXT), 1.0);
        let mut ly = amid + 24.0 * k;
        for l in wrap(g, &t.about, body, dx1 - dx0).into_iter().take(4) {
            px.text(g, dx0, ly, &l, body, Ink::Solid(SOFT), 1.0);
            ly += line_step;
        }
    }
    if let Some(r) = m.rows.get(m.sel).filter(|r| r.control != Control::Header) {
        // When its change takes hold, in the launcher's way: a mark and spaced capitals.
        let (badge, bc) = if r.dim {
            ("LOCKED", FAINT)
        } else if r.control == Control::Button {
            ("ACTION", accent)
        } else if r.control == Control::Info {
            ("INFO", WEAK)
        } else if r.pending {
            ("AFTER RESTART", WARN)
        } else if r.live {
            ("INSTANT", GOOD)
        } else {
            ("NEXT START", WARN)
        };
        let bf = font(Face::Title, 9.5, k);
        let bw = g.caps_width(badge, bf);
        let s = (2.5 * k).max(2.0);
        px.caps(g, dx1 - bw, amid, badge, bf, Ink::Solid(bc), 1.0);
        let sx = dx1 - bw - 6.0 * k - 2.0 * s;
        bar(px, sx, amid - s, sx + 2.0 * s, amid + s, bc, 1.0);
        let title = fitted(g, &r.label, about_title, sx - dx0 - 12.0 * k);
        px.text(g, dx0, amid, &title, about_title, Ink::Solid(TEXT), 1.0);
        let text = if r.about.trim().is_empty() {
            r.notes.first().map_or("", String::as_str)
        } else {
            r.about.as_str()
        };
        let mut lines = wrap(g, text, body, dx1 - dx0);
        let max = if r.notes.is_empty() || r.about.trim().is_empty() {
            4
        } else {
            3
        };
        if lines.len() > max {
            lines.truncate(max);
            let lastl = lines.pop().unwrap_or_default();
            lines.push(fitted(g, &(lastl + " …"), body, dx1 - dx0).into_owned());
        }
        let mut ly = amid + 24.0 * k;
        for l in &lines {
            px.text(g, dx0, ly, l, body, Ink::Solid(SOFT), 1.0);
            ly += line_step;
        }
        if max == 3
            && let Some(n) = r.notes.first()
        {
            let nf = font(Face::Body, 11.0, k);
            let n = fitted(g, n, nf, dx1 - dx0);
            px.text(
                g,
                dx0,
                amid + 24.0 * k + 3.0 * line_step + 1.0 * k,
                &n,
                nf,
                Ink::Solid(WEAK),
                1.0,
            );
        }
    }

    // The footer's key hints from the left, as many as fit.
    if !m.hints.is_empty() {
        let fy = y(lay.footer().mid()) + hl / 2.0;
        let hf = font(Face::Body, 11.0, k);
        let cf = font(Face::Semi, 10.0, k);
        let gap = 14.0 * k;
        let room = (w - 2.0 * M) * k;
        // How many fit, measured without keeping a list.
        let (mut count, mut total) = (0, 0.0);
        for h in &m.hints {
            let caps: f32 = h.keys.iter().map(|c| cap_w(g, c, cf, k) + 4.0 * k).sum();
            let wide = caps + g.width(&h.label, hf) + 4.0 * k;
            let with = total + wide + if count > 0 { gap } else { 0.0 };
            if count > 0 && with > room {
                break;
            }
            total = with;
            count += 1;
        }
        let mut hx = x(M);
        for h in &m.hints[..count] {
            for c in &h.keys {
                hx += draw_cap(px, g, c, hx, fy, cf, k) + 4.0 * k;
            }
            // The first is shown whatever its length: cut to the room there is.
            let label = fitted(g, &h.label, hf, x(w - M) - hx);
            px.text(g, hx, fy, &label, hf, Ink::Solid(WEAK), 1.0);
            hx += g.width(&label, hf) + 4.0 * k + gap;
        }
    }

    // Notices, above the description, the newest lowest.
    let mut ty = y(ab.y0 - 30.0);
    let tf = font(Face::Semi, 12.0, k);
    for t in m.toasts.iter().rev() {
        let e = ease_out(t.shown);
        if e <= 0.01 {
            continue;
        }
        let tw = (g.width(&t.text, tf) + TOAST_INSET * k).min(lx1 - lx0);
        let mid = ty + (1.0 - e) * 14.0 * k;
        draw_toast(px, g, t, (lx0, lx0 + tw), mid, k, accent, icons, e);
        ty -= 40.0 * k * e;
    }
}

/// A notice's room beside its text: the bar, the mark and the margins.
const TOAST_INSET: f32 = 50.0;

/// A notice: a raised box, sharp, with a bar of its kind's colour at the
/// left, from `l` to `r` around `mid`.
fn draw_toast<G: Glyphs>(
    px: &mut Px,
    g: &mut Cached<G>,
    t: &ToastView,
    (l, r): (f32, f32),
    mid: f32,
    k: f32,
    accent: Rgb,
    icons: bool,
    e: f32,
) {
    let (c, icon, letter) = match t.kind {
        ToastKind::Done => (GOOD, "\u{E73E}", "✓"),
        ToastKind::Later => (WARN, "\u{E72C}", "↻"),
        ToastKind::Info => (accent, "\u{E946}", "i"),
        ToastKind::Warn => (BAD, "\u{E7BA}", "!"),
    };
    let (top, bottom) = (mid - 16.0 * k, mid + 16.0 * k);
    bar(px, l, top, r, bottom, RAISED, 0.97 * e);
    frame(px, l, top, r, bottom, hair(k), EDGE, e);
    bar(px, l, top, l + (3.0 * k).max(2.0), bottom, c, e);
    px.text_center(
        g,
        l + 21.0 * k,
        mid,
        if icons { icon } else { letter },
        font(if icons { Face::Icon } else { Face::Semi }, 12.0, k),
        Ink::Solid(c),
        e,
    );
    let tf = font(Face::Semi, 12.0, k);
    let text = fitted(g, &t.text, tf, r - l - TOAST_INSET * k);
    px.text(g, l + 37.0 * k, mid, &text, tf, Ink::Solid(TEXT), e);
}

fn cap_w<G: Glyphs>(g: &mut Cached<G>, c: &Cap, f: Font, k: f32) -> f32 {
    match c {
        Cap::Key(t) => (g.width(t, f) + 10.0 * k).max(18.0 * k).round(),
        Cap::Face(_) => 17.0 * k,
    }
}

fn draw_cap<G: Glyphs>(
    px: &mut Px,
    g: &mut Cached<G>,
    c: &Cap,
    x: f32,
    mid: f32,
    f: Font,
    k: f32,
) -> f32 {
    let w = cap_w(g, c, f, k);
    match c {
        Cap::Key(t) => {
            // A key: a raised box in a hairline.
            let (x, top, bottom) = (x.round(), (mid - 9.0 * k).round(), (mid + 9.0 * k).round());
            px.rrect(x, top, x + w, bottom, 2.0 * k, Ink::Solid(RAISED), 1.0);
            px.rrect_line(x, top, x + w, bottom, 2.0 * k, hair(k), Ink::Solid(EDGE), 1.0);
            px.text_center(g, x + w / 2.0, mid - 0.5 * k, t, f, Ink::Solid(SOFT), 1.0);
        }
        Cap::Face(b) => {
            let (c, letter) = face_button(*b);
            let (cx, r) = (x + w / 2.0, 8.5 * k);
            px.disc(cx, mid, r, Ink::Solid(RAISED), 1.0);
            px.ring(cx, mid, r - 0.5 * k, 1.0 * k, Ink::Solid(c), 0.6);
            let s = 3.6 * k;
            match b {
                FaceButton::Cross => {
                    px.line(
                        (cx - s, mid - s),
                        (cx + s, mid + s),
                        1.5 * k,
                        Ink::Solid(c),
                        1.0,
                    );
                    px.line(
                        (cx - s, mid + s),
                        (cx + s, mid - s),
                        1.5 * k,
                        Ink::Solid(c),
                        1.0,
                    );
                }
                FaceButton::Circle => px.ring(cx, mid, s, 1.5 * k, Ink::Solid(c), 1.0),
                FaceButton::Square => px.rrect_line(
                    cx - s,
                    mid - s,
                    cx + s,
                    mid + s,
                    0.5 * k,
                    1.5 * k,
                    Ink::Solid(c),
                    1.0,
                ),
                FaceButton::Triangle => {
                    let (t, l, r2) = (
                        (cx, mid - s * 1.05),
                        (cx - s * 1.1, mid + s * 0.8),
                        (cx + s * 1.1, mid + s * 0.8),
                    );
                    px.line(t, l, 1.4 * k, Ink::Solid(c), 1.0);
                    px.line(l, r2, 1.4 * k, Ink::Solid(c), 1.0);
                    px.line(r2, t, 1.4 * k, Ink::Solid(c), 1.0);
                }
                _ => px.text_center(
                    g,
                    cx,
                    mid,
                    letter,
                    font(Face::Semi, 10.0, k),
                    Ink::Solid(c),
                    1.0,
                ),
            }
        }
    }
    w
}

/// The Home page's card: the frame rate large, its last half minute as a
/// line, and a few facts at the right.
fn draw_card<G: Glyphs>(
    card: &Card,
    px: &mut Px,
    g: &mut Cached<G>,
    (x0, y0, x1, y1): (f32, f32, f32, f32),
    k: f32,
    accent: Rgb,
    a: f32,
) {
    bar(px, x0, y0, x1, y1, PANEL, a);
    frame(px, x0, y0, x1, y1, hair(k), HAIRLINE, a);
    px.clip_to(x0, y0, x1, y1);
    // The big figure.
    let fps = card
        .fps
        .map_or_else(|| "—".to_owned(), |f| format!("{}", f.round() as u32));
    let big = font(Face::Display, 36.0, k);
    px.text(g, x0 + 16.0 * k, y0 + 34.0 * k, &fps, big, Ink::Solid(TEXT), a);
    let bw = g.width(&fps, big);
    let unit = font(Face::Title, 10.5, k);
    px.caps(g, x0 + 21.0 * k + bw, y0 + 41.0 * k, "FPS", unit, Ink::Solid(WEAK), a);
    let ms = card.fps.filter(|&f| f > 0.5).map_or_else(
        || "frame time —".to_owned(),
        |f| format!("{:.1} ms a frame", 1000.0 / f),
    );
    px.text(
        g,
        x0 + 16.0 * k,
        y0 + 64.0 * k,
        &ms,
        font(Face::Body, 11.0, k),
        Ink::Solid(WEAK),
        a,
    );
    // The line of the last half minute, in what the figure and the facts leave.
    let cw = x1 - x0;
    let (sx0, sx1) = (x0 + 124.0 * k, x0 + (cw * 0.54).max(150.0 * k));
    let (sy0, sy1) = (y0 + 16.0 * k, y1 - 16.0 * k);
    if card.history.len() >= 2 {
        let top = card.history.iter().copied().fold(30.0f32, f32::max) * 1.1;
        let n = card.history.len();
        let pt = |i: usize| {
            let v = card.history[i].clamp(0.0, top);
            (
                sx0 + (sx1 - sx0) * i as f32 / (n - 1) as f32,
                sy1 - (sy1 - sy0) * v / top,
            )
        };
        // The 60 line.
        if top > 60.0 {
            let ly = (sy1 - (sy1 - sy0) * 60.0 / top).round();
            let mut lx = sx0;
            while lx < sx1 {
                bar(px, lx, ly, (lx + 4.0 * k).min(sx1), ly + 1.0, EDGE_HI, a);
                lx += 8.0 * k;
            }
        }
        for i in 1..n {
            px.line(pt(i - 1), pt(i), 1.5 * k, Ink::Solid(accent), a);
        }
        let (lx, ly) = pt(n - 1);
        let s = (2.5 * k).max(2.0);
        bar(px, lx - s, ly - s, lx + s, ly + s, TEXT, a);
    } else {
        px.text_center(
            g,
            (sx0 + sx1) / 2.0,
            (sy0 + sy1) / 2.0,
            "measuring…",
            font(Face::Body, 11.0, k),
            Ink::Solid(FAINT),
            a,
        );
    }
    // The facts at the right.
    let lf = font(Face::Body, 11.0, k);
    let vf = font(Face::Semi, 11.0, k);
    // Four lines (with ray tracing) sit closer to fit the card's height.
    let (first, step) = if card.lines.len() > 3 { (13.0, 18.0) } else { (20.0, 22.0) };
    let fx = sx1 + 18.0 * k;
    let mut ly = y0 + first * k;
    for (l, v) in card.lines.iter().take(4) {
        let l = fitted(g, l, lf, (x1 - 14.0 * k - fx) * 0.6);
        px.text(g, fx, ly, &l, lf, Ink::Solid(WEAK), a);
        let lw = g.width(&l, lf);
        let v = fitted(g, v, vf, x1 - 14.0 * k - fx - lw - 8.0 * k);
        px.text_right(g, x1 - 14.0 * k, ly, &v, vf, Ink::Solid(TEXT), a);
        ly += step * k;
    }
    px.unclip();
}

/// A picture of the notices alone (the menu closed): straight RGBA, its size.
pub(super) fn paint_toasts<G: Glyphs>(
    toasts: &[ToastView],
    k: f32,
    accent: (Rgb, Rgb),
    g: &mut Cached<G>,
) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if !toasts.iter().any(|t| t.shown > 0.01) {
        return None;
    }
    let tf = font(Face::Semi, 12.0, k);
    let (mut widest, mut count) = (0.0f32, 0);
    for t in toasts.iter().filter(|t| t.shown > 0.01) {
        widest = widest.max(g.width(&t.text, tf).min(560.0 * k) + TOAST_INSET * k);
        count += 1;
    }
    let w = widest + 2.0 * TOAST_PAD * k;
    let h = count as f32 * 40.0 * k + 2.0 * TOAST_PAD * k;
    let mut px = Px::new(w.ceil() as u32, h.ceil() as u32);
    let icons = g.glyphs.icons();
    let mut y = TOAST_PAD * k + 20.0 * k;
    for t in toasts.iter().filter(|t| t.shown > 0.01) {
        let e = ease_out(t.shown);
        let tw = g.width(&t.text, tf).min(560.0 * k) + TOAST_INSET * k;
        let mid = y - (1.0 - e) * 6.0 * k;
        let l = ((w - tw) / 2.0).round();
        draw_toast(&mut px, g, t, (l, l + tw), mid, k, accent.0, icons, e);
        y += 40.0 * k;
    }
    Some((px.w as u32, px.h as u32, px.finish(1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters as solid boxes, 0.6 of the size wide each.
    struct Boxes;

    impl Glyphs for Boxes {
        fn width(&mut self, text: &str, font: Font) -> f32 {
            text.chars().count() as f32 * font.px as f32 * 0.6
        }
        fn mask(&mut self, text: &str, font: Font) -> Option<Mask> {
            let w = self.width(text, font).ceil() as usize;
            let h = font.px as usize;
            Some(Mask {
                w,
                h,
                left: 0,
                center: h as f32 / 2.0,
                cov: vec![255; w * h],
                halo: Vec::new(),
            })
        }
        fn icons(&mut self) -> bool {
            false
        }
    }

    fn row(label: &str, control: Control) -> RowView {
        RowView {
            label: label.into(),
            value: "On".into(),
            control,
            dim: false,
            pending: false,
            live: true,
            star: false,
            warn: false,
            knob: 1.0,
            fill: 0.5,
            flash: 0.0,
            about: "What it does.".into(),
            notes: vec![],
        }
    }

    fn model() -> Model {
        Model {
            theme: Theme::Engine,
            lay: Layout::fit(0, 1.0),
            accent: (AMBER, AMBER),
            opacity: 0.94,
            side: 0,
            open: 1.0,
            tabs: vec![
                TabView {
                    icon: 'a',
                    letter: 'H',
                    label: "Home".into(),
                    about: "The most used.".into(),
                },
                TabView {
                    icon: 'b',
                    letter: 'V',
                    label: "Visuals".into(),
                    about: "The picture.".into(),
                },
            ],
            tab: 0,
            tab_at: 0.0,
            shift: 0.0,
            title: "Home".into(),
            count: "3 settings".into(),
            rows: vec![
                row(
                    "Frame rate",
                    Control::Choice {
                        n: 5,
                        at: 2,
                        slider: true,
                    },
                ),
                row("Motion blur", Control::Switch),
                row("Open F10", Control::Button),
            ],
            sel: 1,
            hover_row: None,
            hover_tab: None,
            sel_at: 1.0,
            scroll: 0.0,
            chips: Some(Chips {
                fps: Some(144),
                gpu: Some(71),
            }),
            card: None,
            empty: None,
            hints: vec![Hint {
                keys: vec![Cap::Key("F11".into())],
                label: "Close".into(),
            }],
            page_hint: Some(Hint {
                keys: vec![Cap::Key("Q".into()), Cap::Key("E".into())],
                label: "Tabs".into(),
            }),
            motion: true,
            toasts: vec![ToastView {
                text: "Saved".into(),
                kind: ToastKind::Done,
                shown: 1.0,
            }],
            version: "v2".into(),
        }
    }

    /// The outputs the layout is held to: 720p, 1080p, 1440p, 4K and an ultrawide.
    const OUTPUTS: [(u32, u32); 5] = [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160), (3440, 1440)];

    fn out((w, h): (u32, u32)) -> u64 {
        (u64::from(w) << 32) | u64::from(h)
    }

    /// The layouts to hold: every output at every size, with one to four
    /// lines of page names, with the card and without.
    fn layouts() -> Vec<((u32, u32), Layout)> {
        let mut all = Vec::new();
        for o in OUTPUTS.into_iter().chain([(800, 600), (1080, 1920), (5120, 1440), (640, 360)]) {
            for scale in [0.8, 0.9, 1.0, 1.1, 1.25, 1.5] {
                for lines in 1..=MAX_TAB_LINES {
                    for card in [false, true] {
                        all.push((o, Layout::fit(out(o), scale).with(lines, card)));
                    }
                }
            }
        }
        all
    }

    #[test]
    fn the_panel_is_a_column_as_tall_as_the_output_and_about_a_quarter_of_its_width() {
        for o in OUTPUTS {
            let lay = Layout::fit(out(o), 1.0);
            assert_eq!(lay.ph, o.1, "{o:?}");
            let share = lay.pw as f32 / o.0 as f32;
            assert!((0.24..=0.31).contains(&share), "{o:?}: {share}");
        }
        // 16:9 outputs below the scale's cap get 28 %; the widest ones the most the panel grows to.
        assert_eq!(Layout::fit(out((1920, 1080)), 1.0).pw, 538);
        assert_eq!(Layout::fit(out((2560, 1440)), 1.0).pw, 717);
        assert_eq!(Layout::fit(out((3440, 1440)), 1.0).pw, (MAX_W * 1.328_125) as u32);
        for (o, lay) in layouts() {
            assert!(lay.pw <= o.0 && lay.ph == o.1, "{o:?} {lay:?}");
            assert!(lay.pw as f32 <= o.0 as f32 * 0.62, "the game keeps its share: {o:?} {lay:?}");
            assert!(lay.w() >= MIN_W - 1.0 && lay.w() <= MAX_W + 1.0, "{o:?} {lay:?}");
            assert!(lay.h() >= MIN_H - 1.0, "{o:?} {lay:?}");
        }
    }

    #[test]
    fn every_part_is_in_the_panel_and_none_lies_over_another() {
        for (o, lay) in layouts() {
            let panel = lay.panel();
            let mut parts = vec![lay.header(), lay.tabs(), lay.title()];
            parts.extend(lay.card());
            parts.extend([lay.list(), lay.about(), lay.footer()]);
            for p in &parts {
                assert!(panel.holds(p), "{o:?} {lay:?}: {p:?}");
                assert!(p.y1 > p.y0 && p.x1 > p.x0, "{o:?} {lay:?}: {p:?}");
            }
            for pair in parts.windows(2) {
                assert!(pair[0].y1 <= pair[1].y0 + 0.001, "{o:?} {lay:?}: {pair:?}");
            }
            assert!((lay.footer().y1 - lay.h()).abs() < 0.001);
            // The rows shown are whole and in the list's room.
            let shown = lay.visible_rows();
            assert!(shown >= 3, "{o:?} {lay:?}: {shown} rows");
            for i in 0..shown {
                assert!(lay.list().holds(&lay.row(i as f32, 0.0)), "{o:?} {lay:?}: row {i}");
            }
            assert!(!lay.list().holds(&lay.row(shown as f32, 0.0)));
        }
        // What a player has by default: seventeen rows at 1080p, the same on any 16:9 output.
        assert_eq!(Layout::fit(0, 1.0).with(2, false).visible_rows(), 17);
        assert_eq!(Layout::fit(0, 1.0).with(1, true).visible_rows(), 15);
    }

    #[test]
    fn a_point_in_a_rows_box_is_that_rows_and_one_outside_the_list_is_no_rows() {
        for (o, lay) in layouts() {
            let shown = lay.visible_rows();
            for scroll in [0.0, 3.0, 7.0] {
                let count = shown + 9;
                for i in 0..count {
                    let r = lay.row(i as f32, scroll);
                    let seen = i as f32 >= scroll && (i as f32) < scroll + shown as f32;
                    for (x, y) in [(r.x0, r.y0), (r.x1 - 0.01, r.y1 - 0.01), ((r.x0 + r.x1) / 2.0, r.mid())] {
                        let hit = lay.row_at(x, y, scroll, count);
                        assert_eq!(hit, seen.then_some(i), "{o:?} {lay:?} row {i} scroll {scroll}");
                    }
                }
                // Past the last row there is, and in the other parts, nothing.
                let l = lay.list();
                assert_eq!(lay.row_at(l.x0, l.y0, scroll, 0), None);
                for p in [lay.header(), lay.tabs(), lay.title(), lay.about(), lay.footer()] {
                    assert_eq!(lay.row_at((p.x0 + p.x1) / 2.0, p.mid(), scroll, count), None);
                }
                assert_eq!(lay.row_at(-1.0, l.mid(), scroll, count), None);
                assert_eq!(lay.row_at(l.x1, l.mid(), scroll, count), None);
            }
        }
    }

    #[test]
    fn page_names_are_set_in_lines_inside_the_margins_and_each_is_found_by_its_box() {
        // Thirteen names like the GG Mod menu's, and one as wide as the panel.
        let widths = [44.0, 52.0, 58.0, 66.0, 70.0, 48.0, 30.0, 68.0, 46.0, 84.0, 54.0, 40.0, 70.0, 900.0];
        for (o, fit) in layouts() {
            let mut rects = [Rect::default(); MAX_TABS];
            let lines = fit.flow_tabs(&widths, &mut rects);
            assert!((1..=MAX_TAB_LINES).contains(&lines));
            let lay = fit.with(lines, fit.card);
            let rects = &rects[..widths.len()];
            for (i, r) in rects.iter().enumerate() {
                assert!(lay.tabs().holds(r), "{o:?} {lay:?}: name {i} at {r:?}");
                if r.x1 - r.x0 > 1.0 {
                    assert_eq!(Layout::tab_at(rects, (r.x0 + r.x1) / 2.0, r.mid()), Some(i));
                    assert_eq!(Layout::tab_at(rects, r.x0, r.y0), Some(i));
                }
            }
            // No two share a place, and the gap between two is nobody's.
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    let apart = a.x1 <= b.x0 || b.x1 <= a.x0 || a.y1 <= b.y0 || b.y1 <= a.y0;
                    assert!(apart || a.x1 - a.x0 < 1.0 || b.x1 - b.x0 < 1.0, "{o:?}: {a:?} {b:?}");
                }
            }
            assert_eq!(Layout::tab_at(rects, rects[0].x1 + TAB_GAP / 2.0, rects[0].mid()), None);
            assert_eq!(Layout::tab_at(rects, 0.0, lay.title().mid()), None);
        }
        // At 1080p they take two lines; the list starts lower for each line.
        let fit = Layout::fit(0, 1.0);
        let mut rects = [Rect::default(); MAX_TABS];
        assert_eq!(fit.flow_tabs(&widths[..13], &mut rects), 2);
        assert_eq!(fit.with(2, false).list().y0 - fit.with(1, false).list().y0, TAB_LINE);
    }

    #[test]
    fn the_picture_measures_its_page_names_as_the_layout_did() {
        let mut m = model();
        let mut g = Cached::new(Boxes);
        m.tabs = (0..13)
            .map(|i| TabView {
                icon: 'a',
                letter: 'A',
                label: format!("Page name {i}"),
                about: String::new(),
            })
            .collect();
        for o in OUTPUTS {
            let fit = Layout::fit(out(o), 1.0);
            let lay = layout_for(fit, m.tabs.iter().map(|t| t.label.as_str()), false, &mut g);
            let mut rects = [Rect::default(); MAX_TABS];
            let (n, lines) = tab_rects(&lay, m.tabs.iter().map(|t| t.label.as_str()), &mut g, &mut rects);
            assert_eq!((n, lines), (13, lay.tab_lines), "{o:?}");
            assert!(lines > 1, "{o:?}");
            assert!(rects[..n].iter().all(|r| lay.tabs().holds(r)), "{o:?}");
        }
    }

    /// The quoted strings of a locale file, longest first.
    fn longest_strings(json: &str, take: usize) -> Vec<String> {
        let mut all = Vec::new();
        let mut chars = json.chars();
        while let Some(c) = chars.next() {
            if c != '"' {
                continue;
            }
            let mut s = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('n' | 't' | 'r') => s.push(' '),
                        Some(c) => s.push(c),
                        None => break,
                    },
                    c => s.push(c),
                }
            }
            all.push(s);
        }
        all.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
        all.truncate(take);
        all
    }

    /// A menu with `long` wherever a mod, a setting or a language can put text.
    fn crowded(lay: Layout, long: &[String], tabs: usize) -> Model {
        let text = |i: usize| long[i % long.len()].clone();
        let mut m = model();
        m.lay = lay;
        m.tabs = (0..tabs)
            .map(|i| TabView {
                icon: 'a',
                letter: 'A',
                label: if i == 1 { text(0) } else { format!("Page {i}") },
                about: text(1),
            })
            .collect();
        m.tab = 1;
        m.tab_at = 1.0;
        m.title = text(0);
        m.count = text(1);
        m.version = "v2.0.30".into();
        m.rows.clear();
        let controls = [
            Control::Header,
            Control::Switch,
            Control::Choice { n: 5, at: 2, slider: true },
            Control::Choice { n: 4, at: 1, slider: false },
            Control::Choice { n: 2, at: 1, slider: false },
            Control::Button,
            Control::Info,
        ];
        for (i, c) in controls.into_iter().cycle().take(40).enumerate() {
            let mut r = row(&text(i), c);
            r.value = text(i + 1);
            r.about = text(i + 2);
            r.notes = vec![text(i + 3)];
            r.pending = i % 3 == 0;
            r.star = i % 4 == 0;
            r.warn = i % 5 == 0;
            m.rows.push(r);
        }
        m.hints = (0..6)
            .map(|i| Hint {
                keys: vec![Cap::Key("Space".into()), Cap::Face(FaceButton::A)],
                label: text(i),
            })
            .collect();
        m.toasts = vec![
            ToastView { text: text(0), kind: ToastKind::Later, shown: 1.0 },
            ToastView { text: text(1), kind: ToastKind::Warn, shown: 1.0 },
        ];
        m
    }

    #[test]
    fn the_longest_text_of_every_language_stays_between_the_margins() {
        let locales = [
            include_str!("../../../../locales/ar.json"),
            include_str!("../../../../locales/de.json"),
            include_str!("../../../../locales/en.json"),
            include_str!("../../../../locales/es.json"),
            include_str!("../../../../locales/fr.json"),
            include_str!("../../../../locales/it.json"),
            include_str!("../../../../locales/pl.json"),
            include_str!("../../../../locales/pt-BR.json"),
            include_str!("../../../../locales/ru.json"),
            include_str!("../../../../locales/tr.json"),
            include_str!("../../../../locales/zh-CN.json"),
            include_str!("../../../../locales/zh-TW.json"),
        ];
        let mut g = Cached::new(Boxes);
        let mut sets: Vec<Vec<String>> = locales.iter().map(|l| longest_strings(l, 6)).collect();
        // And what no language has: one word with nowhere to break, and nothing at all.
        sets.push(vec!["W".repeat(400)]);
        sets.push(vec![String::new()]);
        for (i, long) in sets.iter().enumerate() {
            assert!(!long.is_empty());
            // Every output for the first language and the unbreakable word,
            // the smallest and the usual one for the rest.
            let every = i == 0 || i == locales.len();
            let sizes = OUTPUTS
                .into_iter()
                .map(|o| (o, 1.0))
                .chain([((800, 600), 1.0), ((1920, 1080), 1.5)])
                .filter(|(o, scale)| every || (*scale == 1.0 && matches!(o.1, 720 | 1080)));
            for (o, scale) in sizes {
                let fit = Layout::fit(out(o), scale);
                for card in [false, true] {
                    let mut m = crowded(fit, long, 13);
                    m.lay = layout_for(fit, m.tabs.iter().map(|t| t.label.as_str()), card, &mut g);
                    m.card = card.then(|| Card {
                        fps: Some(143.6),
                        history: vec![60.0, 144.0, 120.0],
                        lines: (0..4).map(|i| (long[i % long.len()].clone(), long[0].clone())).collect(),
                    });
                    let mut base = None;
                    // A switch, an info row and a heading chosen, and the list scrolled;
                    // with the card and on the largest output, the first alone.
                    let all = [(1, 0.0), (6, 0.0), (0, 0.0), (30, 20.0)];
                    let rows = if card || o.1 > 1440 { &all[..1] } else { &all[..] };
                    for &(sel, scroll) in rows {
                        m.sel = sel;
                        m.sel_at = sel as f32;
                        m.scroll = scroll;
                        let (px, _) = render(&m, &mut g, &mut base);
                        let (l, r) = px.lettered.expect("some text");
                        let k = m.lay.k;
                        // A letter's box may round a pixel past its measure.
                        let (left, right) = ((M * k).floor() as i32 - 1, ((m.lay.w() - M) * k).ceil() as i32 + 2);
                        assert!(
                            l >= left && r <= right,
                            "{o:?} at {scale}, row {sel}: text from {l} to {r}, room {left} to {right}: {:?}",
                            long[0].chars().take(40).collect::<String>()
                        );
                    }
                }
            }
        }
        // The notices shown while the menu is closed keep to their own picture.
        for long in &sets {
            let toasts = [ToastView { text: long[0].clone(), kind: ToastKind::Info, shown: 1.0 }];
            for k in [0.65, 1.0, 1.6] {
                let (w, _, _) = paint_toasts(&toasts, k, (AMBER, AMBER), &mut g).unwrap();
                assert!(w as f32 <= (560.0 + TOAST_INSET + 2.0 * TOAST_PAD) * k + 2.0, "{w} at {k}");
            }
        }
    }

    #[test]
    fn a_word_wider_than_the_room_is_cut_into_lines_that_fit() {
        let mut g = Cached::new(Boxes);
        let f = font(Face::Body, 10.0, 1.0);
        let lines = wrap(&mut g, &format!("see {} now", "x".repeat(50)), f, 120.0);
        assert!(lines.len() >= 3, "{lines:?}");
        assert!(lines.iter().all(|l| g.width(l, f) <= 120.0), "{lines:?}");
        assert_eq!(lines.concat().replace(' ', "").len(), 3 + 50 + 3);
        assert_eq!(wrap(&mut g, "two words", f, 120.0), ["two words"]);
    }

    #[test]
    fn text_that_fits_is_not_copied_and_text_that_does_not_ends_in_an_ellipsis() {
        let mut g = Cached::new(Boxes);
        let f = font(Face::Body, 10.0, 1.0);
        assert!(matches!(fitted(&mut g, "Short", f, 100.0), std::borrow::Cow::Borrowed("Short")));
        let cut = fitted(&mut g, "A long label that cannot fit", f, 100.0);
        assert!(cut.ends_with('…') && g.width(&cut, f) <= 100.0, "{cut}");
        assert_eq!(fitted(&mut g, "Anything", f, 1.0), "");
        let caps = caps_fitted(&mut g, "A long heading that cannot fit", f, 100.0);
        assert!(caps.ends_with('…') && g.caps_width(&caps, f) <= 100.0, "{caps}");
    }

    #[test]
    fn spaced_capitals_are_wider_by_their_spacing_and_made_once() {
        let mut g = Cached::new(Boxes);
        let f = font(Face::Title, 10.0, 1.0);
        // Four letters of 6, three gaps of 1.1.
        assert!((g.caps_width("Mods", f) - (24.0 + 3.3)).abs() < 0.01);
        let m = g.caps_mask("Mods", f).unwrap();
        assert!(m.w >= 27 && m.h == 10);
        assert!(std::rc::Rc::ptr_eq(&m, &g.caps_mask("Mods", f).unwrap()));
        // Capitals whatever the case, and not the plain text's mask.
        assert_eq!(g.caps_width("mods", f), g.caps_width("MODS", f));
        assert!(g.mask("Mods", f).unwrap().w < m.w);
        // A script that joins its letters is written whole, in capitals where it has them.
        assert!(!spaceable("إعدادات") && spaceable("GG Mod — 2 × …"));
        assert_eq!(g.caps_width("état", f), 4.0 * 6.0);
        assert_eq!(g.caps_width("", f), 0.0);
        assert!(g.caps_mask("  ", f).is_none() && g.caps_mask("  ", f).is_none());
    }

    /// A picture over a backdrop like a game's frame, where the overlay puts it, as a PNG.
    #[cfg(windows)]
    fn png_on_output((ow, oh): (u32, u32), (x0, y0): (u32, u32), w: u32, h: u32, px: &[[u8; 4]]) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((ow * oh * 3) as usize);
        for y in 0..oh {
            for x in 0..ow {
                // Sky into road, with a few bright bands.
                let t = y as f32 / oh as f32;
                let band = if (x / 48 + y / 48) % 2 == 0 { 10.0 } else { 0.0 };
                let bg = [90.0 + 60.0 * (1.0 - t) + band, 110.0 + 30.0 * (1.0 - t) + band, 150.0 - 70.0 * t + band];
                let p = if x >= x0 && x < x0 + w && y >= y0 && y < y0 + h {
                    px[((y - y0) * w + (x - x0)) as usize]
                } else {
                    [0; 4]
                };
                let a = f32::from(p[3]) / 255.0;
                for c in 0..3 {
                    rgb.push((bg[c] * (1.0 - a) + f32::from(p[c]) * a).round().clamp(0.0, 255.0) as u8);
                }
            }
        }
        larp_core::png::encode_rgb8(ow, oh, &rgb).expect("a PNG")
    }

    /// The two menus drawn with this machine's fonts at a few moments of
    /// their motion, on outputs of several sizes, written as PNGs into the
    /// folder named by `LARPCITY_PREVIEW_GG_OUT` (the temp folder's
    /// `gg-preview` without it), to look at them:
    /// `cargo test -p larp-hle -- --ignored sample_menus`.
    #[cfg(windows)]
    #[test]
    #[ignore = "writes pictures to look at"]
    fn sample_menus() {
        let dir = std::env::var_os("LARPCITY_PREVIEW_GG_OUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("gg-preview"));
        std::fs::create_dir_all(&dir).unwrap();
        let Some(gdi) = super::super::gdi::Gdi::new(false) else {
            panic!("no GDI device context");
        };
        let mut g = Cached::new(gdi);
        let tab = |label: &str| TabView {
            icon: 'a',
            letter: 'A',
            label: label.into(),
            about: format!("What {label} holds."),
        };
        let mut engine = model();
        engine.tabs = ["Home", "Visuals", "Performance", "Camera & driving", "Controller", "Overlay", "Favorites", "Mods", "GG settings"]
            .iter()
            .map(|l| tab(l))
            .collect();
        engine.tab = 1;
        engine.tab_at = 1.0;
        engine.title = "Visuals".into();
        engine.count = "9 settings".into();
        engine.version = "v2.0.30".into();
        let mut rows = Vec::new();
        for (label, control, value) in [
            ("Upscaler", Control::Choice { n: 4, at: 1, slider: false }, "FSR 4"),
            ("Sharpness", Control::Choice { n: 11, at: 6, slider: true }, "0.6"),
            ("Motion blur", Control::Switch, "Off"),
            ("Ray-traced reflections", Control::Switch, "On"),
            ("Shadow quality", Control::Choice { n: 4, at: 3, slider: false }, "Ultra"),
            ("Field of view", Control::Choice { n: 21, at: 12, slider: true }, "72"),
            ("Film grain", Control::Switch, "Off"),
            ("Open the F10 settings", Control::Button, "Open"),
            ("Graphics card", Control::Info, "Radeon RX 9070 XT"),
        ] {
            let mut r = row(label, control);
            r.value = value.into();
            r.knob = if value == "On" { 1.0 } else { 0.0 };
            rows.push(r);
        }
        rows[4].pending = true;
        rows[1].star = true;
        engine.rows = rows;
        engine.sel = 1;
        engine.sel_at = 1.0;
        engine.toasts.clear();
        engine.hints = ["Move", "Change", "Default", "Pin", "Close"]
            .iter()
            .zip([&["↑", "↓"][..], &["←", "→"], &["Space"], &["F"], &["F11"]])
            .map(|(label, keys)| Hint {
                keys: keys.iter().map(|k| Cap::Key((*k).into())).collect(),
                label: (*label).into(),
            })
            .collect();

        let mut home = engine.clone();
        home.tab = 0;
        home.tab_at = 0.0;
        home.title = "Home".into();
        home.card = Some(Card {
            fps: Some(143.6),
            history: (0..60).map(|i| 120.0 + 30.0 * ((i as f32) * 0.4).sin()).collect(),
            lines: vec![
                ("Output".into(), "2560 × 1440".into()),
                ("Upscaler".into(), "FSR 4".into()),
                ("Frame gen".into(), "2x".into()),
                ("Ray tracing".into(), "Reflections".into()),
            ],
        });

        let mut mods = engine.clone();
        mods.theme = Theme::Mod;
        mods.side = 1;
        mods.tabs = ["Quick", "Player", "Vehicle", "Weapons", "Teleport", "World", "Fun", "Missions", "Photo", "Benchmark", "Addons", "Mods", "Settings"]
            .iter()
            .map(|l| tab(l))
            .collect();
        mods.tab = 11;
        mods.tab_at = 11.0;
        mods.title = "Mods".into();
        mods.count = "1 change waits for the next start".into();
        let mut rows = Vec::new();
        let mut head = row("In your mods folder", Control::Header);
        head.value = "3 on  ·  1 off".into();
        rows.push(head);
        for (label, on, pending, warn) in [
            ("GG-Extras.asi", true, false, false),
            ("Kerosene.asi", true, false, false),
            ("PalmMenu.asi", false, true, true),
            ("nocrashcam.asi", true, false, false),
        ] {
            let mut r = row(label, Control::Switch);
            r.knob = if on { 1.0 } else { 0.0 };
            r.pending = pending;
            r.warn = warn;
            r.live = false;
            r.about = "On now, off at the next start. The launcher makes the change when the game has closed: a mod cannot be taken out of or put into a running game.".into();
            r.notes = vec!["On trial: 1 of 2 clean runs. A crash with it on turns it off.".into()];
            rows.push(r);
        }
        let mut head = row("Ready to add", Control::Header);
        head.value = "from the extras folder".into();
        rows.push(head);
        let mut add = row("Achievements.dll", Control::Button);
        add.value = "Add".into();
        add.live = false;
        rows.push(add);
        mods.rows = rows;
        mods.sel = 3;
        mods.sel_at = 3.0;
        mods.toasts = vec![ToastView {
            text: "PalmMenu.asi turns off at the next start".into(),
            kind: ToastKind::Later,
            shown: 1.0,
        }];
        mods.hints.last_mut().unwrap().keys = vec![Cap::Key("F9".into())];

        // A long page of a mod's own: every control, long names, scrolled.
        let mut long = mods.clone();
        long.tab = 10;
        long.tab_at = 10.0;
        long.title = "Addons".into();
        long.count = "38 controls".into();
        long.toasts.clear();
        long.rows.clear();
        for i in 0..40 {
            let mut r = match i % 8 {
                0 => {
                    let mut h = row(&format!("A mod with quite a long name, number {}", i / 8 + 1), Control::Header);
                    h.value = "v1.2".into();
                    h
                }
                1 | 5 => row("Infinite ammunition for every weapon you carry", Control::Switch),
                2 => row("Time of day", Control::Choice { n: 24, at: 9, slider: true }),
                3 => row("Weather", Control::Choice { n: 6, at: 2, slider: false }),
                4 => row("Spawn the last vehicle", Control::Button),
                6 => row("Position", Control::Info),
                _ => row("Traffic density", Control::Choice { n: 11, at: 3, slider: true }),
            };
            r.value = match i % 8 {
                0 => r.value,
                2 => "09:00".into(),
                3 => "Thunderstorm".into(),
                4 => "Spawn".into(),
                6 => "1204.5, -388.2, 14.0".into(),
                7 => "30%".into(),
                _ => "On".into(),
            };
            r.knob = if i % 8 == 5 { 0.0 } else { 1.0 };
            r.fill = 0.3;
            r.warn = i % 8 == 5;
            r.dim = i % 16 == 3;
            r.star = i % 8 == 2;
            r.about = "A description a mod wrote for its own control, long enough to take a few lines here so that the way they wrap and where they end can be seen, and then a little more to pass the last line.".into();
            long.rows.push(r);
        }
        long.sel = 26;
        long.sel_at = 26.0;

        let outputs = [("1080", (1920u32, 1080u32)), ("1440", (2560, 1440))];
        let mut shots: Vec<(String, (u32, u32), Model)> = Vec::new();
        for (res, o) in outputs.into_iter().chain([("720", (1280, 720)), ("2160", (3840, 2160)), ("uw", (3440, 1440))]) {
            let main = matches!(res, "1080" | "1440");
            for (name, m) in [("engine", &engine), ("engine-home", &home), ("mod", &mods), ("mod-long", &long)] {
                if !main && !matches!(name, "engine" | "mod-long") {
                    continue;
                }
                let mut m = m.clone();
                let fit = Layout::fit(out(o), 1.0);
                m.lay = layout_for(fit, m.tabs.iter().map(|t| t.label.as_str()), m.card.is_some(), &mut g);
                if name == "mod-long" {
                    m.scroll = super::super::scroll_target(m.sel, m.rows.len(), m.lay.visible_rows() as f32, 0.0);
                }
                shots.push((format!("{name}-{res}-open"), o, m.clone()));
                if !main || name == "engine-home" {
                    continue;
                }
                let mut opening = m.clone();
                opening.open = 0.45;
                shots.push((format!("{name}-{res}-opening"), o, opening));
                if name != "mod-long" {
                    let mut sliding = m.clone();
                    sliding.sel += 2;
                    sliding.sel_at = m.sel_at + 0.8;
                    sliding.rows[m.sel].flash = 0.7;
                    sliding.tab_at -= 0.4;
                    shots.push((format!("{name}-{res}-moving"), o, sliding));
                }
            }
        }
        // The size preference at its largest, the left side for GG Mod, and the middle.
        let mut big = mods.clone();
        big.lay = layout_for(Layout::fit(out((1920, 1080)), 1.5), big.tabs.iter().map(|t| t.label.as_str()), false, &mut g);
        shots.push(("mod-1080-size150".into(), (1920, 1080), big));
        let mut middle = engine.clone();
        middle.side = 2;
        middle.lay = layout_for(Layout::fit(out((1920, 1080)), 1.0), middle.tabs.iter().map(|t| t.label.as_str()), false, &mut g);
        shots.push(("engine-1080-middle".into(), (1920, 1080), middle));
        let at_1080 = |m: &mut Model, g: &mut Cached<_>| {
            let card = m.card.is_some();
            m.lay = layout_for(Layout::fit(out((1920, 1080)), 1.0), m.tabs.iter().map(|t| t.label.as_str()), card, g);
        };
        // The pointer on a row below the chosen one and on a page's name.
        let mut hover = engine.clone();
        hover.hover_row = Some(4);
        hover.hover_tab = Some(3);
        at_1080(&mut hover, &mut g);
        shots.push(("mouse-hover".into(), (1920, 1080), hover));
        // Favorites: rows pinned from other pages, each with its star.
        let mut favs = engine.clone();
        favs.tab = 6;
        favs.tab_at = 6.0;
        favs.title = "Favorites".into();
        favs.count = "4 settings".into();
        favs.rows = engine.rows.iter().take(6).step_by(2).cloned().chain([engine.rows[1].clone()]).collect();
        for r in &mut favs.rows {
            r.star = true;
        }
        favs.sel = 0;
        favs.sel_at = 0.0;
        at_1080(&mut favs, &mut g);
        shots.push(("favourites".into(), (1920, 1080), favs));
        // GG Mod searching every page for what is typed.
        let mut search = mods.clone();
        search.title = "Search: speed".into();
        search.count = "3 found".into();
        search.toasts.clear();
        search.rows = [
            ("Vehicle top speed", Control::Choice { n: 6, at: 2, slider: true }, "150%"),
            ("Game speed", Control::Choice { n: 5, at: 2, slider: true }, "1x"),
            ("Walk speed", Control::Choice { n: 5, at: 1, slider: true }, "0.5x"),
        ]
        .into_iter()
        .map(|(label, control, value)| {
            let mut r = row(label, control);
            r.value = value.into();
            r.fill = 0.4;
            r
        })
        .collect();
        search.sel = 1;
        search.sel_at = 1.0;
        search.hints = [("Move", &["↑", "↓"][..]), ("Change", &["←", "→"]), ("End search", &["Esc"])]
            .into_iter()
            .map(|(label, keys)| Hint { keys: keys.iter().map(|k| Cap::Key((*k).into())).collect(), label: label.into() })
            .collect();
        at_1080(&mut search, &mut g);
        shots.push(("search".into(), (1920, 1080), search));
        // Glass opacity at 80%.
        let mut glass = engine.clone();
        glass.opacity = 0.8;
        at_1080(&mut glass, &mut g);
        shots.push(("opacity-80".into(), (1920, 1080), glass));
        for (name, o, m) in &shots {
            let mut base = None;
            let (w, h, px) = paint(m, &mut g, &mut base);
            let at = match m.side {
                0 => (0, 0),
                1 => (o.0 - w, 0),
                _ => ((o.0 - w) / 2, 0),
            };
            std::fs::write(dir.join(format!("{name}.png")), png_on_output(*o, at, w, h, &px)).unwrap();
        }
        // The notices while the menu is closed.
        let (w, h, px) = paint_toasts(&mods.toasts, 1.0, mods.accent, &mut g).unwrap();
        std::fs::write(dir.join("notice-1080.png"), png_on_output((1920, 1080), ((1920 - w) / 2, 40), w, h, &px)).unwrap();
        // A mod's prompt under one.
        let mut strip = mods.toasts.clone();
        strip.extend(super::super::prompt::sample());
        let (w, h, px) = paint_toasts(&strip, 1.0, mods.accent, &mut g).unwrap();
        std::fs::write(dir.join("prompt-1080.png"), png_on_output((1920, 1080), ((1920 - w) / 2, 40), w, h, &px)).unwrap();
    }

    #[test]
    fn rows_follow_the_panel_in_one_after_the_other_and_all_are_in_once_it_is_open() {
        for slot in 0..20 {
            assert_eq!(row_reveal(1.0, slot), 1.0);
            assert_eq!(row_reveal(0.0, slot), 0.0);
            let mut was = 0.0;
            for step in 0..=20 {
                let r = row_reveal(step as f32 / 20.0, slot);
                assert!((0.0..=1.0).contains(&r) && r >= was, "slot {slot} step {step}");
                was = r;
            }
        }
        assert!(row_reveal(0.6, 0) > row_reveal(0.6, 3), "the first row leads");
        assert_eq!(row_reveal(0.6, 8), row_reveal(0.6, 30), "the delay has an end");
        assert!(row_reveal(0.97, 30) > 0.0, "the last rows still come in before the end");
    }

    #[test]
    fn the_highlight_reaches_towards_the_row_it_glides_to_and_rests_one_row_tall() {
        assert_eq!(highlight_span(2.0, 2, true), (2.0, 2.0));
        assert_eq!(highlight_span(2.01, 2, true), (2.01, 2.01));
        // Going down: the bottom leads. Going up: the top.
        let (top, bottom) = highlight_span(2.0, 3, true);
        assert_eq!(top, 2.0);
        assert!((bottom - 2.3).abs() < 1e-5);
        let (top, bottom) = highlight_span(3.0, 2, true);
        assert!((top - 2.7).abs() < 1e-5);
        assert_eq!(bottom, 3.0);
        // From the last row round to the first: never more than half a row.
        assert_eq!(highlight_span(11.0, 0, true), (10.5, 11.0));
        // With the animations off it is one row tall wherever it is.
        assert_eq!(highlight_span(2.4, 3, false), (2.4, 2.4));
    }

    #[test]
    fn a_changed_value_ticks_up_into_place_and_stays_put_without_motion() {
        assert_eq!(value_tick(0.0, true), (0.0, 1.0));
        assert_eq!(value_tick(1.0, true), (6.0, 0.3));
        assert_eq!(value_tick(0.6, true), (0.0, 1.0), "in place well before the glow ends");
        let mut was = (6.0, 0.3);
        for step in (0..=10).rev() {
            let now = value_tick(step as f32 / 10.0, true);
            assert!(now.0 <= was.0 && now.1 >= was.1);
            was = now;
        }
        for flash in [0.0, 0.5, 1.0] {
            assert_eq!(value_tick(flash, false), (0.0, 1.0));
        }
    }

    #[test]
    fn the_pages_place_is_written_without_a_string() {
        let mut buf = [0u8; 7];
        assert_eq!(page_of(&mut buf, 3, 7), "3 / 7");
        assert_eq!(page_of(&mut buf, 12, 13), "12 / 13");
        assert_eq!(page_of(&mut buf, 1, 1), "1 / 1");
        assert_eq!(page_of(&mut buf, 0, 0), "0 / 0");
        assert_eq!(page_of(&mut buf, 250, 1000), "99 / 99");
    }

    #[test]
    fn at_rest_the_picture_is_the_same_with_the_animations_on_or_off() {
        let mut m = model();
        let mut g = Cached::new(Boxes);
        let (mut base, mut base2) = (None, None);
        let (_, _, moving) = paint(&m, &mut g, &mut base);
        m.motion = false;
        let (_, _, still) = paint(&m, &mut g, &mut base2);
        assert!(moving == still);
        // Mid-way they differ only with motion: off, a change shows at once.
        m.sel_at = 0.4;
        m.rows[0].flash = 1.0;
        let (_, _, off) = paint(&m, &mut g, &mut base);
        m.motion = true;
        let (_, _, on) = paint(&m, &mut g, &mut base);
        assert!(on != off);
    }

    #[test]
    fn the_row_and_page_name_under_the_pointer_are_lit_and_the_chosen_row_is_left_as_it_is() {
        let mut m = model();
        let mut g = Cached::new(Boxes);
        let mut base = None;
        let lay = m.lay;
        let (w, _, plain) = paint(&m, &mut g, &mut base);
        // A pixel in row 0's ground, left of its text, and in row 2's.
        let at = |row: usize| {
            let r = lay.row(row as f32, 0.0);
            let (x, y) = ((r.x0 + 8.0) * lay.k, (r.y0 + 4.0) * lay.k);
            y as usize * w as usize + x as usize
        };
        m.hover_row = Some(0);
        let (_, _, lit) = paint(&m, &mut g, &mut base);
        assert!(lit[at(0)] != plain[at(0)], "the row under the pointer is lit");
        assert_eq!(lit[at(2)], plain[at(2)], "the others are not");
        // The chosen row keeps its own highlight; past the end, nothing.
        m.hover_row = Some(m.sel);
        assert!(paint(&m, &mut g, &mut base).2 == plain);
        m.hover_row = Some(99);
        assert!(paint(&m, &mut g, &mut base).2 == plain);
        m.hover_row = None;
        m.hover_tab = Some(1);
        assert!(paint(&m, &mut g, &mut base).2 != plain, "the page name under it brightens");
    }

    #[test]
    fn the_header_names_the_page_keys_only_when_they_are_given_and_fit() {
        let mut m = model();
        let mut g = Cached::new(Boxes);
        let mut base = None;
        let (_, _, with) = paint(&m, &mut g, &mut base);
        m.page_hint = None;
        let (_, _, without) = paint(&m, &mut g, &mut base);
        assert!(with != without);
        // A name as wide as the line leaves them no room: nothing is drawn over it.
        m.title = "x".repeat(60);
        let (_, _, crowded) = paint(&m, &mut g, &mut base);
        m.page_hint = model().page_hint;
        let (_, _, crowded_with) = paint(&m, &mut g, &mut base);
        assert!(crowded == crowded_with);
    }

    #[test]
    fn the_picture_is_the_whole_panel_from_corner_to_corner_in_the_launchers_ground() {
        let mut m = model();
        m.opacity = 1.0;
        m.rows.clear();
        m.toasts.clear();
        let mut g = Cached::new(Boxes);
        let mut base = None;
        let (w, h, px) = paint(&m, &mut g, &mut base);
        assert_eq!((w, h), (538, 1080));
        assert_eq!(px.len(), (w * h) as usize);
        // No shadow, no rounded corners: the corners are the panel's.
        for (x, y) in [(1, 0), (1, h - 1), (w - 2, 0)] {
            assert_eq!(px[(y * w + x) as usize][3], 255, "{x},{y}");
        }
        // The list's empty room is the launcher's near black, the footer a shade raised.
        let at = |x: u32, y: u32| px[(y * w + x) as usize];
        assert_eq!(at(w / 2, 600), [BG.0, BG.1, BG.2, 255]);
        assert_eq!(at(w / 2, h - 4), [PANEL.0, PANEL.1, PANEL.2, 255]);
        // Docked left, the edge beside the game is the right one.
        assert_eq!(at(w - 1, 600), [EDGE.0, EDGE.1, EDGE.2, 255]);
        assert_eq!(at(0, 600), [BG.0, BG.1, BG.2, 255]);
        m.side = 1;
        let (_, _, px) = paint(&m, &mut g, &mut base);
        assert_eq!(px[(600 * w) as usize], [EDGE.0, EDGE.1, EDGE.2, 255]);
        // The opacity preference is the ground's alpha.
        m.opacity = 0.8;
        let (_, _, px) = paint(&m, &mut g, &mut base);
        assert_eq!(px[(600 * w + w / 2) as usize][3], 204);
    }

    #[test]
    fn the_accent_is_one_flat_colour_wherever_it_shows() {
        let mut m = model();
        m.opacity = 1.0;
        m.toasts.clear();
        m.accent = ((10, 200, 30), (200, 10, 30));
        let mut g = Cached::new(Boxes);
        let (w, _, px) = paint(&m, &mut g, &mut None);
        // The highlight's bar at the chosen row's left: the first colour, all the way down.
        let r = m.lay.row(1.0, 0.0);
        for y in [r.y0 + 2.0, r.mid(), r.y1 - 4.0] {
            assert_eq!(px[(y as u32 * w + 1) as usize], [10, 200, 30, 255], "at {y}");
        }
        // The second colour is nowhere: nothing is a gradient.
        assert!(!px.iter().any(|p| p[0] > 150 && p[1] < 60 && p[2] < 80));
    }

    #[test]
    fn a_closed_menu_paints_nothing_and_an_opening_one_slides_in_from_its_edge() {
        let mut m = model();
        let mut g = Cached::new(Boxes);
        let mut base = None;
        m.open = 0.0;
        let (w, h, px) = paint(&m, &mut g, &mut base);
        assert!(px.iter().all(|p| p[3] == 0));
        let alpha_at = |px: &[[u8; 4]], x: u32| px[(h / 2 * w + x) as usize][3];
        // Docked left it comes from the left: its far side is still clear half way.
        m.open = 0.2;
        let (_, _, half) = paint(&m, &mut g, &mut base);
        assert!(alpha_at(&half, 2) > 0 && alpha_at(&half, w - 2) == 0);
        // Docked right, from the right.
        m.side = 1;
        let (_, _, half) = paint(&m, &mut g, &mut base);
        assert!(alpha_at(&half, w - 2) > 0 && alpha_at(&half, 2) == 0);
        // In the middle it stays where it is and fades in.
        m.side = 2;
        let (_, _, half) = paint(&m, &mut g, &mut base);
        m.open = 1.0;
        let (_, _, full) = paint(&m, &mut g, &mut base);
        assert!(alpha_at(&half, w / 2) > 0 && alpha_at(&half, w / 2) < alpha_at(&full, w / 2));
        // Open, every side shows the whole panel.
        for side in 0..3 {
            m.side = side;
            let (_, _, full) = paint(&m, &mut g, &mut base);
            assert!(alpha_at(&full, 2) > 200 && alpha_at(&full, w - 2) > 200);
        }
    }

    #[test]
    fn the_base_is_kept_until_the_layout_the_accent_the_menu_or_the_side_changes() {
        let mut m = model();
        let mut g = Cached::new(Boxes);
        let mut base = None;
        paint(&m, &mut g, &mut base);
        let first = base.as_ref().map(|b| b.key);
        m.sel = 0;
        m.open = 0.5;
        paint(&m, &mut g, &mut base);
        assert_eq!(base.as_ref().map(|b| b.key), first);
        let changes: [fn(&mut Model); 5] = [
            |m| m.accent = ((124, 58, 237), (236, 72, 153)),
            |m| m.theme = Theme::Mod,
            |m| m.side = 1,
            |m| m.lay = m.lay.with(2, false),
            |m| m.lay = Layout::fit((2560u64 << 32) | 1440, 1.0),
        ];
        for change in changes {
            let mut m = model();
            change(&mut m);
            paint(&m, &mut g, &mut base);
            assert_ne!(base.as_ref().map(|b| b.key), first);
        }
    }

    #[test]
    fn the_two_menus_differ_by_their_name_alone() {
        let mut m = model();
        let mut g = Cached::new(Boxes);
        let (w, _, engine) = paint(&m, &mut g, &mut None);
        m.theme = Theme::Mod;
        let (_, _, modded) = paint(&m, &mut g, &mut None);
        assert!(engine != modded);
        // Below the header they are the same picture.
        let from = (HEADER_H as u32 + 1) * w;
        assert!(engine[from as usize..] == modded[from as usize..]);
    }

    #[test]
    fn toasts_alone_make_a_small_picture_and_none_make_none() {
        let mut g = Cached::new(Boxes);
        assert!(paint_toasts(&[], 1.0, ((255, 0, 0), (0, 0, 255)), &mut g).is_none());
        let t = [ToastView {
            text: "GG Engine: press F11".into(),
            kind: ToastKind::Info,
            shown: 1.0,
        }];
        let (w, h, px) = paint_toasts(&t, 1.0, ((255, 0, 0), (0, 0, 255)), &mut g).unwrap();
        assert!(w < 800 && h < 120);
        assert_eq!(px.len(), (w * h) as usize);
        assert!(px.iter().any(|p| p[3] > 200));
        // One gone is left out; all gone is no picture.
        let gone = [ToastView { shown: 0.0, ..t[0].clone() }];
        assert!(paint_toasts(&gone, 1.0, (AMBER, AMBER), &mut g).is_none());
    }

    /// Letters drawn in the library's font carry a dark edge (`Mask::halo`, empty when the
    /// shadow is off): drawn under a light ink around the letters, never under a dark one.
    #[test]
    fn a_mask_with_a_halo_puts_a_dark_edge_under_light_letters_only() {
        // One letter pixel in the middle of a 3 x 3 box, the halo all around it.
        let mut cov = vec![0u8; 9];
        cov[4] = 255;
        let m = Mask { w: 3, h: 3, left: 0, center: 1.5, cov, halo: vec![200; 9] };
        let mut p = Px::new(3, 3);
        p.stamp(&m, 0.0, 1.5, Ink::Solid((255, 255, 255)), 1.0);
        let out = p.finish(1.0);
        assert_eq!(out[4], [255, 255, 255, 255], "the letter over its edge");
        assert!(out[0][3] > 150 && out[0][0] < 40, "a dark edge around it: {:?}", out[0]);
        let mut p = Px::new(3, 3);
        p.stamp(&m, 0.0, 1.5, Ink::Solid((20, 10, 30)), 1.0);
        assert_eq!(p.finish(1.0)[0][3], 0, "no edge under dark letters");
        let bare = Mask { halo: Vec::new(), ..m };
        let mut p = Px::new(3, 3);
        p.stamp(&bare, 0.0, 1.5, Ink::Solid((255, 255, 255)), 1.0);
        assert_eq!(p.finish(1.0)[0][3], 0, "no halo, no edge");
    }

    #[test]
    fn straight_alpha_round_trips_a_solid_colour() {
        let mut p = Px::new(4, 4);
        p.rrect(0.0, 0.0, 4.0, 4.0, 0.0, Ink::Solid((200, 100, 50)), 0.5);
        let out = p.finish(1.0);
        assert_eq!(out[5], [200, 100, 50, 128]);
        // A box set, not blended: what was there is gone.
        p.set(0, 0, 4, 2, (10, 20, 30), 1.0);
        p.set(-3, 3, 9, 9, (10, 20, 30), 0.0);
        let out = p.finish(1.0);
        assert_eq!((out[5], out[9], out[13]), ([10, 20, 30, 255], [200, 100, 50, 128], [0, 0, 0, 0]));
    }
}
