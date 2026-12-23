//! "What to try next" on the Runs page: a few lines from the newest kept
//! run's own figures (with the run it is compared with, and the card's time
//! a timing run logged, when there are), the smallest cost to the picture
//! first and never more than one step at a time. Each line that maps to a
//! setting the launcher writes carries it, to set from the page.
//!
//! Every figure in the words is one of the runs' own (or a ratio of two of
//! them); none of it promises a gain.

use crate::cardtimes::{self, CardTimes, Entry};
use crate::config::{self, Settings};
use crate::run::{CARD_HELD, CARD_ROOM, FrameReport};
use crate::runs::{self, Change, Run, Verdict};

/// A 1% low under this share of the average: the long frames, not the
/// average, are what to look at.
pub const LOW_SHARE: f64 = 0.5;
/// A 99th percentile frame longer than this many average frames says the
/// same.
pub const P99_TIMES: f64 = 2.5;
/// An average from this share of the frame-rate cap up sat at the cap.
pub const AT_CAP: f64 = 0.92;
/// With frame generation, fewer pictures on screen than this many for each
/// of the game's frames: generated pictures were left out.
pub const SHOWN_EACH: f64 = 1.6;
/// The highest cap a raise is offered up to.
pub const CAP_TOP: u32 = 120;
/// From this share of the budget Windows gave the game, the card's memory
/// came close (the VRAM guard): the layer aims to stay a thirty-second under
/// the budget, and past it textures are pushed out to system memory.
pub const MEMORY_CLOSE: f64 = 0.92;
/// At most this many lines when the card held the frame rate.
const HELD_LINES: usize = 2;

/// Names in the card's time that are no cause to look at: what the timing
/// itself costs, and the layer's small steps between lists sent together.
const TRIVIAL: &[&str] = &[
    "between lists: the lists' read-backs of their timestamps",
    "between lists: lists of one submission",
];

/// How a line reads: its icon and colour on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Something to try.
    Try,
    /// Worth knowing; nothing to set.
    Note,
    /// The run's figures say less than they seem to.
    Caution,
    /// The change since the run compared helped, or did not.
    Better,
    Worse,
    /// Nothing to change.
    Calm,
}

/// A setting the launcher writes, as its page's own control sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    /// Graphics page: Render size.
    RenderSize(&'static str),
    /// Graphics and Play pages: Frame-rate cap.
    FrameRate(&'static str),
    /// Graphics page: Frame generation.
    FrameGeneration(&'static str),
    /// Graphics page: Even frame pacing.
    EvenPacing(bool),
    /// Graphics page: Where frame time goes (one run).
    CardTimes(bool),
}

impl Apply {
    /// The button's words.
    pub fn label(self) -> String {
        match self {
            Apply::RenderSize(v) => format!("Use {}", runs::words("upscaler_scale", v)),
            Apply::FrameRate(v) => format!("Cap at {}", runs::words("frame_rate", v)),
            Apply::FrameGeneration(v) => format!("Use {v}"),
            Apply::EvenPacing(true) => "Turn it on".into(),
            Apply::CardTimes(true) => "Time the next run".into(),
            Apply::EvenPacing(false) | Apply::CardTimes(false) => "Turn it off".into(),
        }
    }

    /// Whether the launcher's settings already have it for the next start.
    pub fn is_set(self, s: &Settings) -> bool {
        match self {
            Apply::RenderSize(v) => s.upscaler_scale == v,
            Apply::FrameRate(v) => s.frame_rate == v,
            Apply::FrameGeneration(v) => s.frame_generation == v,
            Apply::EvenPacing(on) => s.even_pacing == on,
            Apply::CardTimes(on) => s.card_times == on,
        }
    }

    /// Sets it, as the page's control does.
    pub fn set(self, s: &mut Settings) {
        match self {
            Apply::RenderSize(v) => s.upscaler_scale = v.into(),
            Apply::FrameRate(v) => s.frame_rate = v.into(),
            Apply::FrameGeneration(v) => s.frame_generation = v.into(),
            Apply::EvenPacing(on) => s.even_pacing = on,
            Apply::CardTimes(on) => s.card_times = on,
        }
    }

    /// The variable `larp.exe` takes it from (`Settings::environment`).
    pub fn var(self) -> &'static str {
        match self {
            Apply::RenderSize(_) => "LARP_UPSCALER_SCALE",
            Apply::FrameRate(_) => "LARP_FRAME_RATE",
            Apply::FrameGeneration(_) => "LARP_FRAME_GENERATION",
            Apply::EvenPacing(_) => "LARP_EVEN_PACING",
            Apply::CardTimes(_) => "LARP_CARD_TIMES",
        }
    }

    /// An extra line of the Tools page names its variable, which wins over
    /// the launcher's own setting.
    pub fn overridden(self, s: &Settings) -> bool {
        config::extra_vars(&s.extra_env)
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case(self.var()))
    }

    /// What the page says once it is set.
    pub fn when_set(self) -> String {
        match self {
            Apply::RenderSize(v) => format!(
                "Set: the next run renders at {}.",
                runs::words("upscaler_scale", v)
            ),
            Apply::FrameRate(v) => format!(
                "Set: the next run is capped at {}.",
                runs::words("frame_rate", v)
            ),
            Apply::FrameGeneration(v) => {
                format!("Set: the next run starts with frame generation {v}.")
            }
            Apply::EvenPacing(true) => "Set: on for the next run.".into(),
            Apply::EvenPacing(false) => "Set: off for the next run.".into(),
            Apply::CardTimes(true) => "On: the next run is timed, then it turns itself off.".into(),
            Apply::CardTimes(false) => "Off: the next run is a normal one.".into(),
        }
    }

    /// What the toast says when the button set it.
    pub fn done(self) -> String {
        match self {
            Apply::RenderSize(v) => format!(
                "Render size {}: the next run starts with it",
                runs::words("upscaler_scale", v)
            ),
            Apply::FrameRate(v) => format!(
                "Frame-rate cap {}: the next run starts with it",
                runs::words("frame_rate", v)
            ),
            Apply::FrameGeneration(v) => {
                format!("Frame generation {v}: the next run starts with it")
            }
            Apply::EvenPacing(on) => format!(
                "Even frame pacing {} for the next run",
                if on { "on" } else { "off" }
            ),
            Apply::CardTimes(true) => {
                "The next run is timed, then the timing turns itself off".into()
            }
            Apply::CardTimes(false) => "Where frame time goes: off for the next run".into(),
        }
    }
}

