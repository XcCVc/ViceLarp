//! The Runs page's stutter map, in Glass only (Classic keeps its Freezes
//! section as it was): the last run as a strip, each hitch a mark where it
//! fell, red for a freeze and amber for a stutter, as tall as it was long,
//! over a band that warms where the run hitched most; under the pointer a
//! mark says when, how long, what was measured and what to do. The causes
//! of all the run's hitches as chips (one under the pointer picks out its
//! marks), and the longest (or the mark clicked) as the row to fix, with
//! the setting that answers it where the launcher has one. Read from
//! `logs\freezes.txt` (`crate::freezes`); nothing new runs for it.

use super::*;
use crate::cardtimes::SlowTimes;
use crate::freezes::{self, Coverage, Fix, Map};
use crate::ui::glass::rows::{self, Tone};
use crate::ui::glass::tokens as g;
use larp_core::hitches::Mark;

/// The strip's height: the marks above the band, the band, the times.
const STRIP_H: f32 = 92.0;
/// The tallest mark.
const MARK_H: f32 = 52.0;
/// How far from a mark the pointer still finds it.
const REACH: f32 = 7.0;

/// A mark's colour: Alert for a freeze, Sodium for a stutter.
fn mark_colour(m: &Mark) -> Color32 {
    if m.is_freeze() { g::ALERT } else { g::SODIUM }
}

/// The kept run the file is of: the latest that ended within ten minutes
/// of the file's writing.
pub(super) fn run_of(written: u64, kept: &[Run]) -> Option<&Run> {
    kept.iter().rev().find(|r| written > 0 && r.ended > 0 && r.ended.abs_diff(written) <= 600)
}

/// The map read, where it is of `run`.
fn of_run<'a>(read: &'a freezes::Read, kept: &[Run], run: &Run) -> Option<&'a Map> {
    read.map.as_ref().filter(|m| run_of(m.written, kept).is_some_and(|r| (r.number, r.ended) == (run.number, run.ended)))
}

/// The slow stretches of `run`, where the file read is of it.
pub(super) fn slows_of<'a>(read: &'a freezes::Read, kept: &[Run], run: &Run) -> &'a [larp_core::hitches::Slow] {
    of_run(read, kept, run).map_or(&[], |m| &m.slows)
}

/// What to try next after `run` (`items`) with what the recorder saw of it:
/// its stutters' main cause, then its worst slow stretch, first, with what
/// the card did in it (`times`: the slow stretches the latest run timed).
pub(super) fn told(items: Vec<advice::Advice>, read: &freezes::Read, kept: &[Run], run: &Run, times: &[SlowTimes]) -> Vec<advice::Advice> {
    let marks = of_run(read, kept, run).map_or(&[][..], |m| &m.marks);
    freezes::told(freezes::named(items, marks), slows_of(read, kept, run), run.timing_run(), times)
}

