//! The Runs page as one dashboard (Glass, a wide window): the kept runs as
//! a list at the left to pick from, and beside it the picked run (the
//! newest at first): its figures large, its hitches across the page when
//! the run left a map of them, what changed against the run before it (or
//! the one picked to set it against) and, for the newest, what to try
//! next. Only what the run recorded is drawn.

use super::*;
use crate::freezes;
use crate::ui::glass::rows::{self, Figure, Tone};
use crate::ui::glass::tokens as g;
use crate::ui::glass::widgets as gw;
use crate::ui::glass::depth;

/// The least width the dashboard takes; below it the page stands as its
/// sections, one under another.
pub(super) const DASH_MIN: f32 = 860.0;
/// The list's width, from its least to its most, and the gap beside it.
const LIST_W: (f32, f32) = (240.0, 300.0);
const GAP: f32 = 32.0;
/// A kept run's line in the list.
const LINE_H: f32 = 64.0;

/// The list's width and the picked run's in `width`; none when too narrow.
pub(super) fn columns(width: f32) -> Option<(f32, f32)> {
    if width < DASH_MIN {
        return None;
    }
    let list = (width * 0.25).clamp(LIST_W.0, LIST_W.1);
    Some((list, width - list - GAP))
}

/// A run's key: its count and its end (a run kept moves the places).
type Key = (u32, u64);

fn key(r: &Run) -> Key {
    (r.number, r.ended)
}

/// The run picked (else the newest) and the run it is set against (the one
/// picked for that, else the one before it), as places in `kept`.
fn focus(kept: &[Run], pick: Option<Key>, against: Option<Key>) -> Option<(usize, Option<usize>)> {
    let last = kept.len().checked_sub(1)?;
    let find = |k: Key| kept.iter().position(|r| key(r) == k);
    let at = pick.and_then(find).unwrap_or(last);
    let other = against.and_then(find).filter(|&i| i != at).or(at.checked_sub(1));
    Some((at, other))
}

/// The run's own figures: caption, value, unit and its row in a
/// comparison; none it did not record.
fn figures(run: &Run) -> Vec<(&'static str, String, &'static str, &'static str)> {
    let r = &run.report;
    let mut out = vec![("Average", format!("{:.1}", r.average_fps), "fps", "Average")];
    if r.low1_fps > 0.0 {
        out.push(("1% low", format!("{:.1}", r.low1_fps), "fps", "1% low"));
    }
    if r.p99_ms > 0.0 {
        out.push(("99th percentile", format!("{:.2}", r.p99_ms), "ms", "99th percentile"));
    }
    if let Some(shown) = r.on_screen_fps {
        out.push(("On screen", format!("{shown:.0}"), "fps", "On screen (frame generation)"));
    }
    if run.seconds > 0 {
        out.push(("Played", fmt::play_time(run.seconds), "", "Played"));
    }
    out
}

/// The figures' size for `n` of them in `width`: large while each has
/// room for its value and unit ("15.40 ms"), smaller as they get narrow.
fn figure_size(width: f32, n: usize) -> f32 {
    let each = (width - 32.0 * (n.max(1) as f32 - 1.0)) / n.max(1) as f32;
    (each / 4.6).clamp(24.0, 44.0)
}

/// Whether the run's part shows the map of hitches: the run it is of, or
/// the newest when the map is of no run kept (as the stutter map had it).
fn shows_map(map_of: Option<Key>, run: Key, newest: bool) -> bool {
    map_of.map_or(newest, |k| k == run)
}

/// What the dashboard keeps between frames: the run picked and the one it
/// is set against, by key.
#[derive(Clone, Copy, Default)]
struct Picked {
    run: Option<Key>,
    against: Option<Key>,
}

fn picked_id() -> Id {
    Id::unique("runs-dash-picked")
}