/// One thing to try, or to know, from a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Advice {
    pub tone: Tone,
    pub title: String,
    /// Why, in one or two sentences with the run's own figures.
    pub why: String,
    pub apply: Option<Apply>,
}

impl Advice {
    fn new(tone: Tone, title: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            tone,
            title: title.into(),
            why: why.into(),
            apply: None,
        }
    }

    fn with(mut self, apply: Apply) -> Self {
        self.apply = Some(apply);
        self
    }
}

/// One step faster than `scale` (a run's `upscaler_scale` switch), as the
/// upscalers' own steps go; never to Ultra performance, which costs much of
/// the picture. `default` is the layer's own size, half each side
/// (Performance, `larp_gpu::dlss`), so it has no step here either.
pub fn faster_render_size(scale: &str) -> Option<&'static str> {
    match scale {
        "native" | "ultra quality" => Some("quality"),
        "quality" => Some("balanced"),
        "balanced" => Some("performance"),
        _ => None,
    }
}

/// The launcher's next frame-rate cap above `cap`, up to [`CAP_TOP`]; the
/// caps for frame generation ([`config::FRAME_GEN_CAPS`]) are no step.
pub fn higher_cap(cap: u32) -> Option<&'static str> {
    config::FRAME_RATES
        .iter()
        .filter(|(v, _)| !config::FRAME_GEN_CAPS.contains(v))
        .filter_map(|(v, _)| v.parse::<u32>().ok().map(|n| (n, *v)))
        .find(|&(n, _)| n > cap)
        .filter(|&(n, _)| n <= CAP_TOP)
        .map(|(_, v)| v)
}

/// Whether the run generated frames: pictures counted on screen say so,
/// else its switch (`2x` and up; `off` and the layer's default are off);
/// none when neither is known.
pub(crate) fn generating(run: &Run) -> Option<bool> {
    if run.report.on_screen_fps.is_some() {
        return Some(true);
    }
    run.switch("frame_generation").map(|v| {
        v.strip_suffix('x')
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|n| n >= 2)
    })
}

/// The title's own upscaler: no render size to choose, and no frame
/// generation (it needs DLSS, FSR or DittoSR).
fn own_upscaler(run: &Run) -> bool {
    run.switch("upscaler") == Some("off")
}

/// Ray tracing: `on`, or the layer's default, which is on.
fn ray_tracing(run: &Run) -> bool {
    run.switch("ray_tracing").is_some_and(|v| v != "off")
}

/// The run's frame-rate cap in fps (none: the game's own, or uncapped).
fn cap(run: &Run) -> Option<u32> {
    run.switch("frame_rate")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|&c| c > 0)
}

/// Pictures on screen for each of the game's frames, as the run counted
/// them (2 and up); none without frame generation or a count.
fn shown_each(r: &FrameReport) -> Option<u32> {
    let shown = r.on_screen_fps?;
    (r.average_fps > 0.0).then(|| (shown / r.average_fps).round() as u32).filter(|&n| n >= 2)
}

/// Frame generation put out more pictures than a display of `display_hz`
/// shows (by more than 2%, for a rate read a little low): the highest cap
/// offered whose pictures fit, where it is under the run's own.
fn past_screen(latest: &Run, display_hz: Option<u32>) -> Option<Advice> {
    let hz = display_hz.filter(|hz| (30..=1000).contains(hz))?;
    let r = &latest.report;
    let shown = r.on_screen_fps.filter(|_| generating(latest) == Some(true))?;
    if shown * 100.0 <= f64::from(hz) * 102.0 {
        return None;
    }
    let each = shown_each(r)?;
    let fit = crate::perfprofile::cap_at_most(hz / each);
    let n: u32 = fit.parse().ok()?;
    if n * each > hz || cap(latest).is_some_and(|c| c <= n) {
        return None;
    }
    Some(
        Advice::new(
            Tone::Try,
            format!("Frame-rate cap {fit} fps"),
            format!(
                "With frame generation about {shown:.0} pictures a second went out, past your {hz} Hz \
                 screen: it shows {hz}, so the rest tore, or were dropped with No tearing on, while the \
                 card still made them. A cap of {fit} fps with {each}x makes {}, which fits.",
                n * each
            ),
        )
        .with(Apply::FrameRate(fit)),
    )
}

/// The long frames stand out from the average.
pub(crate) fn stutters(r: &FrameReport) -> bool {
    r.average_fps > 0.0
        && (r.low1_fps < LOW_SHARE * r.average_fps || r.p99_ms > P99_TIMES * 1000.0 / r.average_fps)
}

/// The heaviest kind of work worth naming: one the launcher can explain,
/// else any that is not the timing's own cost.
fn heaviest(times: &CardTimes) -> Option<&Entry> {
    let worth = |e: &&Entry| !TRIVIAL.iter().any(|t| e.plain_name().0.starts_with(t));
    let most = |a: &&Entry, b: &&Entry| a.ms.total_cmp(&b.ms);
    times
        .heaviest
        .iter()
        .filter(worth)
        .filter(|e| cardtimes::explain(&e.name).is_some())
        .max_by(most)
        .or_else(|| times.heaviest.iter().filter(worth).max_by(most))
}

/// A run by its number, or `fallback`.
fn name(run: &Run, fallback: &str) -> String {
    match run.number {
        0 => fallback.to_owned(),
        n => format!("Run {n}"),
    }
}

/// Glues a lead sentence (said once, on the first line it fits) before the
/// rest of a line's why.
fn led(lead: &mut Option<String>, rest: &str) -> String {
    match lead.take() {
        Some(lead) => format!("{lead} {rest}"),
        None => rest.to_owned(),
    }
}

/// What to try next after `latest`, the smallest cost to the picture first:
/// `previous` is the run it is compared with, and `times` the card's time
/// the last "Where frame time goes" run logged, when found; the display's
/// rate not known (the Runs page gives it: [`advise_on`]).
#[cfg(test)]
pub fn advise(latest: &Run, previous: Option<&Run>, times: Option<&CardTimes>) -> Vec<Advice> {
    advise_on(latest, previous, times, None)
}