/// What the tooltip of `m` says.
fn mark_tip(ui: &mut egui::Ui, m: &Mark) {
    ui.set_max_width(360.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    ui.label(RichText::new(freezes::head(m)).font(g::strong(g::BODY)).color(g::TEXT));
    let mut cause = freezes::label(m.cause).to_owned();
    if !m.world {
        cause.push_str(" · at a loading screen or a menu");
    }
    ui.label(RichText::new(cause).font(g::strong(g::FOOTNOTE)).color(mark_colour(m)));
    ui.add(Label::new(RichText::new(freezes::measured(m.cause)).font(g::body(g::FOOTNOTE)).color(g::TEXT_2)).wrap());
    ui.add(Label::new(RichText::new(freezes::to_do(m.cause)).font(g::body(g::FOOTNOTE)).color(g::TEXT)).wrap());
    let hint = if freezes::fix(m.cause).is_some() { "Click it to keep it below, with its setting." } else { "Click it to keep it below." };
    ui.label(RichText::new(hint).font(g::body(g::CAPTION)).color(g::TEXT_3));
}

impl App {
    /// The stutter map section (Glass): the last run's hitches where they
    /// fell, or why there is no map.
    pub(super) fn stutter_map(&mut self, ui: &mut egui::Ui, kept: &[Run]) {
        let read = freezes::cached_all(&self.paths.logs());
        if read.map.is_none() && kept.is_empty() {
            // Nothing played yet: the page's other empty states say so.
            return;
        }
        let run = read.map.as_ref().and_then(|m| run_of(m.written, kept));
        let mut open = None;
        card_with(
            ui,
            Icon::Clock,
            "Stutter map",
            |ui| {
                if let Some(map) = &read.map {
                    let mut words = vec![run.map_or_else(|| "The last run".to_owned(), short_name)];
                    if map.played_s > 0 {
                        words.push(format!("{} played", fmt::play_time(map.played_s)));
                    }
                    ui.label(RichText::new(words.join("  ·  ")).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
                }
            },
            |ui| match &read.map {
                None => {
                    rows::empty_state(
                        ui,
                        Icon::Clock,
                        "No stutter map for this run",
                        "Runs played with this build show every hitch here, on a timeline of the run, with what \
                         caused it.",
                        None,
                    );
                }
                Some(map) if map.is_clear() => {
                    let played = if map.played_s > 0 { format!(" in {}", fmt::play_time(map.played_s)) } else { String::new() };
                    rows::empty_state(
                        ui,
                        Icon::Check,
                        "No hitches",
                        &format!("Not one frame of 50 ms or more stood out from the frames around it{played}."),
                        None,
                    );
                }
                Some(map) => open = map_body(ui, map, read.summary.as_ref()),
            },
        );
        if let Some(Fix::ShaderPrep) = open {
            let ctx = ui.ctx().clone();
            self.go(Page::Play, &ctx);
            super::super::glass::play::jump_to(&ctx, "Shaders");
        }
    }
}

/// The map: its headline, the strip, the causes, the row to fix and its
/// notes. The setting asked for, if one was.
pub(super) fn map_body(ui: &mut egui::Ui, map: &Map, summary: Option<&freezes::Summary>) -> Option<Fix> {
    let ctx = ui.ctx().clone();
    let pick_id = Id::unique("g-stutter-pick");
    let lit_id = Id::unique("g-stutter-lit");
    if let Some(s) = summary {
        ui.add(Label::new(RichText::new(&s.headline).font(g::strong(g::BODY)).color(g::TEXT)).wrap());
    }

    // The strip: laid out now, painted once the chips under it say which
    // cause the pointer picks out.
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, STRIP_H), Sense::click());
    let marks_shape = ui.painter().add(egui::Shape::Noop);
    let base = rect.top() + MARK_H + 8.0;
    let x_of = |at_ms: u64| rect.left() + freezes::place(map, at_ms, rect.width());
    let hovered = response
        .hover_pos()
        .and_then(|p| freezes::nearest(map, rect.width(), p.x - rect.left(), REACH))
        .map(|i| map.marks[i]);
    let mut picked: Option<u64> = ctx.data(|d| d.get_temp::<Option<u64>>(pick_id)).flatten();
    if response.clicked() {
        picked = hovered.map(|m| m.at_ms);
        ctx.data_mut(|d| d.insert_temp(pick_id, picked));
    }
    let picked = picked.and_then(|at| map.marks.iter().find(|m| m.at_ms == at).copied());
    if let Some(m) = hovered {
        response.clone().on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui_at_pointer(|ui| mark_tip(ui, &m));
    }

    // The causes of every hitch of the run, most first.
    ui.add_space(2.0);
    let mut lit: Option<&'static str> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (name, cause, n) in &map.legend {
            let r = rows::stat_chip(ui, &n.to_string(), name, Tone::Plain);
            if r.hovered() {
                lit = Some(*name);
            }
            r.on_hover_text(format!("{n} of the run's hitches. {}", freezes::measured(*cause)));
        }
    });
    // Which cause's marks stand out, faded in and out on the spring; the
    // last one lit is kept while it fades.
    let kept_lit: Option<&'static str> = ctx.data(|d| d.get_temp::<Option<&'static str>>(lit_id)).flatten();
    if lit.is_some() && lit != kept_lit {
        ctx.data_mut(|d| d.insert_temp(lit_id, lit));
    }
    let lit_name = lit.or(kept_lit);
    let dim = widgets::glide_with(&ctx, lit_id.with("t"), if lit.is_some() { 1.0 } else { 0.0 }, g::HOVER, motion::spring);

    // The row to fix: the mark clicked, else the longest.
    let mut open = None;
    if let Some(m) = picked.or(map.worst) {
        ui.add_space(4.0);
        let lead = if picked.is_some() { "Picked" } else { "Longest" };
        let title = format!("{lead}: {} · {}", freezes::head(&m), freezes::label(m.cause));
        let tint = mark_colour(&m);
        let fix = freezes::fix(m.cause);
        let detail = format!("{} {}", freezes::measured(m.cause), freezes::to_do(m.cause));
        rows::wrap_row(
            ui,
            "g-stutter-focus",
            Icon::Warn,
            tint,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&title).font(g::strong(g::BODY)).color(g::TEXT));
                    if let Some(Fix::ShaderPrep) = fix {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if button(ui, None, "Open shader prep", true, true)
                                .on_hover_text("The Shaders card on the Play page")
                                .clicked()
                            {
                                open = fix;
                            }
                        });
                    }
                });
            },
            &detail,
        );
    }
    // The stretches the frame rate sank and stayed: the worst few.
    if let Some(s) = summary {
        for slow in &s.slows {
            icon_line(ui, Icon::Warn, slow, g::SODIUM);
        }
    }
    let mut notes: Vec<String> = Vec::new();
    match map.coverage {
        Coverage::Every => {}
        Coverage::Last { shown, of } => {
            notes.push(format!("The map shows the last {shown} of the run's {of} hitches; the chips count all of them."))
        }
        Coverage::Records { shown, of } => notes.push(format!(
            "This run was logged before the map: it shows the {shown} longest and latest of its {of} hitches."
        )),
    }
    if let Some(note) = summary.and_then(|s| s.note.clone()) {
        notes.push(note);
    }
    for note in &notes {
        icon_line(ui, Icon::Info, note, WEAK);
    }
    ui.label(
        RichText::new(
            "Red: a freeze, half a second or more. Amber: a shorter stutter. Faint: at a loading screen or a menu. \
             Shaded: the frame rate sank and stayed low. Hover a mark for what happened; each one is in logs\\freezes.txt.",
        )
            .font(g::body(g::CAPTION))
            .color(g::TEXT_3),
    );

    // Now the strip itself.
    let grow = anim::sweep(&ctx, 0.12, motion::SLOW);
    let mut shapes: Vec<egui::Shape> = Vec::with_capacity(map.marks.len() * 2 + 64);
    // The band: warmer where the run spent more of its time in hitches.
    let band = egui::Rect::from_min_max(pos2(rect.left(), base + 2.0), pos2(rect.right(), base + 8.0));
    shapes.push(egui::Shape::rect_filled(band, g::corner(3.0), g::white(7)));
    let heat = freezes::heat(map, ((rect.width() / 12.0) as usize).clamp(12, 120));
    let step = band.width() / heat.len() as f32;
    for (i, h) in heat.iter().enumerate() {
        if *h <= 0.0 {
            continue;
        }
        let x = band.left() + step * i as f32;
        let cell = egui::Rect::from_min_max(pos2(x, band.top()), pos2((x + step).min(band.right()), band.bottom()));
        shapes.push(egui::Shape::rect_filled(cell, 0.0, g::fade(g::ALERT, (0.22 + 0.68 * h) * grow)));
    }
    // The stretches held at a low frame rate: a wash behind the marks, over
    // the time they took.
    for s in &map.slows {
        let left = x_of(s.from_ms);
        let right = x_of(s.mean.at_ms).max(left + 3.0).min(rect.right().max(left + 3.0));
        let wash = egui::Rect::from_min_max(pos2(left, base - MARK_H * grow), pos2(right, band.bottom()));
        shapes.push(egui::Shape::rect_filled(wash, g::corner(4.0), g::fade(g::SODIUM, 0.16)));
        let cap = egui::Rect::from_min_max(wash.min, pos2(wash.right(), wash.top() + 2.0));
        shapes.push(egui::Shape::rect_filled(cap, g::corner(1.0), g::fade(g::SODIUM, 0.75 * grow)));
    }
    // A guide under the mark the pointer is on, or the one picked.
    for (m, alpha) in [(picked, 0.22), (hovered, 0.35)] {
        if let Some(m) = m {
            let x = x_of(m.at_ms);
            shapes.push(egui::Shape::line_segment([pos2(x, rect.top()), pos2(x, band.bottom())], Stroke::new(1.0, g::white((alpha * 100.0) as u8))));
        }
    }
    // The marks, shortest first so the long ones stand in front.
    let mut order: Vec<&Mark> = map.marks.iter().collect();
    order.sort_by_key(|m| m.us);
    for m in order {
        let x = x_of(m.at_ms);
        let h = MARK_H * freezes::height(m.us) * grow;
        let w = if m.is_freeze() { 3.5 } else { 2.5 };
        let mut alpha = if m.world { 1.0 } else { 0.45 };
        if lit_name.is_some_and(|name| name != freezes::label(m.cause)) {
            alpha *= 1.0 - 0.8 * dim;
        }
        let colour = g::fade(mark_colour(m), alpha);
        let stem = egui::Rect::from_min_max(pos2(x - w / 2.0, base - h), pos2(x + w / 2.0, base));
        shapes.push(egui::Shape::rect_filled(stem, g::corner(w / 2.0), colour));
        let on = hovered.is_some_and(|o| o.at_ms == m.at_ms) || picked.is_some_and(|o| o.at_ms == m.at_ms);
        if on {
            shapes.push(egui::Shape::circle_filled(pos2(x, base - h), w + 1.5, colour));
            shapes.push(egui::Shape::circle_stroke(pos2(x, base - h), w + 3.0, Stroke::new(1.2, g::TEXT)));
        }
    }
    // The times under the band: the start, the middle and the end.
    let y = band.bottom() + 6.0;
    for (at, align) in [(0, Align2::LEFT_TOP), (map.span_ms / 2, Align2::CENTER_TOP), (map.span_ms, Align2::RIGHT_TOP)] {
        let galley = ui.painter().layout_no_wrap(freezes::clock(at), g::body(g::CAPTION), g::TEXT_3);
        let pos = align.anchor_size(pos2(x_of(at), y), galley.size()).min;
        shapes.push(egui::Shape::galley(pos, galley, g::TEXT_3));
    }
    ui.painter().set(marks_shape, egui::Shape::Vec(shapes));
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(ended: u64, number: u32) -> Run {
        let mut run = Run::parse_line("fps=100|p99=12|low=70").expect("a run");
        run.ended = ended;
        run.number = number;
        run
    }

    #[test]
    fn slow_stretches_are_only_said_of_the_run_they_are_of() {
        let report = larp_core::hitches::parse(freezes::PREVIEW_FILE).unwrap();
        let read = freezes::Read { summary: None, map: freezes::map(&report) };
        let runs = [kept(report.written - 90_000, 1), kept(report.written + 4, 2)];
        assert_eq!(slows_of(&read, &runs, &runs[1]).len(), 1);
        assert!(slows_of(&read, &runs, &runs[0]).is_empty(), "an earlier run");
        assert!(slows_of(&read, &runs[..1], &runs[0]).is_empty(), "a file of no run kept");
        assert!(slows_of(&freezes::Read::default(), &runs, &runs[1]).is_empty());
        // Nor is anything else of another run's file.
        let timing = || vec![advice::Advice { tone: advice::Tone::Try, title: "Time it".into(), why: String::new(), apply: Some(Apply::CardTimes(true)) }];
        assert_eq!(told(timing(), &read, &runs, &runs[0], &[]), timing());
        assert_ne!(told(timing(), &read, &runs, &runs[1], &[]), timing());
    }

    #[test]
    fn the_file_is_named_by_the_kept_run_that_ended_with_it() {
        let runs = [kept(1_000, 1), kept(5_000, 2), kept(5_200, 3)];
        assert_eq!(run_of(5_100, &runs).map(|r| r.number), Some(3), "the latest near it");
        assert_eq!(run_of(1_500, &runs).map(|r| r.number), Some(1));
        assert_eq!(run_of(9_000, &runs), None, "none within ten minutes");
        assert_eq!(run_of(0, &runs), None, "not known when it was written");
        assert_eq!(run_of(5_000, &[]), None);
    }

    #[test]
    fn freezes_are_red_and_stutters_amber() {
        let m = |us| Mark { at_ms: 0, us, cause: larp_core::hitches::Cause::Unknown, world: true };
        assert_eq!(mark_colour(&m(500_000)), g::ALERT);
        assert_eq!(mark_colour(&m(499_999)), g::SODIUM);
    }
}
