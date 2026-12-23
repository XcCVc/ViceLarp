//! The Play page's first screen in Glass. The skyline (`ui::skyline`)
//! fills the page edge to edge, drawn at its size and still unless the
//! window is in use; the backdrop is not drawn behind it. Over it, the
//! page's one focal point at the bottom left: the game's state, large, one
//! quiet line and Play (Resume and Prepare shaders when they apply, Safe
//! mode quiet beside it). Along the foot, the ready checks in one strip; at
//! the right, a glass panel with what the next start will be and the last
//! run kept; at the top left, the newest notice. The night along the scene's
//! foot keeps every word over it at 4.5:1 whatever the sky (the tests below).
//! The page goes on under it in the usual column, its top showing at the
//! foot of the window.
//!
//! Where each part stands is [`arrange`], a pure function of the page's
//! size and what the parts need, tested over many sizes.

use eframe::egui::{self, Align, Align2, Color32, Id, Label, Layout, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};

use super::super::{App, Page, anim, pages, playnotices, short_controls, widgets as classic};
use super::depth::{self, Tilt};
use super::hero::{self, Action, Look};
use super::play::{self, Do, READY, ReadyRow};
use super::tokens::*;
use super::widgets::{self as glass, Status};
use super::framepath;
use crate::{fmt, motion};

/// How much of the next section shows at the first screen's foot, so the
/// page is seen to go on.
pub const PEEK: f32 = 60.0;
/// The panel at the right, and the page's width from which it stands
/// there (under it, it goes below the first screen).
pub const PANEL_W: f32 = 380.0;
pub const PANEL_FROM: f32 = 1180.0;
/// The notices' card at the top left, at most this wide.
pub const NOTICE_W: f32 = 520.0;
/// The strip of ready checks along the foot.
pub const STRIP_H: f32 = 52.0;
/// The state's words, and Play: the page's one focal point.
pub const STATE_FONT: f32 = 44.0;
pub const PLAY: Vec2 = vec2(280.0, 64.0);
pub const PLAY_FONT: f32 = 20.0;
/// The other buttons, quieter, beside it.
pub const SMALL_H: f32 = 44.0;
pub const SMALL_FONT: f32 = 15.0;
/// The words and the buttons run at most this wide.
const BLOCK_W: f32 = 640.0;
const BUTTON_GAP: f32 = 12.0;
const ROW_GAP: f32 = 10.0;
/// Between the words and the buttons, and between the buttons (and the
/// panel) and the strip.
const WORDS_GAP: f32 = 22.0;
const ABOVE_STRIP: f32 = 28.0;

/// The night along the scene's foot, whole under the words and the buttons:
/// how dark it is there, how far over them it rises, how far past them it
/// thins out, and how much of it is left along the rest of the foot. One
/// dusk over the whole width (a dark patch round the words had edges to see).
pub const WORDS_SCRIM: f32 = 0.82;
pub const WORDS_RISE: f32 = 230.0;
pub const WORDS_FADE: f32 = 620.0;
pub const FOOT_LEFT: f32 = 0.34;
/// The glass under the panel's words, the strip's and the notices'.
pub const PANEL_GROUND: f32 = 0.82;
pub const STRIP_GROUND: f32 = 0.8;
pub const NOTICE_GROUND: f32 = 0.86;
// ---------------------------------------------------------------- layout ---

fn ago(ui: &mut Ui, ended: u64) {
    ui.label(RichText::new(fmt::ago(ended, fmt::now())).font(body(FOOTNOTE)).color(TEXT_2));
}

/// The page's margin over the scene: wider once the panel stands beside.
pub fn margin(page_w: f32) -> f32 {
    if page_w >= PANEL_FROM { 56.0 } else { GUTTER }
}

/// Where the column under the first screen stands, as (left, width) from
/// the page's gutter: under the state's words, so what comes after the
/// scene goes on down the same line (`centred` is where other pages
/// have it; only its width is kept).
pub fn column(page_w: f32, centred: (f32, f32)) -> (f32, f32) {
    let left = margin(page_w) - GUTTER;
    (left, centred.1.min(page_w - GUTTER - margin(page_w)))
}

/// How wide the state's words and the buttons may run.
pub fn block_w(page_w: f32) -> f32 {
    (page_w - 2.0 * margin(page_w)).clamp(0.0, BLOCK_W)
}

/// What the parts need: the height of the state's words (at
/// [`block_w`]), of the buttons' rows, and of the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Need {
    pub words_h: f32,
    pub buttons_h: f32,
    pub panel_h: f32,
}

/// Where the first screen's parts stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// The whole first screen: the scene, edge to edge.
    pub scene: Rect,
    /// The room at the top left for the notices (may be none).
    pub notice: Rect,
    pub words: Rect,
    pub buttons: Rect,
    pub strip: Rect,
    /// The panel at the right; none when it goes below.
    pub panel: Option<Rect>,
}

/// The first screen of a page `page` (its width, the window's height): the
/// scene all of it but the peek at its foot, the strip along its foot, the
/// buttons resting on it at the left with the words over them, the panel
/// resting on it at the right where there is room, and the notices' room
/// at the top left down to the words.
pub fn arrange(page: Rect, need: Need) -> Screen {
    let m = margin(page.width());
    let scene = Rect::from_min_size(page.min, vec2(page.width(), (page.height() - PEEK).max(0.0)));
    let strip = Rect::from_min_max(pos2(scene.left(), scene.bottom() - STRIP_H), scene.max);
    let w = block_w(page.width());
    let left = scene.left() + m;
    let foot = strip.top() - ABOVE_STRIP;
    let buttons = Rect::from_min_size(pos2(left, foot - need.buttons_h), vec2(w, need.buttons_h));
    let words = Rect::from_min_size(pos2(left, buttons.top() - WORDS_GAP - need.words_h), vec2(w, need.words_h));
    let top = scene.top() + TOP_BAR_H + 12.0;
    let panel = (page.width() >= PANEL_FROM && foot - top >= need.panel_h)
        .then(|| Rect::from_min_max(pos2(scene.right() - m - PANEL_W, foot - need.panel_h), pos2(scene.right() - m, foot)));
    let notice = Rect::from_min_max(pos2(left, top), pos2(left + NOTICE_W.min(w), (words.top() - RHYTHM).max(top)));
    Screen { scene, notice, words, buttons, strip, panel }
}