/// [`advise`] on a display of `display_hz` (none: not known): where frame
/// generation put out more than it shows, the cap that fits comes before
/// any word on the card ([`past_screen`]).
pub fn advise_on(latest: &Run, previous: Option<&Run>, times: Option<&CardTimes>, display_hz: Option<u32>) -> Vec<Advice> {
    let r = &latest.report;
    // A compile run's lows and card figures are its compiles: nothing else
    // in it is worth a word.
    if latest.compile_run() {
        return vec![Advice::new(
            Tone::Caution,
            "Play once more",
            format!(
                "This run compiled {} shaders: its lows are those compiles. Play once more; the next \
                 run's figures are the ones to judge.",
                crate::fmt::count(r.compiled.unwrap_or(0))
            ),
        )];
    }
    let timing = latest.timing_run();
    let mut out = Vec::new();
    if timing {
        out.push(
            Advice::new(
                Tone::Caution,
                "A timing run: its fps is not the one to judge",
                "\"Where frame time goes\" was on for this run: its timestamps cost frames, so its fps \
                 is lower than a normal run's. Leave it off for normal play.",
            )
            .with(Apply::CardTimes(false)),
        );
    }
    let first_tip = out.len();

    if stutters(r) {
        out.push(stutter(latest, times));
    }
    out.extend(memory_close(r));

    if generating(latest) == Some(true)
        && let Some(shown) = r.on_screen_fps
        && r.average_fps > 0.0
        && shown < SHOWN_EACH * r.average_fps
        && latest.switch("even_pacing") != Some("on")
    {
        out.push(
            Advice::new(
                Tone::Try,
                "Even frame pacing",
                format!(
                    "With frame generation about {shown:.0} pictures a second reached the screen for \
                     the game's {:.1} fps ({:.1} for each of its frames): generated pictures were \
                     being left out. Even frame pacing times them evenly, for a little latency.",
                    r.average_fps,
                    shown / r.average_fps
                ),
            )
            .with(Apply::EvenPacing(true)),
        );
    }

    // Frames past the screen first: the card's figures then count work
    // nobody sees, so neither a lower render size nor a higher cap.
    let past = past_screen(latest, display_hz);
    let held = r.card_at_limit.is_some_and(|l| l >= CARD_HELD);
    if let Some(past) = past {
        out.push(past);
    } else if held {
        out.extend(card_held(latest));
    } else if let Some(busy) = r.card_busy.filter(|&b| b < CARD_ROOM) {
        out.extend(card_room(latest, busy, timing, display_hz));
    }

    if out.len() == first_tip && !timing {
        let why = match r.card_busy {
            Some(busy) => format!(
                "The card was busy {busy:.0}% and the 1% low is {:.1} fps, against a {:.1} fps \
                 average.",
                r.low1_fps, r.average_fps
            ),
            None => format!(
                "The 1% low is {:.1} fps, against a {:.1} fps average.",
                r.low1_fps, r.average_fps
            ),
        };
        out.push(Advice::new(Tone::Calm, "Nothing to change", why));
    }

    if let Some(previous) = previous
        && let Some(line) = compared(latest, previous)
    {
        out.push(line);
    }
    out
}

/// The VRAM guard: the run's most card memory came close to the budget
/// Windows gave the game, so one step down in texture detail is offered (an
/// F10 setting: nothing for the launcher to set).
fn memory_close(r: &FrameReport) -> Option<Advice> {
    let (used, budget) = r.card_memory?;
    let share = used as f64 / budget as f64;
    let gb = |mb: u64| mb as f64 / 1024.0;
    (share >= MEMORY_CLOSE).then(|| {
        Advice::new(
            Tone::Try,
            "Texture detail one step down",
            format!(
                "The card's memory reached {:.1} of the {:.1} GB Windows gives the game ({:.0}%). \
                 Near that edge, textures are pushed out to system memory and frames stall. In game, \
                 F10, Upscaling: Texture detail one level down takes about three quarters off the \
                 nearest textures' memory.",
                gb(used),
                gb(budget),
                100.0 * share
            ),
        )
    })
}

/// The long frames: what the card's time says of them, or a timed run to
/// find out.
fn stutter(latest: &Run, times: Option<&CardTimes>) -> Advice {
    let r = &latest.report;
    let lead = if r.low1_fps < LOW_SHARE * r.average_fps {
        format!(
            "The 1% low was {:.1} fps against a {:.1} fps average",
            r.low1_fps, r.average_fps
        )
    } else {
        format!(
            "The 99th percentile frame took {:.2} ms, {:.1} times an average frame at {:.1} fps",
            r.p99_ms,
            r.p99_ms * r.average_fps / 1000.0,
            r.average_fps
        )
    };
    const TITLE: &str = "The long frames are the problem, not the average";
    match times.and_then(heaviest) {
        Some(e) => {
            let (plain, compute) = e.plain_name();
            let mut what = format!("\"{plain}\", {:.2} ms a frame", e.ms);
            if compute {
                what.push_str(" on the compute queue");
            }
            if let Some(longest) = e.longest_ms {
                what.push_str(&format!(" (its longest stretch {longest:.2} ms)"));
            }
            let words = cardtimes::explain(&e.name).map_or(String::new(), |w| format!(" {w}"));
            Advice::new(
                Tone::Try,
                TITLE,
                format!(
                    "{lead}. The last \"Where frame time goes\" run puts the most of the card's time in \
                     {what}.{words} Copy report holds the whole list, to send when you ask for help."
                ),
            )
        }
        None if latest.timing_run() => Advice::new(
            Tone::Try,
            TITLE,
            format!(
                "{lead}. This run was timed, but the card's time was not found in logs\\play.log: \
                 Copy report and the log hold what there is."
            ),
        ),
        None => Advice::new(
            Tone::Try,
            "Time one run to find the long frames",
            format!(
                "{lead}: the long frames are the problem, not the average. Turn on \"Where frame time \
                 goes\" for one run, then Copy report: it names what the card was doing."
            ),
        )
        .with(Apply::CardTimes(true)),
    }
}