impl App {
    /// The dashboard in `width`; false when there is no room for it.
    pub(super) fn runs_dash(&mut self, ui: &mut egui::Ui, kept: &[Run], found: Option<&Found>, now: u64) {
        let Some((list_w, main_w)) = columns(ui.available_width()) else { return };
        let ctx = ui.ctx().clone();
        let mut picked: Picked = ctx.data(|d| d.get_temp(picked_id())).unwrap_or_default();
        let Some((mut at, _)) = focus(kept, picked.run, picked.against) else { return };
        // The arrow keys walk the list while no field has the keyboard.
        let keys = !crate::ui::qol::sheet_up(&ctx) && ctx.memory(|m| m.focused().is_none());
        if keys {
            let (up, down) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
            // The list is newest first: up is newer.
            let next = if up { (at + 1).min(kept.len() - 1) } else if down { at.saturating_sub(1) } else { at };
            if next != at {
                at = next;
                picked = Picked { run: Some(key(&kept[at])), against: None };
            }
        }
        let (at, other) = focus(kept, picked.run, picked.against).unwrap_or((at, None));
        let mut acts = Acts::default();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.allocate_ui_with_layout(vec2(list_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(list_w);
                run_list(ui, kept, at, now, &mut acts);
            });
            ui.allocate_ui_with_layout(vec2(main_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(main_w);
                ui.spacing_mut().item_spacing.y = 8.0;
                self.run_part(ui, kept, at, other, found, now, &mut acts);
            });
        });
        if let Some(i) = acts.pick {
            picked = Picked { run: Some(key(&kept[i])), against: None };
        }
        if let Some(i) = acts.against {
            picked.against = Some(key(&kept[i]));
        }
        ctx.data_mut(|d| d.insert_temp(picked_id(), picked));
        if let Some(apply) = acts.apply {
            apply.set(&mut self.settings);
            self.toast(&ctx, Icon::Check, GOOD, apply.done());
        }
        if acts.copy {
            let card = self.card.as_ref().map(|c| c.summary());
            // The card's time belongs to the newest run only.
            let newest = at + 1 == kept.len();
            let source = found.filter(|_| newest).map(|f| log_name(&f.log));
            let times = found.zip(source.as_deref()).map(|(f, s)| (&f.times, s));
            let text = runs::report(crate::VERSION, card.as_deref(), Some(&kept[at]), other.map(|i| &kept[i]), times);
            ctx.copy_text(text);
            self.toast(&ctx, Icon::Check, GOOD, "Report copied: paste it where you keep notes or ask for help.");
        }
        if acts.report {
            self.problems_zip();
        }
        if let Some(freezes::Fix::ShaderPrep) = acts.fix {
            self.go(Page::Play, &ctx);
            super::super::glass::play::jump_to(&ctx, "Shaders");
        }
    }

    /// The picked run: its head, its figures, its hitches, what changed and,
    /// for the newest, what to try next.
    #[allow(clippy::too_many_arguments)]
    fn run_part(&self, ui: &mut egui::Ui, kept: &[Run], at: usize, other: Option<usize>, found: Option<&Found>, now: u64, acts: &mut Acts) {
        let run = &kept[at];
        let newest = at + 1 == kept.len();
        let against = other.map(|i| &kept[i]);
        let c = against.map(|o| runs::compare(run, o));

        // The head: its name large, when and how long, its tags, Copy report.
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.label(RichText::new(short_name(run)).font(g::display(26.0)).color(g::TEXT)).on_hover_text(runs::when(run.ended));
                    if newest {
                        rows::icon_chip(ui, None, "Latest", Tone::Tide);
                    }
                    tags(ui, run);
                });
                let mut when = Vec::new();
                if run.ended > 0 {
                    when.push(format!("Ended {}", fmt::ago(run.ended, now)));
                }
                if let Some(o) = against {
                    when.push(format!("against {}", short_name(o)));
                }
                if !when.is_empty() {
                    ui.label(RichText::new(when.join("  ·  ")).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if widgets::copy_button(ui, "Copy report", false, true)
                    .on_hover_text("This run and the one it is set against, as plain text to paste in a message")
                    .clicked()
                {
                    acts.copy = true;
                }
            });
        });
        ui.add_space(10.0);

        // Its figures large, each with its change against the other run.
        let change = |row_label: &str| {
            let c = c.as_ref()?;
            c.rows
                .iter()
                .find(|row| row.label == row_label)
                .filter(|row| !row.delta.is_empty())
                .map(|row| (row.delta.clone(), verdict_colour(judged(c, row.verdict)), ""))
        };
        let shown: Vec<Figure> = figures(run)
            .into_iter()
            .map(|(caption, value, unit, row)| Figure { caption, value, unit, change: change(row) })
            .collect();
        let size = figure_size(ui.available_width(), shown.len());
        rows::figure_band(ui, &shown, size);
        ui.add_space(gw::SECTION_GAP - 8.0);

        // Its hitches across the page, when this run left a map of them.
        let read = freezes::cached_all(&self.paths.logs());
        if let Some(map) = read.map.as_ref().filter(|m| shows_map(stuttermap::run_of(m.written, kept).map(key), key(run), newest)) {
            let stray = stuttermap::run_of(map.written, kept).is_none();
            gw::card_with(ui, "Hitches", |_| {}, |ui| {
                if stray {
                    // A run that crashed leaves its map and no figures.
                    ui.label(RichText::new(if map.written > 0 { format!("From a run that was not kept, {}.", fmt::ago(map.written, now)) } else { "From a run that was not kept.".to_owned() }).font(g::body(g::FOOTNOTE)).color(g::SODIUM));
                    ui.add_space(4.0);
                }
                if map.is_clear() {
                    rows::empty_state(ui, Icon::Check, "No hitches", "Not one frame of 50 ms or more stood out from the frames around it.", None);
                } else if let Some(fix) = stuttermap::map_body(ui, map, read.summary.as_ref()) {
                    acts.fix = Some(fix);
                }
            });
        }

        // What the graphics card did in its frames, where it timed some.
        let timed = if newest { self.card_samples_of(run) } else { Vec::new() };
        let picked = cardbar::picked(&timed);
        if !picked.is_empty() {
            // These figures are what a report is wanted for: made from here.
            let (can_zip, words) = (self.problems.can_zip(), self.report_words());
            let report = |ui: &mut egui::Ui| {
                acts.report = button(ui, Some(Icon::Log), "Make a report", false, can_zip).on_hover_text(words).clicked();
            };
            gw::card_with(ui, "Graphics card", report, |ui| {
                cardbar::body(ui, &picked);
                self.problems_zip_line(ui);
            });
        }

        // What changed against the other run: whether the two compare, and
        // the switches that differ; the other run can be picked.
        gw::card_with(ui, "What changed", |ui| {
            if kept.len() > 1 {
                let open = Id::unique("runs-against-open");
                let words = against.map_or_else(|| "Pick a run".to_owned(), |o| run_name(o, now));
                let shown = egui::ComboBox::from_id_salt("runs-against")
                    .width(300.0)
                    .selected_text(RichText::new(words).color(g::TEXT))
                    .icon(widgets::chevron_icon(open))
                    .show_ui(ui, |ui| super::super::padnav::follows(ui, |ui| {
                        for (i, r) in kept.iter().enumerate().rev().filter(|(i, _)| *i != at) {
                            if ui.selectable_label(Some(i) == other, picker_name(r, now)).clicked() {
                                acts.against = Some(i);
                            }
                        }
                    }));
                if shown.inner.is_none() {
                    widgets::folded(ui, open);
                }
                widgets::field_light(ui, &shown.response);
            }
        }, |ui| match (&c, against) {
            (Some(c), Some(o)) => what_changed(ui, run, o, c),
            _ => {
                rows::empty_state(
                    ui,
                    Icon::Clock,
                    "Play once more to compare",
                    "The next run shows beside this one, with the switches that changed.",
                    None,
                );
            }
        });

        // What to try next, from the newest run's own figures.
        if newest {
            let items = advice::advise_on(run, against, found.map(|f| &f.times), self.refresh_hz);
            let items = crate::buildwatch::told(items, kept, &self.settings.mod_runs);
            let items = stuttermap::told(items, &read, kept, run, &timed);
            if !items.is_empty() {
                gw::card_with(ui, "What to try next", |_| {}, |ui| {
                    if let Some(apply) = glassview::advice_rows(ui, &items, &self.settings) {
                        acts.apply = Some(apply);
                    }
                });
            }
        }
    }
}

