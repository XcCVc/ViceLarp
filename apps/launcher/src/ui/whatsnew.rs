//! The "What's new" card (`crate::whatsnew`): over the launcher, the first
//! time a new build starts, with what changed since the build seen last;
//! and, when a newer ViceLarp zip is waiting in Downloads, with what that
//! one brings and an Update now button (the card is the question, so the
//! button is the one click). Esc, Later or a click beside it closes it.
//!
//! It comes up from below as the launcher dims, the mark pops in, a light
//! runs along the header's edge and the changes come in one after another;
//! with "Reduce motion" it is simply there.

use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};

use super::theme::*;
use super::widgets::{self, Icon, button};
use super::{App, anim};
use crate::motion;
use crate::whatsnew::{self, Entry, Kind};

/// A newer build to install, as the updater found it.
#[derive(Clone, Debug)]
pub struct Offer {
    /// Its version and short commit, as the card names it ("2.0.0-amd · 1a2b3c4d").
    pub name: String,
    /// Its commit, to skip it.
    pub commit: String,
    /// Where the zip waits ("waiting in your Downloads").
    pub place: &'static str,
    pub candidate: crate::update::Candidate,
}

enum Content {
    /// The built-in entries not seen yet.
    WhatsNew(Vec<Entry>),
    /// A newer build's entries (none when its zip has no WHATS-NEW.txt).
    Update(Vec<Entry>, Offer),
}

/// What a click on the card asks for.
pub(super) enum Act {
    /// Closed (Let's go, Later, Esc, a click beside it).
    Close,
    /// Update now.
    Install(Offer),
    /// Skip this build: not offered again.
    Skip(Offer),
}

#[derive(Default)]
pub struct WhatsNewView {
    content: Option<Content>,
    /// When it came up, and when it was asked to go (window clock).
    since: f64,
    leaving: Option<f64>,
    /// An update found while the What's new card was up: shown next.
    queued: Option<(Vec<Entry>, Offer)>,
    /// A newer zip was offered this start already.
    offered: bool,
    /// The update's install was refused or failed: why, on the card.
    problem: Option<String>,
}

const WIDTH: f32 = 640.0;
/// The header band with a title of one line; a second line adds its own
/// height ([`Head`]).
const HEADER: f32 = 144.0;
const FOOTER: f32 = 66.0;
/// The room over and under the body's words.
const BODY_TOP: f32 = 18.0;
const BODY_FOOT: f32 = 6.0;
/// The shortest the card gets in Glass, which fits it to its words.
const GLASS_MIN_H: f32 = 300.0;
const PAD: f32 = 30.0;
/// How long it takes to go.
const LEAVE: f32 = 0.16;

impl WhatsNewView {
    fn open(&mut self, content: Content, now: f64) {
        self.content = Some(content);
        self.since = now;
        self.leaving = None;
        self.problem = None;
    }

    /// Opens on the built-in entries not seen yet.
    pub fn show_whats_new(&mut self, entries: Vec<Entry>, now: f64) {
        if !entries.is_empty() {
            self.open(Content::WhatsNew(entries), now);
        }
    }

    /// Opens on a newer build, or keeps it for when the card now up goes.
    pub fn show_update(&mut self, entries: Vec<Entry>, offer: Offer, now: f64) {
        if self.content.is_some() {
            self.queued = Some((entries, offer));
        } else {
            self.open(Content::Update(entries, offer), now);
        }
    }

    /// Why the update did not start, shown on its card.
    pub fn refuse(&mut self, why: String) {
        self.problem = Some(why);
    }

    /// A card is up.
    pub(super) fn open_now(&self) -> bool {
        self.content.is_some()
    }

    /// A newer zip came since the first look (GitHub's): the next look's
    /// newest is offered again.
    pub fn offer_again(&mut self) {
        self.offered = false;
    }
}