/// The card held the frame rate: one step faster render size, frame
/// generation, then ray tracing, at most [`HELD_LINES`] of them.
fn card_held(latest: &Run) -> Vec<Advice> {
    let r = &latest.report;
    let limit = r.card_at_limit.unwrap_or(0.0);
    let mut lead = Some(match r.card_busy {
        Some(busy) => format!(
            "The card was at its limit in {limit:.0}% of the run's seconds (busy {busy:.0}% on \
             average): the graphics card set the pace."
        ),
        None => format!(
            "The card was at its limit in {limit:.0}% of the run's seconds: the graphics card set the \
             pace."
        ),
    });
    let mut out = Vec::new();
    let own = own_upscaler(latest);
    if !own
        && let Some(scale) = latest.switch("upscaler_scale")
        && let Some(faster) = faster_render_size(scale)
    {
        let (from, to) = (
            runs::words("upscaler_scale", scale),
            runs::words("upscaler_scale", faster),
        );
        out.push(
            Advice::new(
                Tone::Try,
                format!("Render size one step faster: {to}"),
                led(
                    &mut lead,
                    &format!(
                        "{from} to {to} is one step: the card draws fewer pixels and the upscaler makes \
                         up the rest, so the picture is a little softer."
                    ),
                ),
            )
            .with(Apply::RenderSize(faster)),
        );
    }
    if !own && generating(latest) == Some(false) {
        out.push(
            Advice::new(
                Tone::Try,
                "Frame generation 2x",
                led(
                    &mut lead,
                    "Frame generation puts a generated picture between each of the game's own: more \
                     reach the screen, while the game's own rate stays where the card holds it, or a \
                     little under, as generating takes some of the card's time too.",
                ),
            )
            .with(Apply::FrameGeneration("2x")),
        );
    }
    if ray_tracing(latest) {
        out.push(Advice::new(
            Tone::Note,
            "Ray tracing is the costliest picture setting",
            led(
                &mut lead,
                "Off frees the most of the card's time but is the biggest step down: places lit by \
                 bounced light go dark and the ray-traced shadows go. One step instead: F10 > Shadows > \
                 Ray-traced sun shadows or local shadows a level lower. On or off takes effect at the \
                 next start.",
            ),
        ));
    }
    out.truncate(HELD_LINES);
    if out.is_empty() {
        let rest = if latest.switches.is_empty() {
            "This run's switches were not kept: on the Graphics page, one step faster render size is \
             the smallest step down in picture."
        } else if own {
            "With the title's own upscaler (Upscaler: Off) there is no render size or frame generation \
             to step; FSR or DLSS in its place has both."
        } else {
            "Render size, frame generation and ray tracing are already past their first step; the \
             next ones cost much of the picture."
        };
        out.push(Advice::new(
            Tone::Note,
            "The graphics card set the pace",
            led(&mut lead, rest),
        ));
    }
    out
}

/// The card had room: the cap held the run, or the CPU side set the pace;
/// picture settings would cost quality for nothing either way. A timing
/// run's fps is not set against its cap.
fn card_room(latest: &Run, busy: f64, timing: bool, display_hz: Option<u32>) -> Vec<Advice> {
    let r = &latest.report;
    let cap = cap(latest);
    if let Some(cap) = cap.filter(|&c| r.average_fps >= AT_CAP * f64::from(c)) {
        if timing {
            return Vec::new();
        }
        // With frame generation on a known screen, no cap whose pictures
        // pass it: the next step up where it fits, else the highest cap
        // that does (60 x 2 on 165 Hz: 80, as 90 x 2 would pass it).
        let screen = display_hz.filter(|hz| (30..=1000).contains(hz)).zip(shown_each(r));
        let next = match screen {
            Some((hz, each)) => higher_cap(cap)
                .filter(|v| v.parse::<u32>().is_ok_and(|n| n * each <= hz))
                .or_else(|| {
                    Some(crate::perfprofile::cap_at_most(hz / each))
                        .filter(|v| v.parse::<u32>().is_ok_and(|n| n > cap && n <= CAP_TOP))
                }),
            None => higher_cap(cap),
        };
        return vec![match next {
            Some(next) => {
                let mut why = format!(
                    "The cap held this run: {:.1} fps average against the {cap} fps cap, with the card \
                     busy {busy:.0}%, so it had room. A cap of {next} fps lets the game go past {cap}.",
                    r.average_fps
                );
                if cap <= 60 {
                    why.push_str(
                        " Above 60 is past what the game was made for: if physics or animation act up, \
                         go back to 60.",
                    );
                }
                Advice::new(Tone::Try, format!("Frame-rate cap {next} fps"), why)
                    .with(Apply::FrameRate(next))
            }
            None => {
                let mut why = format!(
                    "{:.1} fps average against the {cap} fps cap, with the card busy {busy:.0}%: it \
                     had room to spare. Picture settings would cost quality for nothing.",
                    r.average_fps
                );
                if let Some((hz, each)) = screen.filter(|_| higher_cap(cap).is_some()) {
                    why.push_str(&format!(
                        " With frame generation {each}x that makes {}, and a higher cap would pass \
                         your {hz} Hz screen.",
                        cap * each
                    ));
                }
                Advice::new(Tone::Calm, "The cap held the frame rate", why)
            }
        }];
    }
    let pace = match cap {
        _ if timing => String::new(),
        Some(cap) => format!(" at {:.1} fps, under the {cap} fps cap", r.average_fps),
        None => format!(" at {:.1} fps", r.average_fps),
    };
    let mut lead = Some(format!(
        "The card was busy {busy:.0}% on average, so it had room: the CPU side (the game's and the \
         layer's work) set the pace{pace}, not the picture settings."
    ));
    let mut out = Vec::new();
    if !own_upscaler(latest) && generating(latest) == Some(false) {
        out.push(
            Advice::new(
                Tone::Try,
                "Frame generation 2x",
                led(
                    &mut lead,
                    "Frame generation puts a generated picture between each of the game's own: more \
                     reach the screen, and the game's own rate stays as it is.",
                ),
            )
            .with(Apply::FrameGeneration("2x")),
        );
    }
    if latest.switch("submit_ahead") == Some("off") {
        out.push(Advice::new(
            Tone::Try,
            "Try Submit ahead for one run",
            led(
                &mut lead,
                "F10 > Problems > Smoothness > Submit ahead sends the game's draw lists to the card from \
                 a thread of their own, so the game starts its next frame sooner. It takes effect at the \
                 next start: play one run with it, compare the two here, and turn it off again if it is \
                 not better.",
            ),
        ));
    }
    if out.is_empty() {
        out.push(Advice::new(
            Tone::Note,
            "Keep the picture settings",
            led(
                &mut lead,
                "A faster render size would cost picture for nothing.",
            ),
        ));
    }
    out
}