/// What a click on the dashboard asked for, done once it is drawn.
#[derive(Default)]
struct Acts {
    pick: Option<usize>,
    against: Option<usize>,
    copy: bool,
    report: bool,
    apply: Option<Apply>,
    fix: Option<freezes::Fix>,
}

/// The runs kept, newest first, on one glass surface: a line each with its
/// name, when it ended and its average, a bar of it on the scale of the
/// fastest; the picked one lit. A click picks.
fn run_list(ui: &mut egui::Ui, kept: &[Run], at: usize, now: u64, acts: &mut Acts) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Kept runs").font(g::strong(g::FOOTNOTE)).color(g::TEXT_2));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(format!("{} of {}", kept.len(), runs::KEPT)).font(g::body(g::CAPTION)).color(g::TEXT_3))
                .on_hover_text("Each run is kept when the game closes; past this many the oldest goes");
        });
    });
    ui.add_space(2.0);
    let most = kept.iter().map(|r| r.report.average_fps).fold(0.0, f64::max).max(1.0);
    let bg = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.0;
        for (row, (i, run)) in kept.iter().enumerate().rev().enumerate() {
            if list_line(ui, run, i == at, i + 1 == kept.len(), most, row, now) {
                acts.pick = Some(i);
            }
        }
    });
    let mut shapes = Vec::with_capacity(5);
    depth::surface_shapes(&mut shapes, inner.response.rect, g::R_GROUP, 1.0, g::GLASS, depth::Tilt::NONE);
    ui.painter().set(bg, egui::Shape::Vec(shapes));
    ui.add_space(6.0);
    ui.label(RichText::new("↑ ↓ pick a run").font(g::body(g::CAPTION)).color(g::TEXT_3));
}