impl App {
    /// At start: the card on this build's entries not seen yet. A first
    /// start (no launcher.ini before) counts them as seen.
    pub(super) fn whatsnew_at_start(&mut self, now: f64, first_start: bool) {
        let entries = whatsnew::parse(whatsnew::BUILT_IN);
        let newest = whatsnew::newest(&entries).unwrap_or_default().to_owned();
        match whatsnew::at_start(&entries, &self.settings.whats_new_seen, first_start) {
            whatsnew::Show::WhatsNew => {
                let unseen = whatsnew::newer_than(&entries, &self.settings.whats_new_seen)
                    .into_iter()
                    .cloned()
                    .collect();
                self.whatsnew.show_whats_new(unseen, now);
            }
            whatsnew::Show::Nothing => {
                if first_start {
                    self.settings.whats_new_seen = newest;
                }
            }
        }
    }

    /// The updater's first look found its zips: the newest newer one not
    /// skipped comes up in the card, with what it says changed since this
    /// build's newest entry.
    pub(super) fn offer_update(&mut self, ctx: &egui::Context) {
        if self.whatsnew.offered {
            return;
        }
        let found = self.newer_update();
        // One that goes in by itself is not asked about.
        if found.as_ref().is_some_and(|c| self.auto_takes(c)) {
            return;
        }
        self.whatsnew.offered = true;
        let Some(candidate) = found else {
            return;
        };
        let ours = whatsnew::parse(whatsnew::BUILT_IN);
        let ours = whatsnew::newest(&ours).unwrap_or_default().to_owned();
        let theirs = whatsnew::parse(candidate.whats_new.as_deref().unwrap_or_default());
        let entries: Vec<Entry> = theirs.into_iter().filter(|e| whatsnew::is_newer(&e.id, &ours)).collect();
        let place = self.waiting_place(&candidate);
        let offer = Offer {
            name: format!("{}  ·  {}", candidate.version, candidate.short()),
            commit: candidate.commit.clone(),
            place,
            candidate,
        };
        self.whatsnew.show_update(entries, offer, anim::now(ctx));
    }