/// The buttons' places in a block `w` wide, from its top left: the first
/// (Play, or Stop while the game runs) large, the others on its middle
/// line beside it when they all fit, else in a row under it.
pub fn button_places(w: f32, widths: &[f32]) -> Vec<Rect> {
    let mut out = Vec::with_capacity(widths.len());
    let Some((&first, rest)) = widths.split_first() else {
        return out;
    };
    let first = first.max(PLAY.x).min(w);
    out.push(Rect::from_min_size(Pos2::ZERO, vec2(first, PLAY.y)));
    let all = first + rest.iter().map(|b| BUTTON_GAP + b).sum::<f32>();
    let (mut x, mut y) = if all <= w { (first + BUTTON_GAP, (PLAY.y - SMALL_H) / 2.0) } else { (0.0, PLAY.y + ROW_GAP) };
    for &b in rest {
        let b = b.min(w);
        if x > 0.0 && x + b > w {
            x = 0.0;
            y += SMALL_H + ROW_GAP;
        }
        out.push(Rect::from_min_size(pos2(x, y), vec2(b, SMALL_H)));
        x += b + BUTTON_GAP;
    }
    out
}

/// A ready check in the strip: its name's width and, for the one that
/// stands out, its words' and its button's (0 when none); whether all is
/// well with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub name: f32,
    pub detail: f32,
    pub button: f32,
    pub fine: bool,
}

#[cfg(test)]
impl Item {
    fn stands_out(&self) -> bool {
        self.detail > 0.0 || self.button > 0.0
    }
}

/// Where an item goes in the strip: its left and width, how much of its
/// words show, and its button's left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub x: f32,
    pub w: f32,
    pub detail: f32,
    pub button: Option<f32>,
}

/// The strip laid out: each item's place (none for one folded away), and
/// the place of the one item the fine ones fold into when they do.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub places: Vec<Option<Placed>>,
    pub fold: Option<(f32, f32)>,
}

const DOT: f32 = 8.0;
const PART_GAP: f32 = 8.0;
const BUTTON_PART_GAP: f32 = 14.0;
const ITEM_GAP: f32 = 28.0;
/// The least of the words of the item that stands out worth showing.
const DETAIL_MIN: f32 = 96.0;

/// The items in one line `room` wide, each a dot and its name: whole when
/// they fit; else the words of the one that stands out cut short; else
/// the ones that are fine folded into one ("5 fine", `fold_w` wide), then
/// those words cut short, then left out. A wrong one keeps its name, and
/// the one that stands out its button.
pub fn strip_places(room: f32, items: &[Item], fold_w: f32) -> Strip {
    let full = items.iter().map(|it| it.detail).fold(0.0, f32::max);
    let lay = |fold: bool, cut: f32| -> (Strip, f32) {
        let fold = fold && items.iter().any(|it| it.fine);
        let mut x: f32 = 0.0;
        let mut places = Vec::with_capacity(items.len());
        for it in items {
            if fold && it.fine {
                places.push(None);
                continue;
            }
            if x > 0.0 {
                x += ITEM_GAP;
            }
            let detail = it.detail.min(cut);
            let w = DOT + PART_GAP + it.name
                + if detail > 0.0 { PART_GAP + detail } else { 0.0 }
                + if it.button > 0.0 { BUTTON_PART_GAP + it.button } else { 0.0 };
            places.push(Some(Placed { x, w, detail, button: (it.button > 0.0).then_some(x + w - it.button) }));
            x += w;
        }
        let fold = fold.then(|| {
            if x > 0.0 {
                x += ITEM_GAP;
            }
            let at = (x, DOT + PART_GAP + fold_w);
            x += at.1;
            at
        });
        (Strip { places, fold }, x)
    };
    for fold in [false, true] {
        let (strip, total) = lay(fold, full);
        if total <= room {
            return strip;
        }
        // Its words cut to what is left, never under the least worth showing.
        let cut = full - (total - room);
        if full > 0.0 && cut >= DETAIL_MIN.min(full) {
            return lay(fold, cut).0;
        }
    }
    lay(true, 0.0).0
}

/// From 1 to 0 as `t` goes from 0 to 1, level at both ends.
fn ease_away(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The darkness at `p` of the night along the scene's foot: whole within
/// `core` and under it, thinning out over it and to its right.
pub fn foot_shade_at(p: Pos2, core: Rect) -> f32 {
    let up = ease_away((core.top() - p.y) / WORDS_RISE);
    let across = egui::lerp(FOOT_LEFT..=1.0, ease_away((p.x - core.right()) / WORDS_FADE));
    WORDS_SCRIM * up * across
}

/// What the night along the foot is whole under: the words and the buttons,
/// a margin wide, `used` points of their block wide.
pub fn words_core(s: &Screen, used: f32) -> Rect {
    let r = s.words.union(s.buttons);
    r.with_max_x(r.left() + used.min(r.width())).expand2(vec2(40.0, 28.0))
}

// --------------------------------------------------------------- drawing ---

/// BAY_NIGHT at `a`, premultiplied.
fn night(a: f32) -> Color32 {
    fade(BAY_NIGHT, a)
}

/// How many steps a shade's slope is drawn in: enough that no step shows.
const SLOPE: usize = 12;

/// A shade as a mesh, the night at `dark` of each crossing of the lines `xs`
/// and `ys`.
fn shade(p: &egui::Painter, xs: &[f32], ys: &[f32], dark: impl Fn(Pos2) -> f32) {
    if xs.len() < 2 || ys.len() < 2 {
        return;
    }
    let mut m = Mesh::default();
    for &y in ys {
        for &x in xs {
            m.colored_vertex(pos2(x, y), night(dark(pos2(x, y))));
        }
    }
    let n = xs.len() as u32;
    for r in 0..ys.len() as u32 - 1 {
        for c in 0..n - 1 {
            let a = r * n + c;
            m.add_triangle(a, a + 1, a + n + 1);
            m.add_triangle(a, a + n + 1, a + n);
        }
    }
    p.add(Shape::mesh(m));
}

/// The lines of a slope from `from` to `to` within `lo..=hi`, with both ends
/// of that range.
fn slope(lo: f32, hi: f32, from: f32, to: f32) -> Vec<f32> {
    let steps = (0..=SLOPE).map(|k| egui::lerp(from..=to, k as f32 / SLOPE as f32).clamp(lo, hi));
    let mut v: Vec<f32> = [lo].into_iter().chain(steps).chain([hi]).collect();
    v.sort_by(f32::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    v
}

/// The night along the scene's foot ([`foot_shade_at`]).
fn foot_shade(p: &egui::Painter, scene: Rect, core: Rect) {
    let top = (core.top() - WORDS_RISE).max(scene.top());
    let xs = slope(scene.left(), scene.right(), core.right(), core.right() + WORDS_FADE);
    let ys = slope(top, scene.bottom(), core.top() - WORDS_RISE, core.top());
    shade(p, &xs, &ys, |at| foot_shade_at(at, core));
}

/// A text's width in `font`.
fn text_w(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, TEXT).size().x
}

/// The glass under a card over the scene: dark, with Glass's depth.
fn ground(p: &egui::Painter, slot: egui::layers::ShapeIdx, rect: Rect, a: f32) {
    let mut shapes = Vec::with_capacity(6);
    depth::surface_shapes(&mut shapes, rect, R_GROUP, 1.0, night(a), Tilt::NONE);
    shapes.push(Shape::rect_stroke(rect, corner(R_GROUP), Stroke::new(1.0, white(10)), egui::StrokeKind::Inside));
    p.set(slot, Shape::Vec(shapes));
}

/// What the first screen keeps from frame to frame: the heights its parts
/// took (the next frame places them by these), how wide the state's words
/// ran (the night along the foot is whole under them), and the notices that
/// took theirs.
#[derive(Clone, Debug)]
struct Kept {
    words_w: f32,
    words_h: f32,
    panel_h: f32,
    notice_h: f32,
    notices: (Vec<playnotices::Slot>, bool),
}

/// The notices' place in the column, when they are there.
pub const NOTICES: &str = "Notices";

/// What goes in the column under the first screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Below {
    /// The notices, when they did not fit over the scene.
    pub notices: bool,
    /// The panel's cards, when there was no room beside.
    pub panel: bool,
}