/// One kept run's line; whether it was clicked.
fn list_line(ui: &mut egui::Ui, run: &Run, picked: bool, newest: bool, most: f64, row: usize, now: u64) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), LINE_H), Sense::click());
    let p = ui.painter().clone();
    let over = response.hovered();
    if picked || over {
        p.rect_filled(rect, g::corner(g::R_CONTROL), g::white(if picked { 12 } else { 5 }));
    }
    if picked {
        let bar = Rect::from_min_size(pos2(rect.left() + 3.0, rect.top() + 14.0), vec2(3.0, rect.height() - 28.0));
        p.rect_filled(bar, g::corner(2.0), g::accent());
    }
    let left = rect.left() + 16.0;
    let right = rect.right() - 12.0;
    let name = if newest { format!("{}  ·  latest", short_name(run)) } else { short_name(run) };
    p.text(pos2(left, rect.top() + 12.0), Align2::LEFT_TOP, name, g::strong(g::BODY), g::TEXT);
    let mut when = if run.ended > 0 { fmt::ago(run.ended, now) } else { String::new() };
    if run.compile_run() {
        when = format!("{when}  ·  compile run").trim_start_matches("  ·  ").to_owned();
    } else if run.timing_run() {
        when = format!("{when}  ·  timing run").trim_start_matches("  ·  ").to_owned();
    }
    p.text(pos2(left, rect.top() + 32.0), Align2::LEFT_TOP, when, g::body(g::CAPTION), g::TEXT_3);
    let fig = format!("{:.1}", run.report.average_fps);
    let unit = p.layout_no_wrap("fps".to_owned(), g::body(g::CAPTION), g::TEXT_3);
    let unit_w = unit.size().x;
    p.galley(pos2(right - unit_w, rect.top() + 17.0), unit, g::TEXT_3);
    p.text(pos2(right - unit_w - 4.0, rect.top() + 12.0), Align2::RIGHT_TOP, fig, g::strong(g::HEADLINE), if picked { g::TEXT } else { g::TEXT_2 });
    // The average on the scale of the fastest kept, its 1% low a mark.
    let grow = anim::sweep(ui.ctx(), 0.15 + row as f32 * 0.03, motion::SLOW);
    let y = rect.bottom() - 10.0;
    let span = right - left;
    p.rect_filled(Rect::from_min_max(pos2(left, y - 1.0), pos2(right, y + 1.0)), 1.0, g::white(8));
    let share = |v: f64| (v / most).clamp(0.0, 1.0) as f32 * grow;
    let ink = if picked { g::TIDE } else { g::TEXT_3 };
    p.rect_filled(Rect::from_min_max(pos2(left, y - 1.5), pos2(left + span * share(run.report.average_fps), y + 1.5)), 1.5, ink);
    if run.report.low1_fps > 0.0 {
        let lx = left + span * share(run.report.low1_fps);
        p.rect_filled(Rect::from_center_size(pos2(lx, y), vec2(1.5, 7.0)), 0.0, g::fade(g::TEXT, grow));
    }
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{}\n{}", runs::when(run.ended), figures_line(run)));
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, picked, short_name(run)));
    response.clicked()
}