    /// What a click on the card asked for.
    pub(super) fn whatsnew_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Close => {}
            Act::Skip(offer) => self.settings.update_skipped = offer.commit,
            Act::Install(offer) => self.install_update(ctx, offer),
        }
    }

    /// Update now: the updater takes it from here (`crate::update`); the
    /// card goes, or says why it could not start.
    fn install_update(&mut self, ctx: &egui::Context, offer: Offer) {
        match self.start_update(ctx, offer.candidate) {
            Ok(()) => self.whatsnew.leaving = Some(anim::now(ctx)),
            Err(why) => self.whatsnew.refuse(why),
        }
    }

    /// Once a frame, over everything else; what a click asked for comes back.
    pub(super) fn whatsnew_card(&mut self, ctx: &egui::Context) -> Option<Act> {
        let content = self.whatsnew.content.as_ref()?;
        let now = anim::now(ctx);
        let age = (now - self.whatsnew.since) as f32;
        let reduced = anim::reduced(ctx);
        let glass = super::glass::on();
        let come = if reduced {
            1.0
        } else if glass {
            // Glass: a sheet rising from the bottom on the spring.
            motion::spring(motion::progress(age, super::glass::tokens::SHEET))
        } else {
            motion::ease_out_expo(motion::progress(age, 0.42))
        };
        let go = match self.whatsnew.leaving {
            Some(at) => 1.0 - motion::progress((now - at) as f32, anim::secs(ctx, LEAVE)),
            None => 1.0,
        };
        let shown = come * go;
        if !reduced && (age < 2.0 || self.whatsnew.leaving.is_some()) {
            ctx.request_repaint();
        }

        let screen = ctx.content_rect();
        let w = WIDTH.min(screen.width() - 64.0).max(360.0);
        let tallest = (screen.height() - 96.0).clamp(380.0, 680.0);
        // Glass fits the sheet to its words (as tall as they were last
        // frame); Classic keeps one height.
        let words_id = Id::unique("whatsnew-words-h");
        let h = match ctx.data(|d| d.get_temp::<f32>(words_id)) {
            Some(words) if glass => fitted_height(words, tallest),
            _ => tallest,
        };
        let rise = if glass {
            super::glass::sheet::offset(come) + (1.0 - go) * 14.0
        } else {
            (1.0 - come) * 46.0 + (1.0 - go) * 14.0
        };
        let area = egui::Modal::default_area(Id::unique("whatsnew")).anchor(Align2::CENTER_CENTER, vec2(0.0, rise));
        let update = matches!(content, Content::Update(..));
        let mut act = None;
        let modal = egui::Modal::new(Id::unique("whatsnew"))
            .area(area)
            .frame(egui::Frame::NONE)
            .backdrop_color(if glass {
                super::glass::sheet::backdrop(shown)
            } else {
                Color32::from_black_alpha((170.0 * shown) as u8)
            })
            .show(ctx, |ui| {
                ui.multiply_opacity(shown);
                let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let entries: &[Entry] = match content {
                    Content::WhatsNew(e) | Content::Update(e, _) => e,
                };
                let head = Head::of(ui, rect, content, entries);
                paint_frame(ui, rect, head.height, age, reduced);
                header(ui, rect, &head, entries, age, reduced);
                // How tall the card asks to be: its words, and what the
                // title takes past one line.
                let words = body(ui, rect, head.height, entries, update, age, reduced) + head.height - HEADER;
                if ctx.data(|d| d.get_temp::<f32>(words_id)) != Some(words) {
                    ctx.data_mut(|d| d.insert_temp(words_id, words));
                    ctx.request_repaint();
                }
                act = footer(ui, rect, content, self.whatsnew.problem.as_deref());
            });
        if act.is_none() && modal.should_close() {
            act = Some(Act::Close);
        }
        if glass {
            // The page steps back behind the sheet.
            super::glass::sheet::step_back(ctx, shown);
        }
        // Leaving: gone once its exit has run.
        if let Some(at) = self.whatsnew.leaving
            && (now - at) as f32 >= anim::secs(ctx, LEAVE)
        {
            self.whatsnew.content = None;
            self.whatsnew.leaving = None;
            if let Some((entries, offer)) = self.whatsnew.queued.take() {
                self.whatsnew.open(Content::Update(entries, offer), now);
            }
            ctx.request_repaint();
            return None;
        }
        if self.whatsnew.leaving.is_some() {
            return None;
        }
        // What's new counts as seen however it is closed.
        if act.is_some()
            && let Some(Content::WhatsNew(entries)) = &self.whatsnew.content
            && let Some(newest) = whatsnew::newest(entries)
            && whatsnew::is_newer(newest, &self.settings.whats_new_seen)
        {
            self.settings.whats_new_seen = newest.to_owned();
        }
        match &act {
            Some(Act::Close | Act::Skip(_)) => self.whatsnew.leaving = Some(now),
            Some(Act::Install(_)) | None => {}
        }
        act
    }
}