fn kept_id() -> Id {
    Id::unique("g-play-screen")
}

/// What the column under the first screen holds this frame.
pub fn below(ctx: &egui::Context) -> Below {
    ctx.data(|d| d.get_temp(kept_id().with("below"))).unwrap_or_default()
}

/// The scene's place if it was drawn this pass (the backdrop draws nothing
/// under it).
pub fn scene_rect(ctx: &egui::Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<(Rect, u64)>(kept_id().with("scene")))
        .filter(|(_, pass)| *pass == ctx.cumulative_pass_nr())
        .map(|(r, _)| r)
}

/// The notices' height, as they were last drawn (over the scene or in the
/// column), to tell next frame whether they fit over the scene.
pub fn notices_took(ctx: &egui::Context, h: f32) {
    ctx.data_mut(|d| {
        if let Some(k) = d.get_temp::<Kept>(kept_id())
            && (k.notice_h - h).abs() > 0.5
        {
            d.insert_temp(kept_id(), Kept { notice_h: h, ..k });
        }
    });
}

/// The check that has its words and its button in the strip: of the wrong
/// ones the worst, and of those the first that can be put right there.
fn told(rows: &[ReadyRow]) -> Option<usize> {
    [Status::Problem, Status::NeedsCheck].into_iter().find_map(|s| {
        let wrong = |r: &ReadyRow| r.status == s;
        rows.iter().position(|r| wrong(r) && r.button.is_some()).or_else(|| rows.iter().position(wrong))
    })
}

/// What the panel takes before it was ever drawn: the next start, and the
/// last run when one is kept.
fn panel_guess(run: bool) -> f32 {
    let next = 2.0 * 20.0 + 24.0 + 12.0 + framepath::TALL_H + 14.0 + 3.0 * 36.0;
    if run { next + 16.0 + 190.0 } else { next }
}

/// The figure for a run's frames a second: whole, as the panel shows it
/// large.
pub fn figure(fps: f64) -> String {
    format!("{:.0}", fps.max(0.0))
}

impl App {
    /// The Play page's first screen in Glass, `view` (the page's width, the
    /// window's height) from the top of the scroll content.
    pub(in crate::ui) fn play_screen(&mut self, ui: &mut Ui, view: Vec2) {
        let ctx = ui.ctx().clone();
        // The bar's chip asks for the list, or for the page's top.
        play::land(ui, "Play");
        play::land(ui, READY);
        let kept: Option<Kept> = ctx.data(|d| d.get_temp(kept_id()));
        let runs = !self.settings.runs.is_empty();
        let kept = kept.unwrap_or(Kept { words_w: BLOCK_W, words_h: 86.0, panel_h: panel_guess(runs), notice_h: 0.0, notices: Default::default() });
        let page = Rect::from_min_size(ui.cursor().min, view);
        let w = block_w(page.width());

        let looks = self.hero_buttons(&ctx);
        let widths: Vec<f32> = looks
            .iter()
            .enumerate()
            .map(|(i, (_, l))| hero::button_w(ui, l.text, true, l.keys.as_deref(), if i == 0 { PLAY_FONT } else { SMALL_FONT }))
            .collect();
        let places = button_places(w, &widths);
        let buttons_h = places.iter().map(|r| r.bottom()).fold(0.0, f32::max);
        let screen = arrange(page, Need { words_h: kept.words_h, buttons_h, panel_h: kept.panel_h });
        let (scene, _) = ui.allocate_exact_size(screen.scene.size(), Sense::hover());
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(kept_id().with("scene"), (scene, pass)));