/// Whether the two runs compare, and the switches that differ.
fn what_changed(ui: &mut egui::Ui, run: &Run, other: &Run, c: &runs::Comparison) {
    if let Some(why) = &c.not_comparable {
        callout(ui, Icon::Warn, WARN, why);
        ui.add_space(6.0);
    }
    if c.switches_unknown || run.switches.is_empty() || other.switches.is_empty() {
        icon_line(ui, Icon::Info, "Not known: one of the two was kept before the launcher kept the switches a run starts with.", WEAK);
    } else if c.changed.is_empty() {
        icon_line(ui, Icon::Check, "No switch changed: both runs started with the same ones.", SOFT);
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for change in &c.changed {
                rows::icon_chip(ui, Some(Icon::Bolt), &change.line(), Tone::Tide);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(n: u32, ended: u64, line: &str) -> Run {
        let mut r = Run::parse_line(line).expect("a run");
        r.number = n;
        r.ended = ended;
        r
    }

    #[test]
    fn the_dashboard_takes_a_wide_column_and_gives_the_list_its_share() {
        assert_eq!(columns(DASH_MIN - 1.0), None);
        assert_eq!(columns(600.0), None);
        for w in (860..2400).step_by(7) {
            let w = w as f32;
            let (list, main) = columns(w).expect("room");
            assert!((LIST_W.0..=LIST_W.1).contains(&list), "{w}: {list}");
            assert!(main >= 560.0 && main > list, "{w}: {main}");
            assert!((list + GAP + main - w).abs() < 0.01, "{w}");
        }
    }

    #[test]
    fn the_figures_shrink_to_keep_their_units_in_sight() {
        // Five figures in the dashboard of a 2560 window: large.
        assert!(figure_size(1100.0, 5) > 40.0);
        assert_eq!(figure_size(2000.0, 3), 44.0, "never past 44");
        // In a 1280 window: smaller, never under 24.
        let small = figure_size(660.0, 5);
        assert!(small < 30.0 && small >= 24.0, "{small}");
        assert_eq!(figure_size(200.0, 5), 24.0);
        for w in (300..2400).step_by(50) {
            for n in 1..=6 {
                let s = figure_size(w as f32, n);
                assert!((24.0..=44.0).contains(&s), "{w} {n}: {s}");
            }
        }
    }

    #[test]
    fn the_hitches_show_with_their_run_or_the_newest() {
        assert!(shows_map(Some((3, 30)), (3, 30), false));
        assert!(!shows_map(Some((3, 30)), (4, 40), true), "another run's map");
        assert!(shows_map(None, (4, 40), true), "of no run kept: with the newest");
        assert!(!shows_map(None, (2, 20), false));
    }

    #[test]
    fn the_newest_run_is_shown_against_the_one_before_until_one_is_picked() {
        let kept: Vec<Run> = (1..=4).map(|n| run(n, 1000 * n as u64, "fps=60|p99=20|low=40")).collect();
        assert_eq!(focus(&[], None, None), None);
        assert_eq!(focus(&kept[..1], None, None), Some((0, None)), "one run: nothing to set it against");
        assert_eq!(focus(&kept, None, None), Some((3, Some(2))));
        // A run picked: it, against the one before it.
        assert_eq!(focus(&kept, Some((2, 2000)), None), Some((1, Some(0))));
        assert_eq!(focus(&kept, Some((1, 1000)), None), Some((0, None)));
        // Set against another: that one, never itself.
        assert_eq!(focus(&kept, None, Some((1, 1000))), Some((3, Some(0))));
        assert_eq!(focus(&kept, Some((4, 4000)), Some((4, 4000))), Some((3, Some(2))));
        // A key no run has any more (it was dropped): the default.
        assert_eq!(focus(&kept, Some((9, 9)), Some((8, 8))), Some((3, Some(2))));
    }

    #[test]
    fn only_the_figures_a_run_recorded_are_shown() {
        let full = run(3, 10, "fps=61.2|p99=21.5|low=44|secs=4320|screen=118");
        let words: Vec<_> = figures(&full).into_iter().map(|(c, v, u, _)| format!("{c} {v} {u}")).collect();
        assert_eq!(words, ["Average 61.2 fps", "1% low 44.0 fps", "99th percentile 21.50 ms", "On screen 118 fps", "Played 1 h 12 min "]);
        let bare = run(1, 10, "fps=58|p99=0|low=0");
        let captions: Vec<_> = figures(&bare).into_iter().map(|f| f.0).collect();
        assert_eq!(captions, ["Average"], "no 1% low, no 99th percentile, no time played: none drawn");
        // Each figure's row in a comparison, for its change.
        assert_eq!(figures(&full).iter().map(|f| f.3).collect::<Vec<_>>(), ["Average", "1% low", "99th percentile", "On screen (frame generation)", "Played"]);
    }
}