/// The card: its glow, its body and its header band.
fn paint_frame(ui: &egui::Ui, rect: Rect, head: f32, age: f32, reduced: bool) {
    let p = ui.painter();
    if super::glass::on() {
        // Glass: a sheet at the top elevation, its header band a step up,
        // the mark's own glow behind the mark.
        use super::glass::{depth, tokens};
        depth::surface(p, rect, tokens::R_SHEET, 4.0, Color32::from_rgb(0x1C, 0x18, 0x31), depth::Tilt::NONE);
        let band = Rect::from_min_size(rect.min, vec2(rect.width(), head));
        p.rect_filled(band, CornerRadius { nw: 22, ne: 22, sw: 0, se: 0 }, tokens::white(4));
        p.rect_filled(Rect::from_min_size(pos2(rect.left(), band.bottom() - 1.0), vec2(rect.width(), 1.0)), 0.0, tokens::SEPARATOR);
        let mark = pos2(rect.left() + PAD + 30.0, band.top() + 58.0);
        for i in 0..8 {
            p.circle_filled(mark, 70.0 - i as f32 * 8.0, LOGO_PINK.gamma_multiply(0.014));
        }
        return;
    }
    // A warm glow round it, and a shadow under it.
    for i in (1..=6).rev() {
        let grow = i as f32 * 5.0;
        p.rect_filled(
            rect.expand(grow).translate(vec2(0.0, grow * 0.6)),
            14.0 + grow,
            Color32::from_black_alpha((26 - i * 3) as u8),
        );
    }
    let breathe = if reduced { 0.0 } else { 0.5 + 0.5 * (age * 1.6).sin() };
    for i in 1..=3 {
        let grow = i as f32 * 3.0;
        p.rect_stroke(
            rect.expand(grow),
            12.0 + grow,
            Stroke::new(1.0, ACCENT.gamma_multiply((0.10 - i as f32 * 0.025) * (0.6 + 0.4 * breathe))),
            StrokeKind::Outside,
        );
    }
    p.rect_filled(rect, 12.0, PANEL);
    let band = Rect::from_min_size(rect.min, vec2(rect.width(), head));
    p.rect_filled(band, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, RAISED);
    // The streetlight's glow behind the mark.
    let mark = pos2(rect.left() + PAD + 30.0, band.top() + 58.0);
    for i in 0..8 {
        let r = 70.0 - i as f32 * 8.0;
        p.circle_filled(mark, r, LOGO_PINK.gamma_multiply(0.018));
    }
    // A big, faint V in the band's right side, cut by its lower edge.
    let big = 170.0;
    let clip = Rect::from_min_max(pos2(band.center().x, band.top() + 1.0), pos2(band.right() - 20.0, band.bottom()));
    let faint = ui.painter().with_clip_rect(clip);
    paint_v(&faint, pos2(band.right() - 40.0 - big * 0.8, band.top() + 18.0), big, LOGO_PINK.gamma_multiply(0.05));
    // The band's edge, and a light running along it as the card comes up
    // (again every few seconds while loops may run).
    p.rect_filled(
        Rect::from_min_size(pos2(rect.left(), band.bottom() - 1.0), vec2(rect.width(), 1.0)),
        0.0,
        ACCENT.gamma_multiply(0.55),
    );
    let run = if reduced {
        None
    } else if age < 1.4 {
        Some(motion::ease_in_out(motion::progress(age - 0.25, 1.0)))
    } else {
        // A sweep over the first 2 s of every 5, then rest.
        anim::ambient_burst(ui.ctx(), 5.0, 0.4).map(|t| (t * 2.5).min(1.0))
    };
    if let Some(t) = run.filter(|t| *t > 0.0 && *t < 1.0) {
        let x = rect.left() + rect.width() * t;
        for (wide, alpha) in [(120.0, 0.25), (60.0, 0.5), (18.0, 1.0)] {
            let r = Rect::from_min_max(
                pos2((x - wide).max(rect.left()), band.bottom() - 1.5),
                pos2((x + wide * 0.3).min(rect.right()), band.bottom() + 0.5),
            );
            p.rect_filled(r, 0.0, ACCENT_HI.gamma_multiply(alpha));
        }
    }
    p.rect_stroke(rect, 12.0, Stroke::new(1.0, EDGE), StrokeKind::Inside);
}

/// The icon's V (`crate::icon_art`), `size` across, its box's corner at `at`.
fn paint_v(p: &egui::Painter, at: Pos2, size: f32, colour: Color32) {
    let pt = |x: f32, y: f32| pos2(at.x + x * size, at.y + y * size);
    for arm in [
        [(0.20, 0.22), (0.37, 0.22), (0.585, 0.80), (0.415, 0.80)],
        [(0.63, 0.22), (0.80, 0.22), (0.585, 0.80), (0.415, 0.80)],
    ] {
        p.add(Shape::convex_polygon(arm.iter().map(|&(x, y)| pt(x, y)).collect(), colour, Stroke::NONE));
    }
}

/// The header's words laid out for a card of one width, and how tall the
/// band is with them.
struct Head {
    eyebrow: &'static str,
    title: std::sync::Arc<egui::Galley>,
    line: String,
    height: f32,
}