        super::super::skyline::hero(ui, scene, &mut self.welcome.skyline, self.settings.reduce_motion);
        // The mods folders, read once, for the strip and "Mods on".
        if self.settings.mod_menu && !self.mods_scanned {
            self.refresh_mods();
        }
        let rows = self.ready_rows_now(ctx.input(|i| i.time));
        let p = ui.painter().with_clip_rect(scene.intersect(ui.clip_rect()));
        let row = places.iter().map(|r| r.right()).fold(0.0, f32::max);
        foot_shade(&p, scene, words_core(&screen, kept.words_w.max(row)));
        self.play_strip(ui, screen.strip, margin(page.width()), &rows);
        let (words_w, words_h) = self.play_words(ui, screen.words, &rows);
        self.play_buttons(ui, screen.buttons.min, &places, looks);
        let panel_h = match screen.panel {
            Some(r) => self.play_panel(ui, r),
            None => kept.panel_h,
        };
        // Play waits on the Safe Mode question: over the scene whatever the
        // room. The rest under it where they fit, else in the column; tried
        // here again when one comes, goes, folds or opens.
        let mut room = screen.notice;
        room.min.y += self.over_scene(ui, room, "g-play-asks", Self::askfirst_safe);
        let notices = playnotices::stack(&ctx);
        let fits = notices != kept.notices || kept.notice_h <= room.height();
        let notice_h = if fits { self.over_scene(ui, room, "g-play-notices", Self::play_notices_rest) } else { kept.notice_h };
        if fits && notices.1 && notice_h > room.height() {
            // Opened, and too tall for here: the page goes where they are.
            play::jump_to(&ctx, NOTICES);
        }
        let now = Kept { words_w, words_h, panel_h, notice_h, notices };
        if (now.words_w - kept.words_w).abs() > 0.5 || (now.words_h - kept.words_h).abs() > 0.5 || (now.panel_h - kept.panel_h).abs() > 0.5 || (now.notice_h - kept.notice_h).abs() > 0.5 {
            ctx.request_repaint();
        }
        ctx.data_mut(|d| {
            d.insert_temp(kept_id(), now);
            d.insert_temp(kept_id().with("below"), Below { notices: !fits, panel: screen.panel.is_none() });
        });
    }

    /// The state's words over the scene, large, and the one quiet line
    /// under them (and, while it goes on, how far a move, a sweep or a
    /// download is). Gives how wide they ran, and their height.
    fn play_words(&mut self, ui: &mut Ui, at: Rect, rows: &[ReadyRow]) -> (f32, f32) {
        let (title, detail) = play::hero_title(self.hero_words(), rows);
        let moving = self.moving_percent().or_else(|| self.wait_percent());
        let sweeping = self.detect_busy() && !self.game_ok();
        let scanned = self.detect_scanned();
        let fetch = self.fetch_now();
        let ctx = ui.ctx().clone();
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt("g-play-words")
                .max_rect(Rect::from_min_size(at.min, vec2(at.width(), 600.0)))
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing.y = 6.0;
        // The words come in with each change.
        let since = anim::shown_since(&ctx, Id::unique(("g-play-state", title.as_str())));
        let t = motion::ease_out(motion::progress((anim::now(&ctx) - since) as f32, anim::secs(&ctx, motion::QUICK)));
        if t < 1.0 {
            ctx.request_repaint();
        }
        let title = ui.scope(|ui| {
            ui.multiply_opacity(t);
            ui.add(Label::new(RichText::new(&title).font(display(STATE_FONT)).color(TEXT)).wrap()).rect.width()
        });
        let detail = ui.add(Label::new(RichText::new(detail.as_str()).font(body(BODY)).color(hero::SOFT)).wrap());
        let w = at.width().min(420.0);
        let mut used = title.inner.max(detail.rect.width());
        if let Some(pct) = moving {
            pages::progress(ui, w, pct);
            used = used.max(w);
        } else if sweeping {
            let text = if scanned > 0 {
                format!("Scanning your drives for the game… {} folders", fmt::count(scanned as u64))
            } else {
                "Scanning your drives for the game…".to_owned()
            };
            classic::scan_line(ui, w);
            let line = ui.label(RichText::new(text).font(body(FOOTNOTE)).color(hero::SOFT));
            used = used.max(w).max(line.rect.width());
        } else if let Some((busy, words)) = fetch {
            let line = ui.horizontal(|ui| {
                if busy {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    classic::spinner(ui.painter(), r.center(), 7.0, ui.input(|i| i.time), accent());
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                }
                ui.add(Label::new(RichText::new(words).font(body(FOOTNOTE)).color(hero::SOFT)).truncate());
            });
            used = used.max(line.response.rect.width());
        }
        (used, ui.min_rect().height())
    }

    /// The buttons at `at`, in `places`: the first large, the rest quiet.
    fn play_buttons(&mut self, ui: &mut Ui, at: Pos2, places: &[Rect], looks: Vec<(Action, Look)>) {
        let ctx = ui.ctx().clone();
        let id = Id::unique("g-play-buttons");
        let mut act = None;
        for (i, ((a, look), r)) in looks.into_iter().zip(places).enumerate() {
            let r = r.translate(at.to_vec2());
            let font = if i == 0 { PLAY_FONT } else { SMALL_FONT };
            let response = hero::hero_button(ui, id.with(a as usize), r, Some(look.icon), look.text, look.keys.as_deref(), look.primary, look.enabled, font);
            if response.on_hover_text(look.tip).clicked() {
                act = Some(a);
            }
        }
        if let Some(a) = act {
            self.hero_act(&ctx, a);
        }
    }

    /// The ready checks in one line along the foot: a dot and a name each,
    /// quiet while all is well (the hover says the rest); the first that is
    /// wrong with its words and its button. A click goes where its row did.
    fn play_strip(&mut self, ui: &mut Ui, strip: Rect, m: f32, rows: &[ReadyRow]) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().with_clip_rect(strip.intersect(ui.clip_rect()));
        p.rect_filled(strip, 0.0, night(STRIP_GROUND));
        p.hline(strip.x_range(), strip.top() + 0.5, Stroke::new(1.0, white(10)));
        let first_wrong = told(rows);
        let blocked = self.fix_blocked();
        let items: Vec<Item> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let out = Some(i) == first_wrong;
                let name = text_w(ui, r.title, if out { strong(FOOTNOTE) } else { body(FOOTNOTE) });
                let detail = if out { text_w(ui, &r.detail, body(FOOTNOTE)) } else { 0.0 };
                let button = match (&r.button, out) {
                    (Some((words, _)), true) => text_w(ui, words, strong(14.0)) + 32.0,
                    _ => 0.0,
                };
                Item { name, detail, button, fine: r.status == Status::Ready }
            })
            .collect();
        let fine: Vec<&ReadyRow> = rows.iter().filter(|r| r.status == Status::Ready).collect();
        let fold_words = format!("{} fine", fine.len());
        let laid = strip_places(strip.width() - 2.0 * m, &items, text_w(ui, &fold_words, body(FOOTNOTE)));
        let cy = strip.center().y;
        let id = Id::unique("g-play-strip");
        // The ones that are fine, folded into one on a narrow page: what
        // each says on its hover.
        if let Some((x, w)) = laid.fold {
            let x0 = strip.left() + m + x;
            let hit = Rect::from_min_max(pos2(x0 - 8.0, strip.top() + 8.0), pos2(x0 + w + 8.0, strip.bottom() - 8.0));
            let response = ui.interact(hit, id.with("fold"), Sense::hover());
            p.circle_filled(pos2(x0 + DOT / 2.0, cy), 3.5, fade(SIGNAL, 0.85));
            p.text(pos2(x0 + DOT + PART_GAP, cy), Align2::LEFT_CENTER, &fold_words, body(FOOTNOTE), TEXT_2);
            let tip = fine.iter().map(|r| format!("{}: {}", r.title, r.detail)).collect::<Vec<_>>().join("\n");
            response.on_hover_text(tip);
        }
        let mut todo = None;
        for (i, ((r, it), pl)) in rows.iter().zip(&items).zip(&laid.places).enumerate() {
            let Some(pl) = pl else { continue };
            let x0 = strip.left() + m + pl.x;
            let end = pl.button.map_or(x0 + pl.w, |b| strip.left() + m + b - BUTTON_PART_GAP + 4.0);
            let hit = Rect::from_min_max(pos2(x0 - 8.0, strip.top() + 8.0), pos2(end + 8.0, strip.bottom() - 8.0));
            let sense = if r.click.is_some() { Sense::click() } else { Sense::hover() };
            let response = ui.interact(hit, id.with(i), sense);
            let over = response.hovered();
            let lit = glass::spring_to(&ctx, id.with(("lit", i)), if over { 1.0 } else { 0.0 }, HOVER);
            if lit > 0.01 {
                p.rect_filled(hit, corner(R_CONTROL), white((10.0 * lit) as u8));
            }
            let colour = match r.status {
                Status::Ready => fade(SIGNAL, 0.85),
                wrong => wrong.colour(),
            };
            p.circle_filled(pos2(x0 + DOT / 2.0, cy), 3.5, colour);
            let out = Some(i) == first_wrong;
            let (font, ink) = if out { (strong(FOOTNOTE), TEXT) } else { (body(FOOTNOTE), mix(TEXT_2, TEXT, lit)) };
            p.text(pos2(x0 + DOT + PART_GAP, cy), Align2::LEFT_CENTER, r.title, font, ink);
            let x = x0 + DOT + PART_GAP + it.name + PART_GAP;
            if pl.detail > 0.0 {
                let mut job = egui::text::LayoutJob::simple_singleline(r.detail.clone(), body(FOOTNOTE), hero::SOFT);
                job.wrap = egui::text::TextWrapping::truncate_at_width(pl.detail + 1.0);
                let g = p.layout_job(job);
                p.galley(pos2(x, cy - g.size().y / 2.0), g, hero::SOFT);
            }
            let tip = match (r.detail.is_empty(), r.more.is_empty()) {
                (true, _) => r.title.to_owned(),
                (false, true) => format!("{}: {}", r.title, r.detail),
                (false, false) => format!("{}: {}\n{}", r.title, r.detail, r.more),
            };
            let response = if r.click.is_some() { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
            glass::focus_ring(ui, &response, hit, R_CONTROL);
            if response.on_hover_text(tip).clicked() {
                todo = r.click;
            }
            if let (Some(bx), Some((words, d))) = (pl.button, &r.button) {
                let at = Rect::from_min_size(pos2(strip.left() + m + bx, cy - 16.0), vec2(it.button, 32.0));
                let why = match d {
                    Do::Fix(f) => blocked.of(*f),
                    _ => None,
                };
                let mut child = ui.new_child(UiBuilder::new().id_salt(("g-strip-button", i)).max_rect(at).layout(Layout::left_to_right(Align::Center)));
                let b = glass::button(&mut child, None, words, r.status == Status::Problem, why.is_none(), false, it.button);
                let b = match (why, d) {
                    (Some(why), _) => b.on_hover_text(why),
                    (None, Do::Fix(crate::readysum::Fix::Get(g))) => b.on_hover_text(pages::fetch_tip(*g)),
                    (None, _) => b,
                };
                if b.clicked() {
                    todo = Some(*d);
                }
            }
        }
        match todo {
            // The folder's path opens in the column, and the page goes there.
            Some(Do::Folder) => play::show_folder(&ctx),
            Some(d) => self.ready_do(&ctx, d),
            None => {}
        }
    }

    /// The panel at the right: the next start (its picture's path and
    /// three rows, each a click to its page), and under it the last run
    /// when one is kept. Gives its height.
    fn play_panel(&mut self, ui: &mut Ui, r: Rect) -> f32 {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let slot = p.add(Shape::Noop);
        let next = self.panel_card(ui, Rect::from_min_size(r.min, vec2(r.width(), 2000.0)), "g-panel-next", |app, ui| app.next_start(ui, true));
        ground(&p, slot, next, PANEL_GROUND);
        let mut h = next.height();
        if self.settings.runs.last().is_some() {
            let slot = p.add(Shape::Noop);
            let top = next.bottom() + 16.0;
            let last = self.panel_card(ui, Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), 2000.0)), "g-panel-last", |app, ui| app.last_run(ui, true));
            let card = ui.interact(last, Id::unique("g-panel-last-open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ground(&p, slot, last, PANEL_GROUND + 0.04 * glass::spring_to(&ctx, Id::unique("g-last-lit"), if card.hovered() { 1.0 } else { 0.0 }, HOVER));
            if card.on_hover_text("Your kept runs side by side  (Ctrl+3)").clicked() {
                self.go(Page::Runs, &ctx);
            }
            h = last.bottom() - r.top();
        }
        h
    }

    /// A card of the panel: `add` inside its padding, at `r`'s top. Gives
    /// the card's rect.
    fn panel_card(&mut self, ui: &mut Ui, r: Rect, salt: &str, add: impl FnOnce(&mut Self, &mut Ui)) -> Rect {
        const PAD: f32 = 20.0;
        // A child that leaves the page's cursor where it is.
        let mut child = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(r.shrink(PAD)).layout(Layout::top_down(Align::Min)));
        child.spacing_mut().item_spacing = vec2(8.0, 6.0);
        add(self, &mut child);
        Rect::from_min_size(r.min, vec2(r.width(), child.min_rect().height() + 2.0 * PAD))
    }

    /// What the next start will be: the picture's path (`tall` in the
    /// panel, `wide` in the column) and the profile, the mods and the
    /// controls, each a click to its page.
    pub(in crate::ui) fn next_start(&mut self, ui: &mut Ui, tall: bool) {
        let ctx = ui.ctx().clone();
        if tall {
            ui.label(RichText::new("Next start").font(strong(HEADLINE)).color(TEXT));
            ui.add_space(8.0);
        }
        let path = self.frame_path();
        if tall { framepath::tall(ui, &path) } else { framepath::wide(ui, &path) }
        ui.add_space(8.0);
        let profile = crate::perfprofile::current(&self.settings, &self.tune_machine().0).name();
        let mods = if !self.settings.mod_menu {
            "Off".to_owned()
        } else {
            match self.mods.iter().filter(|m| m.enabled).count() {
                0 => "None".to_owned(),
                n => n.to_string(),
            }
        };
        let rows: [(&str, String, Page, &str); 3] = [
            ("Profile", profile.to_owned(), Page::Graphics, "The graphics profile in force: Graphics"),
            ("Mods on", mods, Page::Mods, "The mods that load: Mods"),
            ("Controls", short_controls(&self.settings.controls).to_owned(), Page::Controls, "Your pad and keys: Controls"),
        ];
        let mut go = None;
        for (name, value, page, tip) in rows {
            let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
            let t = glass::spring_to(&ctx, Id::unique(("g-next-row", name)), if response.hovered() { 1.0 } else { 0.0 }, HOVER);
            let p = ui.painter();
            if t > 0.01 {
                p.rect_filled(r.expand2(vec2(8.0, 0.0)), corner(R_CONTROL), white((10.0 * t) as u8));
            }
            p.hline(r.x_range(), r.top(), Stroke::new(1.0, white(8)));
            p.text(pos2(r.left(), r.center().y), Align2::LEFT_CENTER, name, body(BODY), TEXT_2);
            let c = pos2(r.right() - 4.0 + 2.0 * t, r.center().y);
            p.line(vec![c + vec2(-2.5, -4.5), c + vec2(2.0, 0.0), c + vec2(-2.5, 4.5)], Stroke::new(1.5, mix(TEXT_2, TEXT, t)));
            p.text(pos2(r.right() - 18.0, r.center().y), Align2::RIGHT_CENTER, value, strong(BODY), TEXT);
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            glass::focus_ring(ui, &response, r.expand2(vec2(8.0, 0.0)), R_CONTROL);
            if response.on_hover_text(tip).clicked() {
                go = Some(page);
            }
        }
        // Frame generation past the display: a quiet line that opens the
        // ways that fit it.
        if let Some((made, hz)) = self.past_screen().filter(|_| self.ready() && !self.game.phase().busy()) {
            ui.add_space(4.0);
            let words = super::super::fgrow::past_note(made, hz);
            let said = ui.add(Label::new(RichText::new(words).font(body(FOOTNOTE)).color(NOTE_INK)).wrap().sense(Sense::click()));
            if said.hovered() {
                ui.painter().hline(said.rect.x_range(), said.rect.bottom(), Stroke::new(1.0, fade(NOTE_INK, 0.5)));
            }
            if said.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(super::super::fgrow::past_link_words(hz)).clicked() {
                self.go(Page::Graphics, &ctx);
                play::jump_to(&ctx, super::super::fgrow::FG_SECTION);
            }
        }
        if let Some(page) = go {
            self.go(page, &ctx);
        }
    }

    /// The last run kept: its average and 1% low, large, and the kept runs'
    /// averages as a line when there are two or more. Nothing without one.
    pub(in crate::ui) fn last_run(&self, ui: &mut Ui, head: bool) {
        let Some(run) = self.settings.runs.last() else { return };
        let r = &run.report;
        if head {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Last run").font(strong(HEADLINE)).color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ago(ui, run.ended));
            });
            ui.add_space(4.0);
        }
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (value, caption) in [(r.average_fps, "average fps"), (r.low1_fps, "1% low fps")] {
                ui.allocate_ui_with_layout(vec2(w / 2.0, 64.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w / 2.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(figure(value)).font(display(36.0)).color(TEXT)).on_hover_text(format!("{value:.1}"));
                    ui.label(RichText::new(caption).font(body(FOOTNOTE)).color(TEXT_2));
                });
            }
        });
        let averages: Vec<f32> = self.settings.runs.iter().map(|r| r.report.average_fps as f32).collect();
        if averages.len() >= 2 {
            ui.add_space(6.0);
            glass::spark(ui, &averages, 4.0, vec2(w, 34.0), TIDE).on_hover_text(format!("Average fps of your last {} runs", averages.len()));
        }
        if let Some(b) = crate::buildwatch::beside(&self.settings.runs, &self.settings.mod_runs)
            && b.judged == crate::buildwatch::Judged::Slower
        {
            ui.add_space(4.0);
            let word = RichText::new("Slower since the last update. Runs says more.").font(body(FOOTNOTE)).color(super::super::theme::WARN);
            ui.add(Label::new(word).wrap()).on_hover_text(b.advice().why);
        }
    }

    /// When the last run ended, quietly ("2 days ago").
    pub(in crate::ui) fn last_run_ago(&self, ui: &mut Ui) {
        if let Some(run) = self.settings.runs.last() {
            ago(ui, run.ended);
        }
    }

    /// What `add` draws of the notices, over the scene from the top of
    /// `room`, each on dark glass. Gives their height.
    fn over_scene(&mut self, ui: &mut Ui, room: Rect, salt: &str, add: impl FnOnce(&mut Self, &mut Ui)) -> f32 {
        let ctx = ui.ctx().clone();
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(salt)
                .max_rect(Rect::from_min_size(room.min, vec2(room.width(), 2000.0)))
                .layout(Layout::top_down(Align::Min)),
        );
        glass::set_over_scene(&ctx, true);
        add(self, &mut child);
        glass::set_over_scene(&ctx, false);
        child.min_rect().height().max(0.0)
    }
}