/// What the switches that differ from `previous` did, by the figures
/// `runs::compare` gives; none when the two do not compare or no switch
/// differs.
fn compared(latest: &Run, previous: &Run) -> Option<Advice> {
    let c = runs::compare(latest, previous);
    if c.not_comparable.is_some() || c.switches_unknown || c.changed.is_empty() {
        return None;
    }
    let row = |label: &str| c.rows.iter().find(|r| r.label == label);
    let (average, low) = (row("Average")?, row("1% low")?);
    let changed: Vec<String> = c.changed.iter().map(Change::line).collect();
    let changed = changed.join("; ");
    let (new, old) = (
        name(latest, "The newest run"),
        name(previous, "the run compared"),
    );
    let any = |v: Verdict| average.verdict == v || low.verdict == v;
    let figures = format!("{} in average, {} in 1% low", average.delta, low.delta);
    Some(match (any(Verdict::Better), any(Verdict::Worse)) {
        (false, false) => Advice::new(
            Tone::Note,
            format!("{new} and {old} are within noise"),
            format!(
                "{figures}: each within {:.0}%, about what two runs differ by with nothing changed. \
                 Changed: {changed}.",
                runs::SAME_WITHIN * 100.0
            ),
        ),
        (true, false) => Advice::new(
            Tone::Better,
            format!("{new} was faster than {old}"),
            format!("{figures}. Changed: {changed}. Worth keeping."),
        ),
        (false, true) => Advice::new(
            Tone::Worse,
            format!("{new} was slower than {old}"),
            format!("{figures}. Changed: {changed}. Worth undoing."),
        ),
        (true, true) => Advice::new(
            Tone::Note,
            format!("{new} traded one figure for the other"),
            format!("{figures}. Changed: {changed}. Play the same stretch once more to tell."),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::COMPILE_RUN;

    /// The player's usual switches: FSR Balanced, frame generation 2x, a
    /// 120 fps cap, ray tracing at the layer's default (on).
    const USUAL: &[(&str, &str)] = &[
        ("frame_rate", "120"),
        ("upscaler", "fsr"),
        ("upscaler_scale", "balanced"),
        ("frame_generation", "2x"),
        ("ray_tracing", "default"),
        ("even_pacing", "off"),
        ("submit_ahead", "off"),
        ("card_times", "off"),
    ];

    fn run(average: f64, low: f64, busy: Option<f64>, limit: Option<f64>) -> Run {
        Run {
            number: 12,
            ended: 1_796_941_236,
            seconds: 1500,
            build: None,
            report: FrameReport {
                average_fps: average,
                p99_ms: 1000.0 / average * 1.4,
                low1_fps: low,
                on_screen_fps: Some(average * 1.95),
                compiled: Some(12),
                card_busy: busy,
                card_at_limit: limit,
                card_memory: None,
            },
            switches: USUAL
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    fn with(mut run: Run, key: &str, value: &str) -> Run {
        match run.switches.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value.to_owned(),
            None => run.switches.push((key.to_owned(), value.to_owned())),
        }
        run
    }

    fn generation_off(run: Run) -> Run {
        let mut run = with(run, "frame_generation", "off");
        run.report.on_screen_fps = None;
        run
    }

    #[test]
    fn a_run_close_to_the_cards_memory_offers_textures_one_step_down() {
        let mut close = run(118.0, 88.0, Some(80.0), Some(20.0));
        close.report.card_memory = Some((15_120, 15_600));
        let a = advise(&close, None, None);
        let line = a.iter().find(|a| a.title == "Texture detail one step down").expect("the VRAM guard's line");
        assert_eq!((line.tone, line.apply), (Tone::Try, None));
        assert!(line.why.contains("14.8 of the 15.2 GB") && line.why.contains("(97%)"), "{}", line.why);
        // Room left, or no figure: nothing said.
        close.report.card_memory = Some((12_000, 15_600));
        assert!(!titles(&advise(&close, None, None)).contains(&"Texture detail one step down"));
        close.report.card_memory = None;
        assert!(!titles(&advise(&close, None, None)).contains(&"Texture detail one step down"));
    }

    fn titles(advice: &[Advice]) -> Vec<&str> {
        advice.iter().map(|a| a.title.as_str()).collect()
    }

    fn applies(advice: &[Advice]) -> Vec<Apply> {
        advice.iter().filter_map(|a| a.apply).collect()
    }

    const TIMES: &str = "the card's time by what ran (LARP_CARD_TIMES), per frame over 1834 frames: \
        graphics queue 12.41 ms in 38 kinds; the heaviest as ms a frame (stretches a frame, the longest \
        stretch in ms): between lists: the lists' read-backs of their timestamps 5.100 (40.0, 0.200); \
        some name nobody knows 4.800 (1.0, 5.000); between lists: a submission not yet sent 2.950 (8.1, \
        16.200); layer: texture uploads 0.640 (3.0, 4.100)";

    #[test]
    fn a_compile_run_says_only_to_play_once_more() {
        let mut compiling = run(70.0, 20.0, Some(97.0), Some(90.0));
        compiling.report.compiled = Some(3412);
        let previous = with(
            run(110.0, 80.0, Some(90.0), Some(60.0)),
            "submit_ahead",
            "on",
        );
        let times = cardtimes::parse(TIMES).unwrap();
        let advice = advise(&compiling, Some(&previous), Some(&times));
        assert_eq!(advice.len(), 1, "{advice:?}");
        assert_eq!(advice[0].tone, Tone::Caution);
        assert_eq!(
            advice[0].why,
            "This run compiled 3,412 shaders: its lows are those compiles. Play once more; the next \
             run's figures are the ones to judge."
        );
        assert_eq!(advice[0].apply, None);
        // Just under a compile run, the figures count again.
        compiling.report.compiled = Some(COMPILE_RUN - 1);
        assert!(advise(&compiling, None, None).len() > 1);
    }

    #[test]
    fn a_timing_run_says_so_first_and_nothing_of_its_fps_against_the_cap() {
        // At the cap with room to spare: a normal run would hear the cap held it.
        let at_cap = with(run(118.0, 90.0, Some(60.0), Some(5.0)), "card_times", "on");
        let advice = advise(&at_cap, None, None);
        assert_eq!(advice.len(), 1, "{advice:?}");
        assert_eq!(advice[0].tone, Tone::Caution);
        assert_eq!(advice[0].apply, Some(Apply::CardTimes(false)));
        assert!(
            advice[0]
                .why
                .contains("its fps is lower than a normal run's")
        );
        let normal = advise(&with(at_cap.clone(), "card_times", "off"), None, None);
        assert_eq!(titles(&normal), ["The cap held the frame rate"]);
        // Under the cap, the CPU side is named but its fps is not set against the cap.
        let under = with(
            generation_off(run(80.0, 60.0, Some(55.0), Some(2.0))),
            "card_times",
            "on",
        );
        let advice = advise(&under, None, None);
        assert_eq!(
            titles(&advice),
            [
                "A timing run: its fps is not the one to judge",
                "Frame generation 2x",
                "Try Submit ahead for one run"
            ]
        );
        assert!(advice.iter().all(|a| !a.why.contains("cap")), "{advice:?}");
        // Other rules still apply: its long frames are named.
        let stuttering = with(run(100.0, 30.0, Some(85.0), Some(10.0)), "card_times", "on");
        let times = cardtimes::parse(TIMES).unwrap();
        let advice = advise(&stuttering, None, Some(&times));
        assert_eq!(
            titles(&advice),
            [
                "A timing run: its fps is not the one to judge",
                "The long frames are the problem, not the average"
            ]
        );
        // Timed, yet no card's time found: no second timing offered.
        let advice = advise(&stuttering, None, None);
        assert!(advice[1].why.contains("not found in logs\\play.log"));
        assert_eq!(applies(&advice), [Apply::CardTimes(false)]);
    }

    #[test]
    fn a_card_at_its_limit_hears_one_step_faster_then_ray_tracing() {
        let gpu = run(84.0, 66.0, Some(98.0), Some(82.0));
        let advice = advise(&gpu, None, None);
        assert_eq!(
            titles(&advice),
            [
                "Render size one step faster: Performance",
                "Ray tracing is the costliest picture setting"
            ]
        );
        assert_eq!(advice[0].apply, Some(Apply::RenderSize("performance")));
        assert!(
            advice[0].why.starts_with(
                "The card was at its limit in 82% of the run's seconds (busy 98% on average): the \
                 graphics card set the pace. Balanced to Performance is one step"
            ),
            "{}",
            advice[0].why
        );
        // The lead is said once.
        assert!(!advice[1].why.contains("82%"));
        assert_eq!(advice[1].apply, None);
        // One step at a time, and never to Ultra performance.
        for (from, to) in [
            ("native", Some("quality")),
            ("ultra quality", Some("quality")),
            ("quality", Some("balanced")),
            ("balanced", Some("performance")),
            ("performance", None),
            ("ultra performance", None),
            ("default", None),
        ] {
            assert_eq!(faster_render_size(from), to, "{from}");
            let advice = advise(&with(gpu.clone(), "upscaler_scale", from), None, None);
            assert_eq!(
                advice.iter().find_map(|a| match a.apply {
                    Some(Apply::RenderSize(v)) => Some(v),
                    _ => None,
                }),
                to,
                "{from}"
            );
        }
        // Frame generation off: it comes after the render size, and two lines at most.
        let native_off = with(generation_off(gpu.clone()), "upscaler_scale", "native");
        let advice = advise(&native_off, None, None);
        assert_eq!(
            applies(&advice),
            [Apply::RenderSize("quality"), Apply::FrameGeneration("2x")]
        );
        assert_eq!(advice.len(), 2);
        let perf_off = with(generation_off(gpu.clone()), "upscaler_scale", "performance");
        assert_eq!(
            titles(&advice_for(&perf_off)),
            [
                "Frame generation 2x",
                "Ray tracing is the costliest picture setting"
            ]
        );
        // The title's own upscaler: no render size, no frame generation.
        let own = with(generation_off(gpu.clone()), "upscaler", "off");
        assert_eq!(
            titles(&advice_for(&own)),
            ["Ray tracing is the costliest picture setting"]
        );
        // The title's own upscaler and ray tracing off: it says what is missing.
        let own_dark = with(own.clone(), "ray_tracing", "off");
        let advice = advice_for(&own_dark);
        assert_eq!(titles(&advice), ["The graphics card set the pace"]);
        assert!(advice[0].why.contains("the title's own upscaler"));
        // Every first step taken: it says so, with nothing to set.
        let done = with(
            with(gpu.clone(), "upscaler_scale", "performance"),
            "ray_tracing",
            "off",
        );
        let advice = advice_for(&done);
        assert_eq!(titles(&advice), ["The graphics card set the pace"]);
        assert!(advice[0].why.contains("82%") && advice[0].apply.is_none());
    }

    fn advice_for(run: &Run) -> Vec<Advice> {
        advise(run, None, None)
    }

    #[test]
    fn frame_generation_past_the_screen_asks_for_the_cap_that_fits() {
        // 144 fps cap x 2: about 281 out on a 165 Hz screen.
        let past = with(run(143.0, 120.0, Some(97.0), Some(60.0)), "frame_rate", "144");
        let advice = advise_on(&past, None, None, Some(165));
        assert_eq!(titles(&advice), ["Frame-rate cap 80 fps"]);
        assert_eq!(advice[0].apply, Some(Apply::FrameRate("80")));
        assert!(advice[0].why.contains("about 279 pictures a second went out, past your 165 Hz screen"));
        assert!(advice[0].why.contains("A cap of 80 fps with 2x makes 160, which fits."));
        // The card held at its limit: no lower render size for frames nobody sees.
        assert!(!titles(&advice).iter().any(|t| t.starts_with("Render size")));
        // No display known, or a 240 Hz one: as before.
        assert!(!titles(&advise(&past, None, None)).contains(&"Frame-rate cap 80 fps"));
        assert!(!titles(&advise_on(&past, None, None, Some(240))).contains(&"Frame-rate cap 80 fps"));
        // No frame generation: a fast cap is the player's choice.
        assert!(!titles(&advise_on(&generation_off(past.clone()), None, None, Some(165))).contains(&"Frame-rate cap 80 fps"));
        // Already at the cap that fits: nothing to lower.
        let fits = with(run(79.5, 70.0, Some(60.0), Some(0.0)), "frame_rate", "80");
        assert!(!titles(&advise_on(&fits, None, None, Some(165))).iter().any(|t| t.starts_with("Frame-rate cap")));
    }

    #[test]
    fn the_cap_held_with_frame_generation_rises_only_inside_the_screen() {
        // 60 x 2 = 120 on a 165 Hz screen, card with room: 90 x 2 = 180 would
        // pass it, so the highest cap that fits, 80 x 2 = 160.
        let held = with(run(59.4, 52.0, Some(48.0), Some(0.0)), "frame_rate", "60");
        let advice = advise_on(&held, None, None, Some(165));
        assert_eq!(titles(&advice), ["Frame-rate cap 80 fps"]);
        assert_eq!(advice[0].apply, Some(Apply::FrameRate("80")));
        // Already at 80: nothing higher fits, and it says why.
        let at_fit = with(run(79.4, 70.0, Some(48.0), Some(0.0)), "frame_rate", "80");
        let advice = advise_on(&at_fit, None, None, Some(165));
        assert_eq!(titles(&advice), ["The cap held the frame rate"]);
        assert!(advice[0].why.ends_with("With frame generation 2x that makes 160, and a higher cap would pass your 165 Hz screen."));
        // On a 240 Hz screen 90 x 2 = 180 fits; without a display known, as before.
        assert_eq!(titles(&advise_on(&held, None, None, Some(240))), ["Frame-rate cap 90 fps"]);
        assert_eq!(titles(&advise(&held, None, None)), ["Frame-rate cap 90 fps"]);
        // Without frame generation the screen is no limit on the cap.
        assert_eq!(titles(&advise_on(&generation_off(held), None, None, Some(165))), ["Frame-rate cap 90 fps"]);
    }

    #[test]
    fn a_card_with_room_hears_of_the_cap_or_the_cpu_side_not_the_render_size() {
        // At a 60 fps cap: the next cap up.
        let capped = with(run(59.4, 52.0, Some(48.0), Some(0.0)), "frame_rate", "60");
        let advice = advice_for(&capped);
        assert_eq!(titles(&advice), ["Frame-rate cap 90 fps"]);
        assert_eq!(advice[0].apply, Some(Apply::FrameRate("90")));
        assert!(
            advice[0]
                .why
                .contains("59.4 fps average against the 60 fps cap")
        );
        assert!(
            advice[0]
                .why
                .contains("Above 60 is past what the game was made for")
        );
        assert_eq!(higher_cap(90), Some("120"));
        assert_eq!(higher_cap(120), None);
        assert_eq!(higher_cap(30), Some("40"));
        // At 120: the cap did its job.
        let top = run(117.0, 95.0, Some(70.0), Some(4.0));
        let advice = advice_for(&top);
        assert_eq!(titles(&advice), ["The cap held the frame rate"]);
        assert_eq!((advice[0].tone, advice[0].apply), (Tone::Calm, None));
        // Under the cap: the CPU side, frame generation and Submit ahead.
        let cpu = generation_off(run(72.4, 58.0, Some(58.0), Some(3.0)));
        let advice = advice_for(&cpu);
        assert_eq!(
            titles(&advice),
            ["Frame generation 2x", "Try Submit ahead for one run"]
        );
        assert_eq!(applies(&advice), [Apply::FrameGeneration("2x")]);
        assert!(
            advice[0].why.starts_with(
                "The card was busy 58% on average, so it had room: the CPU side (the game's and the \
                 layer's work) set the pace at 72.4 fps, under the 120 fps cap, not the picture settings."
            ),
            "{}",
            advice[0].why
        );
        // Both already on: keep the picture settings.
        let both = with(run(72.4, 58.0, Some(58.0), Some(3.0)), "submit_ahead", "on");
        let advice = advice_for(&both);
        assert_eq!(titles(&advice), ["Keep the picture settings"]);
        // Uncapped: no cap to have held it.
        let uncapped = with(both.clone(), "frame_rate", "uncap");
        assert!(
            advice_for(&uncapped)[0]
                .why
                .contains("set the pace at 72.4 fps, not")
        );
        // Never a faster render size when the card had room.
        for r in [&capped, &top, &cpu, &both, &uncapped] {
            assert!(
                applies(&advice_for(r))
                    .iter()
                    .all(|a| !matches!(a, Apply::RenderSize(_))),
            );
        }
    }

    #[test]
    fn long_frames_are_named_from_the_cards_time_or_a_timed_run_is_offered() {
        let stutter = run(110.0, 41.2, Some(85.0), Some(20.0));
        let advice = advice_for(&stutter);
        assert_eq!(titles(&advice), ["Time one run to find the long frames"]);
        assert_eq!(advice[0].apply, Some(Apply::CardTimes(true)));
        assert!(
            advice[0].why.starts_with(
                "The 1% low was 41.2 fps against a 110.0 fps average: the long frames are the problem, \
                 not the average."
            ),
            "{}",
            advice[0].why
        );
        // With the card's time: its heaviest work worth naming, past the
        // timing's own cost and a name the launcher cannot explain.
        let times = cardtimes::parse(TIMES).unwrap();
        let advice = advise(&stutter, None, Some(&times));
        assert_eq!(
            titles(&advice),
            ["The long frames are the problem, not the average"]
        );
        assert_eq!(advice[0].apply, None);
        assert!(
            advice[0].why.starts_with(
                "The 1% low was 41.2 fps against a 110.0 fps average. The last \"Where frame time goes\" \
                 run puts the most of the card's time in \"between lists: a submission not yet sent\", \
                 2.95 ms a frame (its longest stretch 16.20 ms). The card waited for work that had not \
                 been sent yet"
            ),
            "{}",
            advice[0].why
        );
        // Only unexplained names left: the heaviest of them.
        let odd = cardtimes::parse(
            "the card's time by what ran (LARP_CARD_TIMES): graphics queue 9.00 ms in 3 kinds; the \
             heaviest as ms a frame (stretches a frame, the longest stretch in ms): some name nobody \
             knows 4.800 (1.0, 5.000)",
        )
        .unwrap();
        assert!(
            advise(&stutter, None, Some(&odd))[0]
                .why
                .contains("\"some name nobody knows\"")
        );
        // A long 99th percentile with a fair 1% low says so too.
        let mut spiky = run(100.0, 70.0, Some(85.0), Some(20.0));
        spiky.report.p99_ms = 26.0;
        let advice = advice_for(&spiky);
        assert!(
            advice[0].why.starts_with(
                "The 99th percentile frame took 26.00 ms, 2.6 times an average frame at 100.0 fps"
            ),
            "{}",
            advice[0].why
        );
        // Neither: no word of long frames.
        assert!(
            !titles(&advice_for(&run(100.0, 70.0, Some(85.0), Some(20.0))))
                .iter()
                .any(|t| t.contains("long frames"))
        );
    }

    #[test]
    fn generated_pictures_left_out_bring_even_pacing() {
        let mut dropping = run(100.0, 80.0, Some(85.0), Some(20.0));
        dropping.report.on_screen_fps = Some(140.0);
        let advice = advice_for(&dropping);
        assert_eq!(titles(&advice), ["Even frame pacing"]);
        assert_eq!(advice[0].apply, Some(Apply::EvenPacing(true)));
        assert!(advice[0].why.contains(
            "about 140 pictures a second reached the screen for the game's 100.0 fps (1.4 for each"
        ));
        // Already on, or enough on screen: nothing of it.
        let paced = with(dropping.clone(), "even_pacing", "on");
        assert_eq!(titles(&advice_for(&paced)), ["Nothing to change"]);
        dropping.report.on_screen_fps = Some(190.0);
        assert_eq!(titles(&advice_for(&dropping)), ["Nothing to change"]);
    }

    #[test]
    fn a_change_since_the_run_compared_is_judged_by_compares_figures() {
        let old = run(100.0, 70.0, Some(85.0), Some(20.0));
        let mut new = with(
            run(104.0, 72.1, Some(85.0), Some(20.0)),
            "submit_ahead",
            "on",
        );
        new.number = 13;
        let advice = advise(&new, Some(&old), None);
        let last = advice.last().unwrap();
        assert_eq!(last.tone, Tone::Better);
        assert_eq!(last.title, "Run 13 was faster than Run 12");
        assert_eq!(
            last.why,
            "+4.0 fps (+4.0%) in average, +2.1 fps (+3.0%) in 1% low. Changed: Submit ahead: off -> on. \
             Worth keeping."
        );
        assert_eq!(
            advise(&old, Some(&new), None).last().unwrap().tone,
            Tone::Worse
        );
        // Within a percent: noise.
        let close = with(
            run(100.5, 70.2, Some(85.0), Some(20.0)),
            "submit_ahead",
            "on",
        );
        let line = advise(&close, Some(&old), None).pop().unwrap();
        assert!(line.title.ends_with("are within noise"), "{}", line.title);
        assert!(line.why.contains("each within 1%"));
        // One better, one worse.
        let traded = with(
            run(104.0, 60.0, Some(85.0), Some(20.0)),
            "submit_ahead",
            "on",
        );
        let line = advise(&traded, Some(&old), None).pop().unwrap();
        assert!(line.title.ends_with("traded one figure for the other"));
        // No switch differs, or one of the two is not a fair run: no line.
        let same = run(104.0, 72.1, Some(85.0), Some(20.0));
        assert!(
            advise(&same, Some(&old), None)
                .iter()
                .all(|a| a.tone != Tone::Better)
        );
        let timed = with(new.clone(), "card_times", "on");
        assert!(
            advise(&timed, Some(&old), None)
                .iter()
                .all(|a| a.tone != Tone::Better)
        );
        let mut compiled = old.clone();
        compiled.report.compiled = Some(COMPILE_RUN);
        assert!(
            advise(&new, Some(&compiled), None)
                .iter()
                .all(|a| a.tone != Tone::Better)
        );
    }

    #[test]
    fn nothing_to_change_says_so_with_the_runs_figures() {
        let fine = run(112.8, 84.1, Some(88.0), Some(41.0));
        let advice = advice_for(&fine);
        assert_eq!(advice.len(), 1);
        assert_eq!(
            (
                advice[0].tone,
                advice[0].title.as_str(),
                advice[0].why.as_str()
            ),
            (
                Tone::Calm,
                "Nothing to change",
                "The card was busy 88% and the 1% low is 84.1 fps, against a 112.8 fps average."
            )
        );
        let unknown = Run {
            switches: Vec::new(),
            ..run(112.8, 84.1, None, None)
        };
        assert_eq!(
            advice_for(&unknown)[0].why,
            "The 1% low is 84.1 fps, against a 112.8 fps average."
        );
    }

    #[test]
    fn an_apply_sets_its_one_setting_as_the_page_does() {
        let mut s = Settings::default();
        for apply in [
            Apply::RenderSize("performance"),
            Apply::FrameRate("90"),
            Apply::FrameGeneration("2x"),
            Apply::EvenPacing(true),
            Apply::CardTimes(true),
        ] {
            assert!(!apply.is_set(&s), "{apply:?}");
            let before = s.clone();
            apply.set(&mut s);
            assert!(apply.is_set(&s), "{apply:?}");
            // Only its own setting changed, and the start follows it: by its
            // variable, or for a row shared with F10 by the pick written into
            // the F10 menu's file.
            let env = s.environment(&config::Layout {
                root: "L".into(),
                larp_exe: "L/bin/larp.exe".into(),
            });
            assert!(
                env.iter().any(|(k, _)| k == apply.var()) || crate::f10rows::pick_for_var(&s, apply.var()).is_some(),
                "{apply:?}"
            );
            assert_eq!(
                Settings::parse(&s.to_ini()),
                s,
                "{apply:?} survives launcher.ini"
            );
            assert_ne!(before, s);
        }
        assert_eq!(
            (
                s.upscaler_scale.as_str(),
                s.frame_rate.as_str(),
                s.frame_generation.as_str()
            ),
            ("performance", "90", "2x")
        );
        assert!(s.even_pacing && s.card_times);
        Apply::CardTimes(false).set(&mut s);
        assert!(!s.card_times);
        assert_eq!(Apply::RenderSize("performance").label(), "Use Performance");
        assert_eq!(Apply::FrameRate("90").label(), "Cap at 90 fps");
        // An extra line naming the variable wins over the launcher's own.
        assert!(!Apply::RenderSize("performance").overridden(&s));
        s.extra_env = "# mine\nlarp_upscaler_scale=quality".into();
        assert!(Apply::RenderSize("performance").overridden(&s));
        assert!(!Apply::FrameRate("90").overridden(&s));
    }

    #[test]
    fn the_players_usual_run_at_the_cards_limit_reads_in_order() {
        // FSR Balanced, frame generation 2x, cap 120, a card at its limit
        // with long frames and pictures left out: the free steps first.
        let mut r = run(84.0, 38.0, Some(98.0), Some(82.0));
        r.report.on_screen_fps = Some(120.0);
        let advice = advice_for(&r);
        assert_eq!(
            titles(&advice),
            [
                "Time one run to find the long frames",
                "Even frame pacing",
                "Render size one step faster: Performance",
                "Ray tracing is the costliest picture setting"
            ]
        );
    }
}