impl Head {
    fn of(ui: &egui::Ui, rect: Rect, content: &Content, entries: &[Entry]) -> Self {
        let p = ui.painter();
        let (eyebrow, title, line) = match content {
            Content::WhatsNew(_) => {
                let first = entries.first();
                (
                    "What's new",
                    first.map_or("ViceLarp".to_owned(), |e| e.title.clone()),
                    format!(
                        "Build {}  ·  {}",
                        crate::VERSION,
                        first.map(|e| whatsnew::date(&e.id)).unwrap_or_default()
                    ),
                )
            }
            Content::Update(_, offer) => (
                "Update ready",
                "A newer ViceLarp is here".to_owned(),
                format!("{}  ·  {}", offer.name, offer.place),
            ),
        };
        // A title that fits keeps its full size; a longer one takes a second
        // line a little smaller, and only past two lines is it cut.
        let room = (rect.width() - 2.0 * PAD - WORDS_IN).max(40.0);
        let one = p.layout_no_wrap(title.clone(), display(TITLE_SIZE), TEXT);
        let one_h = one.size().y;
        let title = if one.size().x <= room {
            one
        } else {
            let mut job = egui::text::LayoutJob::single_section(title, egui::TextFormat::simple(display(TITLE_LONG), TEXT));
            job.wrap = egui::text::TextWrapping { max_width: room, max_rows: 2, ..Default::default() };
            p.layout_job(job)
        };
        let height = HEADER + (title.size().y - one_h).max(0.0);
        Self { eyebrow, title, line, height }
    }
}

/// How far the header's words stand in from the card's padding, past the mark.
const WORDS_IN: f32 = 78.0;
/// The card title's size when it fits on one line, and when it takes two.
const TITLE_SIZE: f32 = 30.0;
const TITLE_LONG: f32 = 24.0;

fn header(ui: &egui::Ui, rect: Rect, head: &Head, entries: &[Entry], age: f32, reduced: bool) {
    let p = ui.painter();
    // The mark pops in, a little past its size and back.
    let pop = if reduced { 1.0 } else { motion::overshoot(motion::progress(age - 0.1, 0.5)) };
    let tile = 60.0 * pop.max(0.0);
    let c = pos2(rect.left() + PAD + 30.0, rect.top() + 58.0);
    if tile > 1.0 {
        let r = Rect::from_center_size(c, vec2(tile, tile));
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(super::logo(ui.ctx()).id(), r, full, Color32::WHITE);
    }
    let x = rect.left() + PAD + WORDS_IN;
    let top = rect.top() + 26.0;
    let eyebrow_rect = widgets::paint_caps(p, pos2(x, top), Align2::LEFT_TOP, head.eyebrow, 11.0, ACCENT);
    // A lamp beside the eyebrow, lit.
    widgets::lamp(p, pos2(eyebrow_rect.right() + 10.0, eyebrow_rect.center().y), ACCENT_HI);
    p.galley(pos2(x - 1.0, top + 18.0), head.title.clone(), TEXT);
    // Under the title, however tall it is.
    let under = top + 58.0 + head.height - HEADER;
    p.text(pos2(x, under), Align2::LEFT_TOP, &head.line, regular(13.0), WEAK);
    // How much changed, by kind.
    let mut counts: Vec<(Kind, usize)> = Vec::new();
    for s in entries.iter().flat_map(|e| &e.sections) {
        match counts.iter_mut().find(|(k, _)| *k == s.kind) {
            Some((_, n)) => *n += s.items.len(),
            None => counts.push((s.kind, s.items.len())),
        }
    }
    let mut cx = x;
    let cy = under + 27.0;
    for (kind, n) in counts {
        let text = format!("{n} {}", kind.label());
        let galley = p.layout_job(widgets::caps_job(&text, display_strong(10.0), SOFT));
        let r = Rect::from_min_size(pos2(cx, cy), vec2(galley.size().x + 26.0, 18.0));
        p.rect_stroke(r, 9.0, Stroke::new(1.0, kind_colour(kind).gamma_multiply(0.5)), StrokeKind::Inside);
        p.circle_filled(pos2(r.left() + 9.0, r.center().y), 2.5, kind_colour(kind));
        p.galley(pos2(r.left() + 16.0, r.center().y - galley.size().y / 2.0), galley, SOFT);
        cx = r.right() + 8.0;
    }
}