/// The quiet ink of the line about frames past the screen.
pub const NOTE_INK: Color32 = hero::SOFT;

#[cfg(test)]
mod tests {
    use super::*;

    /// Relative luminance (WCAG) of an opaque colour.
    fn luminance(c: [f32; 3]) -> f32 {
        let lin = |v: f32| {
            let v = v / 255.0;
            if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }

    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn rgb(c: Color32) -> [f32; 3] {
        [f32::from(c.r()), f32::from(c.g()), f32::from(c.b())]
    }

    /// `alpha` of `over` on `under`.
    fn over(under: [f32; 3], over: [f32; 3], alpha: f32) -> [f32; 3] {
        [0, 1, 2].map(|i| under[i] * (1.0 - alpha) + over[i] * alpha)
    }

    #[test]
    fn the_strip_tells_what_can_be_put_right_first() {
        let row = |status, button: bool| ReadyRow {
            icon: classic::Icon::Bolt,
            title: "Shaders",
            detail: String::new(),
            more: String::new(),
            status,
            button: button.then(|| ("Check".to_owned(), Do::Browse)),
            click: None,
            jump: None,
        };
        let (fine, check, wrong) = (Status::Ready, Status::NeedsCheck, Status::Problem);
        assert_eq!(told(&[row(fine, false), row(fine, true)]), None);
        // A warning nothing can be done for does not hide the button after it.
        assert_eq!(told(&[row(fine, false), row(check, false), row(check, true)]), Some(2));
        assert_eq!(told(&[row(check, false), row(fine, false)]), Some(0));
        // What stops a start comes before any warning.
        assert_eq!(told(&[row(check, true), row(wrong, false)]), Some(1));
        assert_eq!(told(&[row(check, true), row(wrong, false), row(wrong, true)]), Some(2));
    }

    fn need(words_h: f32, buttons_h: f32, panel_h: f32) -> Need {
        Need { words_h, buttons_h, panel_h }
    }

    fn page(w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(232.0, 0.0), vec2(w, h))
    }

