//! What the graphics card did in a frame of the newest run (Glass): a bar
//! for each few frames the run timed by itself (`larp_gpu::cardzones::
//! samples`), as long as one of their frames, filled by the kinds of work
//! the card ran in it, the heaviest first and brightest, each named with
//! its time below. What is left of the bar is the rest of the frame.

use super::*;
use crate::cardtimes::{Of, Sample};
use crate::freezes;
use crate::ui::glass::tokens as g;

const BAR_H: f32 = 14.0;
/// The kinds named; what is under [`LEAST`] of the frame joins "other".
const KINDS: usize = 5;
const LEAST: f64 = 0.02;

/// The samples to draw of `all`: usual play as last timed, then the slowest
/// stretch.
pub(super) fn picked(all: &[Sample]) -> Vec<&Sample> {
    let usual = all.iter().rev().find(|s| s.of == Of::Usual);
    let slow = all
        .iter()
        .filter(|s| s.of == Of::Slow)
        .min_by(|a, b| a.fps.total_cmp(&b.fps));
    usual.into_iter().chain(slow).collect()
}

/// A sample's head: "Usual play, 47 fps at 12:31".
fn head(s: &Sample) -> String {
    let of = match s.of {
        Of::Usual => "Usual play",
        Of::Slow => "The slowest stretch",
    };
    format!(
        "{of}, {:.0} fps at {}",
        s.fps,
        freezes::clock(s.from_s * 1000)
    )
}

/// The kinds of work in the bar with their ms, the heaviest first, "other"
/// last.
fn parts(s: &Sample) -> Vec<(&'static str, f64)> {
    let least = LEAST * 1000.0 / s.fps.max(1.0);
    let (mut named, mut other) = (Vec::new(), 0.0);
    for (kind, ms) in cardtimes::parts(&s.times) {
        if kind == Kind::Other || ms < least || named.len() == KINDS {
            other += ms;
        } else {
            named.push((kind.words(), ms));
        }
    }
    if other >= least {
        named.push((Kind::Other.words(), other));
    }
    named
}

/// Draws `samples` ([`picked`]).
pub(super) fn body(ui: &mut egui::Ui, samples: &[&Sample]) {
    for (i, s) in samples.iter().enumerate() {
        if i > 0 {
            ui.add_space(12.0);
        }
        let parts = parts(s);
        let (busy, frame) = (
            parts.iter().map(|(_, ms)| ms).sum::<f64>(),
            1000.0 / s.fps.max(1.0),
        );
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(head(s))
                    .font(g::strong(g::BODY))
                    .color(g::TEXT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{busy:.1} ms of work in a {frame:.1} ms frame"))
                        .font(g::body(g::FOOTNOTE))
                        .color(g::TEXT_2),
                );
            });
        });
        // The two queues run side by side, so their work can be more than
        // the frame: then the bar is as long as the work.
        let whole = busy.max(frame);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR_H), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 4.0, g::GLASS_HI);
        let mut x = rect.left();
        for (n, (_, ms)) in parts.iter().enumerate() {
            let w = (rect.width() as f64 * ms / whole) as f32;
            let r = Rect::from_min_size(pos2(x, rect.top()), vec2((w - 2.0).max(1.0), BAR_H));
            p.rect_filled(r, if n == 0 { 4.0 } else { 2.0 }, shade(n));
            x += w;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            for (n, (words, ms)) in parts.iter().enumerate() {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                ui.painter().rect_filled(
                    Rect::from_center_size(dot.center(), vec2(8.0, 8.0)),
                    2.0,
                    shade(n),
                );
                ui.label(
                    RichText::new(crate::ui::glass::sentence(words))
                        .font(g::body(g::FOOTNOTE))
                        .color(g::TEXT),
                );
                ui.label(
                    RichText::new(format!("{ms:.1} ms"))
                        .font(g::strong(g::FOOTNOTE))
                        .color(g::TEXT_2),
                );
                ui.add_space(10.0);
            }
        });
    }
}

/// The `n`th kind's colour: the heaviest is the brightest.
fn shade(n: usize) -> Color32 {
    const T: [f32; KINDS + 1] = [0.0, 0.26, 0.45, 0.60, 0.72, 0.82];
    g::mix(g::TIDE, g::BAY_NIGHT, T[n.min(KINDS)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cardtimes::CardTimes;

    fn sample(of: Of, from_s: u64, fps: f64, kinds: &[(&str, f64)], graphics: f64) -> Sample {
        let heaviest = kinds
            .iter()
            .map(|&(name, ms)| Entry {
                name: name.into(),
                ms,
                stretches: None,
                longest_ms: None,
            })
            .collect();
        Sample {
            of,
            from_s,
            fps,
            times: CardTimes {
                graphics: Some((graphics, 9)),
                heaviest,
                ..CardTimes::default()
            },
        }
    }

    #[test]
    fn the_latest_usual_play_and_the_slowest_stretch_are_drawn() {
        let of = |of, from_s, fps| sample(of, from_s, fps, &[], 1.0);
        let all = [
            of(Of::Usual, 130, 47.0),
            of(Of::Slow, 300, 15.0),
            of(Of::Slow, 500, 22.0),
            of(Of::Usual, 910, 52.0),
        ];
        assert_eq!(
            picked(&all).iter().map(|s| s.from_s).collect::<Vec<_>>(),
            [910, 300]
        );
        assert_eq!(head(picked(&all)[1]), "The slowest stretch, 15 fps at 5:00");
        assert!(picked(&[]).is_empty());
    }

    #[test]
    fn small_kinds_and_what_the_line_left_out_are_other() {
        // 20 ms a frame: under 0.4 ms is small. The queue had 15 ms, the
        // line's kinds are 14.1 of them.
        let s = sample(
            Of::Usual,
            1,
            50.0,
            &[
                ("draws: pixel 1", 9.0),
                ("compute 2", 3.0),
                ("layer: FSR upscaling", 1.8),
                ("layer: texture uploads", 0.3),
            ],
            15.0,
        );
        let parts = parts(&s);
        assert_eq!(
            parts.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            ["the game's own work", "upscaling", "other"]
        );
        assert!(
            (parts[0].1 - 12.0).abs() < 1e-9 && (parts[2].1 - 1.2).abs() < 1e-9,
            "{parts:?}"
        );
    }
}