fn kind_colour(kind: Kind) -> Color32 {
    match kind {
        Kind::New => ACCENT,
        Kind::Better => SOFT,
        Kind::Fixed => GOOD,
        Kind::Faster => ACCENT_HI,
    }
}

fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::New => Icon::Spark,
        Kind::Better => Icon::Gauge,
        Kind::Fixed => Icon::Check,
        Kind::Faster => Icon::Bolt,
    }
}

/// The body's words, scrolling; gives how tall they are.
fn body(ui: &mut egui::Ui, rect: Rect, head: f32, entries: &[Entry], update: bool, age: f32, reduced: bool) -> f32 {
    let inner = Rect::from_min_max(
        pos2(rect.left() + PAD, rect.top() + head + BODY_TOP),
        pos2(rect.right() - PAD + 12.0, rect.bottom() - FOOTER - BODY_FOOT),
    );
    let width = inner.width() - 14.0;
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("whatsnew-body")
            .max_height(inner.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 6.0;
                if entries.is_empty() && update {
                    ui.label(
                        egui::RichText::new(
                            "This zip does not list what changed since your build, \
                             but it is a newer build than the one you run.",
                        )
                        .font(regular(14.0))
                        .color(SOFT),
                    );
                }
                let mut row = 0usize;
                for (i, entry) in entries.iter().enumerate() {
                    if entries.len() > 1 {
                        if i > 0 {
                            ui.add_space(10.0);
                        }
                        let (r, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
                        let label = format!("{}  ·  {}", entry.title, whatsnew::date(&entry.id));
                        let t = widgets::paint_caps(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &label, 11.0, WEAK);
                        ui.painter().rect_filled(
                            Rect::from_min_max(pos2(t.right() + 12.0, r.center().y), pos2(r.right(), r.center().y + 1.0)),
                            0.0,
                            HAIRLINE,
                        );
                    }
                    for section in &entry.sections {
                        ui.add_space(6.0);
                        let e = arrive(age, row, reduced);
                        row += 1;
                        let (r, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
                        let r = r.translate(vec2(0.0, (1.0 - e) * 8.0));
                        let colour = kind_colour(section.kind).gamma_multiply(e);
                        let c = pos2(r.left() + 13.0, r.center().y);
                        ui.painter().circle_filled(c, 13.0, kind_colour(section.kind).gamma_multiply(0.14 * e));
                        ui.painter().circle_stroke(c, 13.0, Stroke::new(1.0, colour.gamma_multiply(0.6)));
                        widgets::paint_icon(ui.painter(), kind_icon(section.kind), c, 12.0, colour);
                        let label = widgets::paint_caps(
                            ui.painter(),
                            pos2(r.left() + 36.0, r.center().y),
                            Align2::LEFT_CENTER,
                            section.kind.label(),
                            12.0,
                            TEXT.gamma_multiply(e),
                        );
                        ui.painter().text(
                            pos2(label.right() + 10.0, r.center().y),
                            Align2::LEFT_CENTER,
                            section.items.len().to_string(),
                            regular(12.0),
                            FAINT.gamma_multiply(e),
                        );
                        for item in &section.items {
                            let e = arrive(age, row, reduced);
                            row += 1;
                            let galley = ui.painter().layout(item.clone(), regular(14.0), SOFT, width - 36.0);
                            let (r, _) = ui.allocate_exact_size(vec2(width, galley.size().y + 4.0), Sense::hover());
                            let r = r.translate(vec2((1.0 - e) * 12.0, 0.0));
                            ui.painter().circle_filled(
                                pos2(r.left() + 13.0, r.top() + 10.0),
                                2.5,
                                kind_colour(section.kind).gamma_multiply(e),
                            );
                            ui.painter().galley(pos2(r.left() + 36.0, r.top() + 1.0), galley, SOFT.gamma_multiply(e));
                        }
                    }
                }
                ui.add_space(8.0);
            })
            .content_size
            .y
    })
    .inner
}