    fn apart(a: Rect, b: Rect) -> bool {
        a.width() < 1.0 || a.height() < 1.0 || b.width() < 1.0 || b.height() < 1.0 || !a.shrink(0.01).intersects(b.shrink(0.01))
    }

    #[test]
    fn the_column_under_the_scene_lines_up_with_its_words() {
        for w in (600..=3200).step_by(20) {
            let w = w as f32;
            let room = w - 2.0 * GUTTER;
            let (left, width) = column(w, super::super::bench::arrange(Page::Play, room).column);
            let words = arrange(Rect::from_min_size(Pos2::ZERO, vec2(w, 900.0)), Need { words_h: 80.0, buttons_h: 64.0, panel_h: 600.0 }).words;
            assert_eq!(GUTTER + left, words.left(), "{w}");
            assert!(GUTTER + left + width <= w - GUTTER + 0.01, "{w}");
            assert!(width >= 320.0f32.min(room), "{w}");
        }
    }

    #[test]
    fn nothing_overlaps_and_nothing_leaves_the_page_at_any_size() {
        let needs = [need(84.0, 64.0, 470.0), need(150.0, 118.0, 680.0), need(110.0, 64.0, 300.0)];
        let mut w = 728.0;
        while w <= 2400.0 {
            let mut h = 640.0;
            while h <= 1440.0 {
                for n in needs {
                    let pg = page(w, h);
                    let s = arrange(pg, n);
                    let at = format!("{w}x{h} {n:?}: {s:?}");
                    assert!(pg.contains_rect(s.scene), "{at}");
                    assert_eq!(s.scene.width(), w, "edge to edge: {at}");
                    assert!((pg.bottom() - s.scene.bottom() - PEEK).abs() < 0.01, "the next section peeks: {at}");
                    let mut parts = vec![("words", s.words), ("buttons", s.buttons), ("strip", s.strip), ("notice", s.notice)];
                    if let Some(p) = s.panel {
                        parts.push(("panel", p));
                    }
                    for (name, r) in &parts {
                        assert!(s.scene.expand(0.01).contains_rect(*r), "{name} in the scene: {at}");
                    }
                    for (i, (a, ra)) in parts.iter().enumerate() {
                        for (b, rb) in &parts[i + 1..] {
                            assert!(apart(*ra, *rb), "{a} and {b} overlap: {at}");
                        }
                    }
                    // Under the top bar, and the words over the buttons.
                    assert!(s.words.top() >= s.scene.top() + TOP_BAR_H, "{at}");
                    assert!(s.words.bottom() <= s.buttons.top() && s.buttons.bottom() <= s.strip.top(), "{at}");
                    // The panel beside on a wide page with room, else below.
                    let room = s.strip.top() - ABOVE_STRIP - (s.scene.top() + TOP_BAR_H + 12.0);
                    assert_eq!(s.panel.is_some(), w >= PANEL_FROM && room >= n.panel_h, "{at}");
                    if let Some(p) = s.panel {
                        assert_eq!(p.width(), PANEL_W);
                        assert!(p.left() >= s.words.right() + 24.0, "{at}");
                    }
                }
                h += 29.0;
            }
            w += 37.0;
        }
    }