/// The card's height for body words `words` tall, at most `tallest`.
fn fitted_height(words: f32, tallest: f32) -> f32 {
    (HEADER + BODY_TOP + words + BODY_FOOT + FOOTER).clamp(GLASS_MIN_H.min(tallest), tallest)
}

/// How far the `row`th line of the card has come in.
fn arrive(age: f32, row: usize, reduced: bool) -> f32 {
    if reduced {
        return 1.0;
    }
    let start = 0.3 + row.min(18) as f32 * 0.035;
    motion::ease_out(motion::progress(age - start, 0.28))
}

fn footer(ui: &mut egui::Ui, rect: Rect, content: &Content, problem: Option<&str>) -> Option<Act> {
    let band = Rect::from_min_max(pos2(rect.left(), rect.bottom() - FOOTER), rect.max);
    ui.painter().rect_filled(
        Rect::from_min_size(band.min, vec2(band.width(), 1.0)),
        0.0,
        HAIRLINE,
    );
    let mut act = None;
    let inner = band.shrink2(vec2(PAD, 0.0));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            match content {
                Content::WhatsNew(_) => {
                    if button(ui, None, "Let's go", true, true).clicked() {
                        act = Some(Act::Close);
                    }
                    ui.label(
                        egui::RichText::new("Shown once for each new build.  Esc closes it.")
                            .font(regular(12.0))
                            .color(FAINT),
                    );
                }
                Content::Update(_, offer) => {
                    if button(ui, None, "Update now", true, true).clicked() {
                        act = Some(Act::Install(offer.clone()));
                    }
                    if button(ui, None, "Later", false, true).clicked() {
                        act = Some(Act::Close);
                    }
                    if button(ui, None, "Skip this build", false, true).clicked() {
                        act = Some(Act::Skip(offer.clone()));
                    }
                    let note = problem.unwrap_or("Checked file by file; your saves and settings stay.");
                    let colour = if problem.is_some() { BAD } else { FAINT };
                    ui.add(egui::Label::new(egui::RichText::new(note).font(regular(12.0)).color(colour)).truncate());
                }
            }
        },
    );
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glass_sheet_fits_its_words_between_a_floor_and_the_window() {
        // One short entry: the floor, not a tall empty sheet.
        assert_eq!(fitted_height(40.0, 680.0), GLASS_MIN_H);
        // Words that fit: exactly as tall as they need.
        let need = HEADER + BODY_TOP + 300.0 + BODY_FOOT + FOOTER;
        assert_eq!(fitted_height(300.0, 680.0), need);
        // Many entries: the window's height, and the body scrolls.
        assert_eq!(fitted_height(2000.0, 680.0), 680.0);
        // A window shorter than the floor still wins.
        assert_eq!(fitted_height(40.0, 280.0), 280.0);
    }

    #[test]
    fn a_long_title_takes_a_second_line_and_a_short_one_stays_as_it_was() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::theme::classic_fonts());
        let entry = |title: &str| Entry { id: "2026-12-23.1".into(), title: title.into(), sections: Vec::new() };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, 500.0));
        let head = |title: &str| {
            let entries = vec![entry(title)];
            let content = Content::WhatsNew(entries.clone());
            let mut out = None;
            let mut pass = ctx.run_ui(egui::RawInput::default(), |ui| out = Some(Head::of(ui, rect, &content, &entries)));
            pass.textures_delta.clear();
            out.expect("laid out")
        };
        let short = head("Smoother and lighter");
        assert_eq!((short.title.rows.len(), short.height), (1, HEADER));
        let long = head("Test build: the game on an RX 580 and other old cards");
        assert_eq!(long.title.rows.len(), 2, "whole, on two lines");
        assert!(!long.title.elided);
        assert!(long.height > HEADER && long.height < HEADER + 40.0, "{}", long.height);
        // Past two lines the rest is cut, never a third.
        let more = head(&"A very long title of many words ".repeat(8));
        assert_eq!(more.title.rows.len(), 2);
        assert!(more.title.elided);
        // The chips stand clear of the band's edge.
        assert!(26.0 + 58.0 + 27.0 + 18.0 + 12.0 <= HEADER);
    }
}