    #[test]
    fn at_960_by_640_the_state_play_safe_mode_and_the_strip_fit() {
        // The smallest window: the page beside the sidebar.
        let pg = page(960.0 - SIDEBAR_W, 640.0);
        let w = block_w(pg.width());
        // Play and Safe mode on one line.
        let places = button_places(w, &[PLAY.x, 132.0]);
        assert_eq!(places.len(), 2);
        assert_eq!(places[0].size(), PLAY);
        assert_eq!(places[1].center().y, places[0].center().y, "beside it");
        let buttons_h = places.iter().map(|r| r.bottom()).fold(0.0, f32::max);
        let s = arrange(pg, need(84.0, buttons_h, 470.0));
        assert!(s.panel.is_none(), "the panel goes below");
        for (a, b) in [(s.words, s.buttons), (s.buttons, s.strip)] {
            assert!(apart(a, b));
        }
        assert!(s.words.top() >= s.scene.top() + TOP_BAR_H + 12.0);
        assert!(s.notice.height() >= 160.0, "room for a notice: {:?}", s.notice);
        // The strip's checks, all named, in one line.
        let six = [74.0, 96.0, 70.0, 52.0, 36.0, 56.0].map(|name| Item { name, detail: 0.0, button: 0.0, fine: true });
        let strip = strip_places(s.strip.width() - 2.0 * margin(pg.width()), &six, 44.0);
        assert!(strip.fold.is_none() && strip.places.iter().all(Option::is_some));
    }

    #[test]
    fn play_is_the_largest_button_and_the_others_wrap_under_it_when_short() {
        assert!(PLAY.y > SMALL_H && PLAY_FONT > SMALL_FONT);
        let widths = [PLAY.x, 118.0, 176.0, 132.0];
        for w in [300.0, 520.0, 664.0, 760.0, BLOCK_W, 900.0] {
            let places = button_places(w, &widths);
            assert_eq!(places.len(), widths.len());
            assert!(places[0].height() >= PLAY.y && places[1..].iter().all(|r| r.height() < PLAY.y));
            for (i, a) in places.iter().enumerate() {
                assert!(a.left() >= 0.0 && a.right() <= w + 0.01, "{w}: {a:?}");
                for b in &places[i + 1..] {
                    assert!(apart(*a, *b), "{w}: {a:?} {b:?}");
                }
            }
            // Beside it in a wide block, under it in a narrow one.
            let beside = places[1].top() < PLAY.y;
            assert_eq!(beside, w >= widths.iter().sum::<f32>() + 3.0 * BUTTON_GAP, "{w}");
        }
        // Stop alone while the game runs.
        assert_eq!(button_places(600.0, &[200.0]), vec![Rect::from_min_size(Pos2::ZERO, PLAY)]);
    }

    #[test]
    fn the_strip_shows_the_one_that_is_wrong_with_its_words_and_button() {
        let quiet = |name| Item { name, detail: 0.0, button: 0.0, fine: true };
        let wrong = |name, detail, button| Item { name, detail, button, fine: false };
        let sets: [Vec<Item>; 5] = [
            vec![quiet(74.0), quiet(96.0), quiet(70.0), quiet(52.0), quiet(36.0), quiet(56.0)],
            vec![quiet(74.0), quiet(96.0), quiet(70.0), wrong(52.0, 96.0, 70.0), quiet(36.0), quiet(56.0)],
            vec![wrong(78.0, 250.0, 84.0), quiet(96.0)],
            vec![quiet(74.0), wrong(100.0, 420.0, 118.0), wrong(94.0, 0.0, 0.0), quiet(70.0), quiet(52.0), quiet(36.0), quiet(56.0)],
            vec![wrong(78.0, 250.0, 84.0), wrong(96.0, 0.0, 0.0), wrong(86.0, 0.0, 0.0)],
        ];
        let fold_w = 44.0;
        let mut room = 600.0;
        while room <= 2400.0 {
            for items in &sets {
                let strip = strip_places(room, items, fold_w);
                let at = format!("{room}: {strip:?}");
                assert_eq!(strip.places.len(), items.len());
                // In one line, in order, inside the strip.
                let mut spans: Vec<(f32, f32)> = strip.places.iter().flatten().map(|p| (p.x, p.x + p.w)).collect();
                spans.extend(strip.fold.map(|(x, w)| (x, x + w)));
                for (i, (l, r)) in spans.iter().enumerate() {
                    assert!(*l >= 0.0 && *r <= room + 0.01, "{at}");
                    if let Some((nl, _)) = spans.get(i + 1) {
                        assert!(r <= nl, "{at}");
                    }
                }
                for (p, it) in strip.places.iter().zip(items) {
                    match p {
                        // Only the ones that are fine fold away, into one.
                        None => assert!(it.fine && strip.fold.is_some(), "{at}"),
                        Some(p) => {
                            // Each shown with its name (a wrong one is never folded).
                            assert!(p.w >= DOT + PART_GAP + it.name, "{at}");
                            if it.stands_out() {
                                assert_eq!(p.button.is_some(), it.button > 0.0, "its button always: {at}");
                                assert!(p.detail == 0.0 || p.detail >= DETAIL_MIN.min(it.detail), "{at}");
                            }
                        }
                    }
                }
                // With room, all of it, each named.
                let whole: f32 = items
                    .iter()
                    .map(|it| DOT + PART_GAP + it.name + if it.detail > 0.0 { PART_GAP + it.detail } else { 0.0 } + if it.button > 0.0 { BUTTON_PART_GAP + it.button } else { 0.0 })
                    .sum::<f32>()
                    + ITEM_GAP * (items.len() - 1) as f32;
                if room >= whole {
                    assert!(strip.fold.is_none(), "{at}");
                    assert!(strip.places.iter().zip(items).all(|(p, it)| p.is_some_and(|p| p.detail == it.detail)), "{at}");
                }
            }
            room += 41.0;
        }
        // Six that are fine always fit named on the smallest page.
        let six = strip_places(728.0 - 2.0 * margin(728.0), &sets[0], fold_w);
        assert!(six.fold.is_none() && six.places.iter().all(Option::is_some));
        // One wrong there: its words and button, the rest "5 fine".
        let one = strip_places(728.0 - 2.0 * margin(728.0), &sets[1], fold_w);
        assert!(one.fold.is_some(), "{one:?}");
        assert!(one.places[3].is_some_and(|p| p.detail > 0.0 && p.button.is_some()), "{one:?}");
    }

    #[test]
    fn every_word_over_the_scene_reads_in_every_sky() {
        use crate::skyline_scene::{Phase, Sky};
        use super::super::super::skyline::{cloud_light, sky_at};
        let white = [255.0; 3];
        for phase in [Phase::Night, Phase::Dawn, Phase::Day, Phase::Dusk] {
            for rain in [false, true] {
                let sky = Sky { phase, rain };
                let lit = cloud_light(sky);
                // The brightest the scene can be under any word: its sky
                // with the clouds' light at any height, or white (a lamp,
                // the sun, a lit window).
                let mut unders = vec![white];
                let mut y = 0.0;
                while y <= 1.0 {
                    let bg = sky_at(sky, y);
                    unders.push([0, 1, 2].map(|i| (bg[i] + lit[i]).min(255.0)));
                    y += 0.02;
                }
                for under in &unders {
                    let at = format!("{sky:?} on {under:?}");
                    // The state and its line, on the night along the foot.
                    let shaded = over(*under, rgb(BAY_NIGHT), WORDS_SCRIM);
                    for ink in [TEXT, hero::SOFT, TEXT_2] {
                        let k = contrast(rgb(ink), shaded);
                        assert!(k >= 4.5, "words {ink:?} {k:.2} {at}");
                    }
                    // The strip's, the panel's and the notices' words on
                    // their glass (a notice's own glass lightens it a
                    // little), the quiet note too.
                    for (what, a, light) in [("strip", STRIP_GROUND, 0.0), ("panel", PANEL_GROUND, 0.0), ("notice", NOTICE_GROUND, 9.0 / 255.0)] {
                        let g = over(over(*under, rgb(BAY_NIGHT), a), white, light);
                        for ink in [TEXT, TEXT_2, hero::SOFT, NOTE_INK] {
                            let k = contrast(rgb(ink), g);
                            assert!(k >= 4.5, "{what} {ink:?} {k:.2} {at}");
                        }
                    }
                    // The buttons' words on their own glass over it.
                    let button = over(shaded, rgb(BAY_NIGHT), hero::BUTTON_ALPHA).map(|v| v * 0.84 + 255.0 * 0.16);
                    assert!(contrast(rgb(TEXT), button) >= 4.5, "button {at}");
                }
                // "Saved" at the top right, on its own glass over the sky.
                for under in &unders {
                    let g = over(*under, rgb(BAY_NIGHT), super::super::shell::SAVED_GROUND);
                    for ink in [TEXT, TEXT_2] {
                        let k = contrast(rgb(ink), g);
                        assert!(k >= 4.5, "saved {ink:?} {k:.2} {sky:?} on {under:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_night_is_whole_under_the_words_and_buttons_and_has_no_edge() {
        for (w, h) in [(728.0, 640.0), (1048.0, 800.0), (1688.0, 1080.0), (2328.0, 1440.0)] {
            let s = arrange(page(w, h), need(84.0, 64.0, 470.0));
            let core = words_core(&s, 640.0);
            for r in [s.words, s.buttons] {
                for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom(), r.center()] {
                    assert_eq!(foot_shade_at(c, core), WORDS_SCRIM, "{w}x{h}");
                }
            }
            // High in the sky there is none, and along the foot some is left.
            assert_eq!(foot_shade_at(pos2(core.left(), core.top() - WORDS_RISE - 1.0), core), 0.0);
            let far = foot_shade_at(pos2(core.right() + WORDS_FADE, s.scene.bottom()), core);
            assert!((far - FOOT_LEFT * WORDS_SCRIM).abs() < 1e-4);
            // No edge to see: 32 points along the foot change it by a
            // twentieth at most, and 32 up from the words by under a fifth.
            let mut d = 0.0;
            while d < 1200.0 {
                for step in [vec2(1.0, 0.0), vec2(0.0, -1.0)] {
                    let from = pos2(core.right(), core.top());
                    let (a, b) = (foot_shade_at(from + d * step, core), foot_shade_at(from + (d + 32.0) * step, core));
                    assert!(a >= b && a - b < 0.18 * step.y.abs() + 0.06 * step.x, "{w}x{h} {step:?} at {d}: {a} then {b}");
                }
                d += 8.0;
            }
        }
    }

    #[test]
    fn the_mods_on_are_counted_before_they_are_shown() {
        // Classic's Mods card reads the folders; Glass's Play has no such
        // card, so its first screen reads them before the strip and "Mods on".
        let src = include_str!("playscreen.rs");
        let screen = &src[src.find("fn play_screen(").unwrap()..];
        let screen = &screen[..screen.find("\n    }\n").unwrap()];
        let read = screen.find("self.refresh_mods()").expect("the folders read");
        assert!(screen[..read].contains("!self.mods_scanned"), "once");
        assert!(read < screen.find("self.ready_rows_now(").unwrap(), "before the strip and the panel");
    }

    #[test]
    fn the_last_run_shows_only_figures_it_has() {
        assert_eq!(figure(88.44), "88");
        assert_eq!(figure(61.5), "62");
        assert_eq!(figure(-3.0), "0");
        let src = include_str!("playscreen.rs");
        let body = &src[src.find("fn last_run(").unwrap()..];
        let body = &body[..body.find("\n    }\n").unwrap()];
        assert!(body.contains("let Some(run) = self.settings.runs.last() else { return }"), "nothing without a kept run");
        assert!(body.contains("averages.len() >= 2"), "the line only with two or more");
        let panel = &src[src.find("fn play_panel(").unwrap()..];
        assert!(panel[..panel.find("\n    }\n").unwrap()].contains("if self.settings.runs.last().is_some()"));
    }
}
