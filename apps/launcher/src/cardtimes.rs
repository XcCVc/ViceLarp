//! The card's time by what ran, as a "Where frame time goes (one run)" run
//! logs it (`LARP_CARD_TIMES`, `larp_gpu::cardzones::report`): the line read
//! back from `logs\play.log` (or `play.prev.log`, the run before) so the Runs
//! page can draw it as bars with a word on what each kind of work is.
//!
//! The line is long (the heaviest forty, then the draws' heaviest thirty) and
//! the log around it can be large, so the log is scanned a line at a time and
//! only the last such line is kept.

use std::io::BufRead;
use std::path::{Path, PathBuf};

/// What the line starts with, after the log's own prefix.
pub(crate) const START: &str = "the card's time by what ran (LARP_CARD_TIMES)";
/// What a line of a few frames a run times by itself starts with
/// (`larp_gpu::cardzones::samples`), and whose frames they are behind it.
const SAMPLE_START: &str = "the card's time by what ran in ";
const SAMPLES_OF: [(&str, Of); 2] = [("a slow stretch (from ", Of::Slow), ("usual play (from ", Of::Usual)];
const HEAVIEST: &str =
    "the heaviest as ms a frame (stretches a frame, the longest stretch in ms): ";
const DRAWS: &str = "; the draws of all pipelines";
/// The queue a stretch ran on, after its name, when it is not the graphics
/// queue.
const COMPUTE: &str = " (compute queue)";
/// Lines longer than this are not the card's line (it is some kilobytes):
/// what a log holds past it is skipped rather than kept in memory.
const LONGEST_LINE: usize = 1 << 20;

/// One kind of work: its time a frame, and how it came.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// As logged, the queue's tag included.
    pub name: String,
    pub ms: f64,
    /// Stretches a frame, and the longest stretch in ms (none when the
    /// line was cut there).
    pub stretches: Option<f64>,
    pub longest_ms: Option<f64>,
}

impl Entry {
    /// The name without the queue's tag, and whether it ran on the compute
    /// queue.
    pub fn plain_name(&self) -> (&str, bool) {
        match self.name.strip_suffix(COMPUTE) {
            Some(name) => (name, true),
            None => (&self.name, false),
        }
    }
}

/// One report of the card's time, per frame over its frames.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CardTimes {
    pub frames: Option<f64>,
    /// Each queue's time a frame and the kinds of work it ran.
    pub graphics: Option<(f64, u32)>,
    pub compute: Option<(f64, u32)>,
    /// The heaviest first, as logged.
    pub heaviest: Vec<Entry>,
}

/// The number at the start of `text` (digits and a point).
fn leading_number(text: &str) -> Option<f64> {
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    text[..end].parse().ok().filter(|v: &f64| v.is_finite())
}

/// `<queue> X ms in K kinds`, after `key`.
fn queue(line: &str, key: &str) -> Option<(f64, u32)> {
    let rest = &line[line.find(key)? + key.len()..];
    let ms = leading_number(rest)?;
    let kinds = rest
        .find(" ms in ")
        .and_then(|at| leading_number(&rest[at + " ms in ".len()..]))
        .unwrap_or(0.0);
    Some((ms, kinds as u32))
}

/// `name ms (stretches, longest)`. An entry cut inside its brackets keeps
/// its time; one cut before them is none, as its time may be cut too.
fn entry(text: &str) -> Option<Entry> {
    let (head, inner) = text.trim().rsplit_once(" (")?;
    let (name, ms) = head.rsplit_once(' ')?;
    let ms = leading_number(ms).filter(|_| ms.bytes().all(|b| b.is_ascii_digit() || b == b'.'))?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let (stretches, longest_ms) = match inner.strip_suffix(')') {
        Some(whole) => whole.split_once(", ").map_or((None, None), |(n, l)| {
            (leading_number(n), leading_number(l))
        }),
        // Cut: the stretches only if the longest followed them.
        None => (
            inner.split_once(", ").and_then(|(n, _)| leading_number(n)),
            None,
        ),
    };
    Some(Entry {
        name: name.to_owned(),
        ms,
        stretches,
        longest_ms,
    })
}

/// The figures of the card's line, if `line` is one (with or without the
/// log's own prefix). A line cut short gives what it holds.
pub fn parse(line: &str) -> Option<CardTimes> {
    figures(&line[line.find(START)?..])
}

/// Whose frames a run timed by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of {
    /// A stretch the card held at a low rate.
    Slow,
    /// The world as the run usually went.
    Usual,
}

/// The card's time in a few frames of a run that was not timed.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub of: Of,
    /// The second of the run the stretch began at (of usual play: the one
    /// before the sample), and the frame rate then.
    pub from_s: u64,
    pub fps: f64,
    pub times: CardTimes,
}

/// [`parse`] for a sample's line.
fn parse_sample(line: &str) -> Option<Sample> {
    let line = &line[line.find(SAMPLE_START)? + SAMPLE_START.len()..];
    let (of, line) = SAMPLES_OF.iter().find_map(|(start, of)| Some((*of, line.strip_prefix(start)?)))?;
    let (from_s, line) = line.split_once(" s, ")?;
    let fps = leading_number(line).filter(|&fps| fps > 0.0)?;
    Some(Sample { of, from_s: from_s.parse().ok()?, fps, times: figures(line)? })
}

/// The samples of the latest run, and when its log was last written (in
/// seconds since 1970; 0: not known).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Samples {
    pub all: Vec<Sample>,
    pub written: u64,
}

impl Samples {
    /// Those of the run that ended at `ended`: none if the log is another's
    /// (one that crashed or never began is not kept).
    pub fn of_run(&self, ended: u64) -> &[Sample] {
        if self.written > 0 && ended > 0 && self.written.abs_diff(ended) <= 600 { &self.all } else { &[] }
    }
}

/// The figures of `line`, which is one of the card's.
fn figures(line: &str) -> Option<CardTimes> {
    let mut times = CardTimes {
        frames: line
            .find("per frame over ")
            .and_then(|at| leading_number(&line[at + "per frame over ".len()..])),
        graphics: queue(line, "graphics queue "),
        compute: queue(line, "compute queue "),
        heaviest: Vec::new(),
    };
    if let Some(at) = line.find(HEAVIEST) {
        let rest = &line[at + HEAVIEST.len()..];
        let rest = rest.find(DRAWS).map_or(rest, |end| &rest[..end]);
        times.heaviest = rest.split("; ").filter_map(entry).collect();
    }
    (times.graphics.is_some() || !times.heaviest.is_empty()).then_some(times)
}

/// The card's work in `times` by its kind, ms a frame, the heaviest first.
/// What the line's list leaves out of its queues' time is "other"; the
/// card's waits are not work.
pub fn parts(times: &CardTimes) -> Vec<(Kind, f64)> {
    let mut kinds: Vec<(Kind, f64)> = Vec::new();
    let mut add = |kind: Kind, ms: f64| match kinds.iter_mut().find(|(k, _)| *k == kind) {
        Some((_, sum)) => *sum += ms,
        None => kinds.push((kind, ms)),
    };
    let mut left: f64 = [times.graphics, times.compute].iter().flatten().map(|(ms, _)| ms).sum();
    for e in &times.heaviest {
        let kind = kind(&e.name);
        if kind != Kind::Idle {
            add(kind, e.ms);
            left -= e.ms;
        }
    }
    if left > 0.0 {
        add(Kind::Other, left);
    }
    kinds.sort_by(|a, b| b.1.total_cmp(&a.1));
    kinds
}

/// The kinds of work that took most of `times` ([`parts`]): `most` of them
/// at most, none under a tenth of the whole, and not "other".
pub fn heaviest_kinds(times: &CardTimes, most: usize) -> Vec<(&'static str, f64)> {
    let parts = parts(times);
    let whole: f64 = parts.iter().map(|(_, ms)| ms).sum();
    let named = parts.into_iter().filter(|(kind, ms)| *kind != Kind::Other && *ms * 10.0 >= whole);
    named.take(most).map(|(kind, ms)| (kind.words(), ms)).collect()
}

/// What a kind of work is, as far as its name says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The card with nothing to run: time no timestamp accounts for.
    Idle,
    FrameGeneration,
    Upscaling,
    /// Uploads, streaming, and the layer's copies of the game's memory.
    Copies,
    RayTracing,
    /// The game's own drawing and compute work.
    Game,
    Other,
}

impl Kind {
    /// The kind in the player's words, as in the middle of a sentence.
    pub fn words(self) -> &'static str {
        match self {
            Kind::Idle => "the card waiting",
            Kind::FrameGeneration => "frame generation",
            Kind::Upscaling => "upscaling",
            Kind::Copies => "copies and streaming",
            Kind::RayTracing => "ray tracing",
            Kind::Game => "the game's own work",
            Kind::Other => "other",
        }
    }
}

pub fn kind(name: &str) -> Kind {
    let name = name.strip_suffix(COMPUTE).unwrap_or(name);
    if name.starts_with("between lists") {
        Kind::Idle
    } else if name.contains("frame generation") {
        Kind::FrameGeneration
    } else if name.contains("upscal") || name.contains("sharpening") {
        Kind::Upscaling
    } else if name.contains("ray-tracing") || name.contains("for the builds") {
        Kind::RayTracing
    } else if name.starts_with("layer: ")
        && ["cop", "upload", "readback", "twins"]
            .iter()
            .any(|w| name.contains(w))
    {
        Kind::Copies
    } else if name.starts_with("draws") || name.starts_with("compute ") || name == "dispatches" {
        Kind::Game
    } else {
        Kind::Other
    }
}

/// A line on what the work of that name is, in plain words, where the
/// layer's code says (`larp_gpu::cardzones` and the marks it is given);
/// none for a name that is not one of those.
pub fn explain(name: &str) -> Option<&'static str> {
    let name = name.strip_suffix(COMPUTE).unwrap_or(name);
    // The most particular first: every idle kind starts with the plain one.
    const KNOWN: &[(&str, &str)] = &[
        (
            "between lists: a submission not yet sent",
            "The card waited for work that had not been sent yet: the CPU side (the game's or the layer's sending) set the pace, not the card.",
        ),
        (
            "between lists: a submission sent and not begun, behind a wait for the copy queue",
            "Work was there but waited for copies (uploads, streaming) to finish first.",
        ),
        (
            "between lists: a submission sent and not begun, behind a wait for the other queue",
            "Work was there but waited for the other queue (graphics and compute waiting on each other).",
        ),
        (
            "between lists: a submission sent and not begun, behind a wait for the relay's fetch",
            "Work was there but waited for the layer to fetch pieces of the game's memory onto the card.",
        ),
        (
            "between lists: a submission sent and not begun",
            "Work was sent but not begun yet: it waited behind other work put ahead of it.",
        ),
        (
            "between lists: lists of one submission",
            "Small gaps between lists sent together: the layer's step from one list to the next.",
        ),
        (
            "between lists: the lists' read-backs of their timestamps",
            "What this measuring itself costs.",
        ),
        (
            "between lists: a list the queue had and not begun",
            "The card had the next list and had not begun it yet, after the work named.",
        ),
        (
            "between lists",
            "The card idle between lists, waiting for work: a CPU or sending limit, not the card's.",
        ),
        (
            "list start, before a draw or dispatch",
            "The game's clears, copies and barriers at the start of a list, before it draws.",
        ),
        (
            "the title's work behind its upscaler dispatch",
            "The game's copies, clears and barriers right after the upscaler.",
        ),
        (
            "layer: frame generation's pictures into the window",
            "Frame generation showing its pictures in the window.",
        ),
        (
            "layer: frame generation's cop",
            "Frame generation's copies of the game's picture, depth and motion.",
        ),
        (
            "layer: FSR frame generation",
            "Frame generation: FSR making the generated pictures.",
        ),
        (
            "layer: DLSS frame generation",
            "Frame generation: DLSS making the generated pictures.",
        ),
        (
            "layer: MVFG frame generation",
            "Frame generation: MVFG making the generated pictures.",
        ),
        (
            "layer: FSR upscaling",
            "Upscaling: FSR making the full-size picture.",
        ),
        (
            "layer: DLSS upscaling",
            "Upscaling: DLSS making the full-size picture.",
        ),
        (
            "layer: DittoSR upscaling",
            "Upscaling: DittoSR making the full-size picture.",
        ),
        ("layer: upscaler", "The layer's work around the upscaler."),
        (
            "layer: NIS sharpening",
            "Sharpening of the upscaled picture.",
        ),
        (
            "layer: the present's copy",
            "Copying the finished picture into the window.",
        ),
        (
            "layer: texture uploads",
            "Copies and streaming: textures uploaded to the card as the city streams in.",
        ),
        (
            "layer: uploads into texture objects",
            "Copies and streaming: textures uploaded to the card as the city streams in.",
        ),
        (
            "layer: mip handles' copies",
            "Copies and streaming: texture levels copied into place.",
        ),
        (
            "layer: readback objects' bytes up",
            "Copies of memory the game reads back from the card.",
        ),
        (
            "layer: card copies brought up to date",
            "Copies: the layer keeping its copies of the game's memory up to date.",
        ),
        (
            "layer: copies between card copies",
            "Copies: the layer keeping its copies of the game's memory up to date.",
        ),
        (
            "layer: compare of card copies",
            "The layer checking its copies of the game's memory for changes.",
        ),
        (
            "layer: copies back behind the lists",
            "Copies: the layer's copies of the game's memory written back after its lists.",
        ),
        (
            "layer: depth textures and their twins",
            "Copies of depth textures the layer keeps a twin of.",
        ),
        (
            "layer: ray-tracing structure builds",
            "Ray tracing: building the structures rays are traced against.",
        ),
        (
            "layer: position copies for the builds",
            "Ray tracing: positions copied for those builds.",
        ),
        (
            "layer: preludes",
            "The layer's set-up at the start of the game's lists.",
        ),
        (
            "layer: title's waits for earlier work, recorded again",
            "The game's own waits for earlier work.",
        ),
        ("draws", "The game's own drawing, by its shader programs."),
        (
            "compute ",
            "The game's own compute work (one shader program).",
        ),
    ];
    KNOWN
        .iter()
        .find(|(start, _)| name.starts_with(start))
        .map(|(_, words)| *words)
}

/// The last line of `log` that holds `needle`, read a line at a time; bytes
/// that are not UTF-8 are replaced in the line returned.
pub fn last_line_with(log: impl BufRead, needle: &str) -> std::io::Result<Option<String>> {
    Ok(last_lines_with(log, &[needle])?.pop().flatten())
}

/// For each of `needles`, the last line of `log` that holds it, in one
/// pass a line at a time, as [`last_line_with`] finds one.
pub fn last_lines_with(log: impl BufRead, needles: &[&str]) -> std::io::Result<Vec<Option<String>>> {
    let mut last = vec![None; needles.len()];
    each_line(log, |text| {
        for (needle, last) in needles.iter().zip(last.iter_mut()) {
            if text.contains(needle) {
                *last = Some(text.to_owned());
            }
        }
    })?;
    Ok(last)
}

/// Every line of `log` to `check`, one at a time: bytes that are not UTF-8
/// replaced, a line past [`LONGEST_LINE`] skipped.
fn each_line(mut log: impl BufRead, mut check: impl FnMut(&str)) -> std::io::Result<()> {
    let mut line = Vec::new();
    let mut skipping = false;
    let mut check = |line: &[u8]| check(&String::from_utf8_lossy(line));
    loop {
        let buf = log.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let end = buf.iter().position(|&b| b == b'\n');
        let part = &buf[..end.unwrap_or(buf.len())];
        if !skipping {
            if line.len() + part.len() > LONGEST_LINE {
                skipping = true;
                line.clear();
            } else {
                line.extend_from_slice(part);
            }
        }
        let used = end.map_or(buf.len(), |e| e + 1);
        log.consume(used);
        if end.is_some() {
            if !skipping {
                check(&line);
            }
            line.clear();
            skipping = false;
        }
    }
    if !skipping && !line.is_empty() {
        check(&line);
    }
    Ok(())
}

/// The card's line found in the logs, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub times: CardTimes,
    pub log: PathBuf,
    /// When the log was last written, in seconds since 1970 (0: not known).
    pub written: u64,
}

/// When `file` was last written, in seconds since 1970 (0: not known).
fn written(file: &std::fs::File) -> u64 {
    let at = file.metadata().and_then(|m| m.modified()).ok();
    at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// The latest card's line of `play.log` in `logs`, else of `play.prev.log`
/// (a timing run followed by a normal one).
pub fn find(logs: &Path) -> Option<Found> {
    ["play.log", "play.prev.log"].iter().find_map(|name| {
        let path = logs.join(name);
        let file = std::fs::File::open(&path).ok()?;
        let written = written(&file);
        let line = last_line_with(std::io::BufReader::new(file), START).ok()??;
        let times = parse(&crate::run::strip_ansi(&line))?;
        Some(Found {
            times,
            log: path,
            written,
        })
    })
}

/// What the latest run timed by itself (`play.log` only).
pub fn samples(logs: &Path) -> Samples {
    let Ok(file) = std::fs::File::open(logs.join("play.log")) else {
        return Samples::default();
    };
    let mut found = Samples { all: Vec::new(), written: written(&file) };
    let _ = each_line(std::io::BufReader::new(file), |line| {
        if line.contains(SAMPLE_START) {
            found.all.extend(parse_sample(&crate::run::strip_ansi(line)));
        }
    });
    found
}

/// The line larp logs when AMD's runtime (or DittoSR) answers the title's
/// upscaler (`larp_gpu::fsr`), with the version that runs as `runs="…"`.
pub(crate) const UPSCALER_MADE: &str = "the title's upscaler context made";

/// Which upscaler version answered in the latest run (`play.log` only: the
/// run before may have used another): "FSR 4.0.2", "DittoSR 1.2".
pub fn upscaler_ran(logs: &Path) -> Option<String> {
    let file = std::fs::File::open(logs.join("play.log")).ok()?;
    let line = last_line_with(std::io::BufReader::new(file), UPSCALER_MADE).ok()??;
    upscaler_of(&crate::run::strip_ansi(&line))
}

/// The upscaler's name and the version that ran, from its line.
pub fn upscaler_of(line: &str) -> Option<String> {
    let at = line.find(UPSCALER_MADE)?;
    let head = line[..at].trim_end().trim_end_matches(':');
    let name = head.rsplit([' ', ':']).find(|w| !w.is_empty()).unwrap_or("FSR");
    let runs = line.split("runs=").nth(1)?;
    let runs = match runs.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => runs.split_whitespace().next()?,
    }
    .trim();
    if runs.is_empty() || runs == "?" {
        return None;
    }
    // The runtime names a version by its number ("4.0.2"); a name with a
    // word in it is shown as it is.
    Some(if runs.starts_with(|c: char| c.is_ascii_digit()) {
        format!("{name} {runs}")
    } else {
        runs.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upscaler_that_ran_is_read_from_its_line() {
        let line = "2026-12-11T10:00:00.000Z  INFO larp_gpu::fsr: FSR: the title's upscaler context made \
                    flags=0x1 title_flags=0x1 auto_exposure=false max_render=\"1488x840\" \
                    max_upscale=\"2560x1440\" headers=1.2.0 runs=\"4.0.2\"";
        assert_eq!(upscaler_of(line).as_deref(), Some("FSR 4.0.2"));
        let ditto = "INFO larp_gpu::fsr: DittoSR: the title's upscaler context made runs=1.2";
        assert_eq!(upscaler_of(ditto).as_deref(), Some("DittoSR 1.2"));
        let unknown = "INFO larp_gpu::fsr: FSR: the title's upscaler context made runs=\"?\"";
        assert_eq!(upscaler_of(unknown), None);
        assert_eq!(upscaler_of("INFO something else runs=4.0.2"), None);
    }

    #[test]
    fn only_the_latest_run_says_which_upscaler_ran() {
        let dir = std::env::temp_dir().join(format!("larp-upscaler-ran-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let line = "INFO larp_gpu::fsr: FSR: the title's upscaler context made runs=\"3.1.6\"";
        std::fs::write(dir.join("play.prev.log"), format!("{line}\n")).unwrap();
        std::fs::write(dir.join("play.log"), "a run without FSR\n").unwrap();
        assert_eq!(upscaler_ran(&dir), None);
        std::fs::write(dir.join("play.log"), format!("{line}\nmore\n")).unwrap();
        assert_eq!(upscaler_ran(&dir).as_deref(), Some("FSR 3.1.6"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As `larp_gpu::cardzones::report` writes it (change both together),
    /// after the log's own prefix.
    const LINE: &str = "2026-12-10T21:14:03.123456Z  INFO larp_gpu::cardzones: the card's time by what ran \
        (LARP_CARD_TIMES), per frame over 1834 frames: graphics queue 12.41 ms in 38 kinds, compute queue 3.10 \
        ms in 12 kinds, 0.0 marks not taken (list full); the heaviest as ms a frame (stretches a frame, the \
        longest stretch in ms): between lists 4.210 (31.2, 18.400); between lists: a submission not yet sent \
        2.950 (8.1, 16.200); layer: FSR frame generation (compute queue) 1.802 (1.0, 2.950); draws: vertex \
        1a2b3c4d5e6f7a8b + pixel 9f8e7d6c5b4a3921 1.204 (12.0, 3.100); compute 77aa55bb33cc11dd 0.950 (2.0, \
        1.200); layer: FSR upscaling 0.812 (1.0, 1.020); some name nobody knows 0.400 (1.0, 0.500); the draws \
        of all pipelines by their last stage's program (the pixel program where there is one), the heaviest \
        thirty of 412 as ms a frame: pixel 9f8e7d6c5b4a3921 1.204; pixel 0011223344556677 0.300";

    #[test]
    fn the_cards_line_is_read() {
        let t = parse(LINE).unwrap();
        assert_eq!(t.frames, Some(1834.0));
        assert_eq!(t.graphics, Some((12.41, 38)));
        assert_eq!(t.compute, Some((3.1, 12)));
        let names: Vec<_> = t.heaviest.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "between lists",
                "between lists: a submission not yet sent",
                "layer: FSR frame generation (compute queue)",
                "draws: vertex 1a2b3c4d5e6f7a8b + pixel 9f8e7d6c5b4a3921",
                "compute 77aa55bb33cc11dd",
                "layer: FSR upscaling",
                "some name nobody knows",
            ]
        );
        assert_eq!(
            t.heaviest[0],
            Entry {
                name: "between lists".into(),
                ms: 4.21,
                stretches: Some(31.2),
                longest_ms: Some(18.4),
            }
        );
        assert_eq!(
            t.heaviest[2].plain_name(),
            ("layer: FSR frame generation", true)
        );
        assert_eq!(t.heaviest[0].plain_name(), ("between lists", false));
    }

    /// As `larp_gpu::cardzones::samples` writes it (change both together).
    fn sample_line(of: &str, from_s: u64) -> String {
        let by_switch = "what ran (LARP_CARD_TIMES), per frame over 1834 frames: ";
        assert!(LINE.contains(by_switch));
        LINE.replace(by_switch, &format!("what ran in {of} (from {from_s} s, 15.0 fps), per frame over 60 frames: "))
    }

    #[test]
    fn a_samples_line_is_read_and_is_not_a_timed_runs() {
        let line = sample_line("a slow stretch", 751);
        assert_eq!(parse(&line), None, "a run that was not timed");
        let slow = parse_sample(&line).unwrap();
        assert_eq!((slow.of, slow.from_s, slow.fps, slow.times.frames), (Of::Slow, 751, 15.0, Some(60.0)));
        assert_eq!(slow.times.heaviest, parse(LINE).unwrap().heaviest);
        assert_eq!(parse_sample(&sample_line("usual play", 130)).unwrap().of, Of::Usual);
        for other in [LINE, &sample_line("something newer", 5), &line[..line.find("51 s, ").unwrap()]] {
            assert_eq!(parse_sample(other), None, "{other}");
        }
        // All of them in the latest run's log, and of no other's.
        let dir = std::env::temp_dir().join(format!("larp-samples-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("play.prev.log"), &line).unwrap();
        assert_eq!(samples(&dir), Samples::default());
        std::fs::write(dir.join("play.log"), format!("{}\na line\n{line}\n{LINE}\n", sample_line("usual play", 130))).unwrap();
        let found = samples(&dir);
        assert_eq!(found.all.iter().map(|s| s.from_s).collect::<Vec<_>>(), [130, 751]);
        assert_eq!(found.of_run(found.written + 5).len(), 2);
        assert!(found.of_run(found.written - 7_200).is_empty(), "an earlier run's end");
        assert!(found.of_run(0).is_empty() && Samples { written: 0, ..found }.of_run(5).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_heaviest_kinds_are_work_summed_by_kind() {
        let times = parse(LINE).unwrap();
        // The game's 1.204 and 0.950, frame generation's 1.802; upscaling's
        // 0.812 is under a tenth of the 15.51 ms, and waiting is no work.
        let kinds = heaviest_kinds(&times, 3);
        assert_eq!(kinds.iter().map(|(k, _)| *k).collect::<Vec<_>>(), ["the game's own work", "frame generation"]);
        assert!((kinds[0].1 - 2.154).abs() < 1e-9);
        assert_eq!(heaviest_kinds(&times, 1).len(), 1);
        assert!(heaviest_kinds(&CardTimes::default(), 3).is_empty());
        // All of the queues' time is in the parts, but for the waits.
        let parts = parts(&times);
        assert!((parts.iter().map(|(_, ms)| ms).sum::<f64>() - 15.51).abs() < 1e-9, "{parts:?}");
        assert!(parts.iter().all(|(kind, _)| *kind != Kind::Idle));
    }

    #[test]
    fn a_cut_line_gives_what_it_holds_and_other_lines_nothing() {
        // Cut inside the heaviest list: the whole entries stay, the cut one goes.
        let cut = &LINE[..LINE.find("1.204 (12.0").unwrap() + 3];
        let t = parse(cut).unwrap();
        assert_eq!(t.heaviest.len(), 3);
        assert_eq!(t.graphics, Some((12.41, 38)));
        // Cut inside the last entry's brackets: its time stays.
        let bracket = &LINE[..LINE.find("(31.2, 18").unwrap() + 6];
        let t = parse(bracket).unwrap();
        assert_eq!(t.heaviest.len(), 1);
        assert_eq!((t.heaviest[0].ms, t.heaviest[0].stretches), (4.21, None));
        // Cut before the queues: nothing to show.
        assert_eq!(parse(&LINE[..LINE.find("graphics").unwrap()]), None);
        assert_eq!(parse("125.7 fps, 8.0 ms/frame (2.0 ms preparing)"), None);
        assert_eq!(parse(""), None);
        // Junk in place of numbers is not a figure.
        let junk = LINE.replace("between lists 4.210", "between lists 4.2x0");
        assert_ne!(parse(&junk).unwrap().heaviest[0].name, "between lists");
    }

    #[test]
    fn well_known_names_are_explained_and_the_rest_are_not() {
        assert!(explain("between lists").unwrap().contains("CPU"));
        assert!(
            explain("between lists: a submission not yet sent")
                .unwrap()
                .contains("CPU side")
        );
        assert!(explain("between lists: a submission sent and not begun, behind a wait for the copy queue (compute queue)")
            .unwrap()
            .contains("copies"));
        assert!(
            explain("layer: FSR frame generation (compute queue)")
                .unwrap()
                .starts_with("Frame generation")
        );
        assert!(
            explain("layer: texture uploads")
                .unwrap()
                .contains("streaming")
        );
        assert!(
            explain("draws: vertex 1a + pixel 2b")
                .unwrap()
                .contains("drawing")
        );
        assert_eq!(explain("some name nobody knows"), None);
        assert_eq!(explain("pixel 9f8e7d6c5b4a3921"), None);
        assert_eq!(kind("between lists: lists of one submission"), Kind::Idle);
        assert_eq!(
            kind("layer: frame generation's copies of the title's picture"),
            Kind::FrameGeneration
        );
        assert_eq!(kind("layer: FSR upscaling"), Kind::Upscaling);
        assert_eq!(kind("layer: card copies brought up to date"), Kind::Copies);
        assert_eq!(
            kind("layer: ray-tracing structure builds"),
            Kind::RayTracing
        );
        assert_eq!(kind("compute 77aa55bb33cc11dd (compute queue)"), Kind::Game);
        assert_eq!(kind("some name nobody knows"), Kind::Other);
    }

    #[test]
    fn the_last_line_is_found_in_a_log_with_junk() {
        let older = LINE.replace("per frame over 1834", "per frame over 900");
        let mut log = Vec::new();
        log.extend_from_slice(b"\xff\xfe not text \xc3\x28\n");
        log.extend_from_slice(older.as_bytes());
        log.extend_from_slice(b"\r\nfiller\n");
        // A line too long to be the card's is skipped, not kept.
        log.extend(std::iter::repeat_n(b'x', LONGEST_LINE + 10));
        log.extend_from_slice(START.as_bytes());
        log.push(b'\n');
        log.extend_from_slice(b"\xe9 ");
        log.extend_from_slice(LINE.as_bytes());
        log.extend_from_slice(b"\nlast line, no newline");
        let found = last_line_with(std::io::Cursor::new(&log), START)
            .unwrap()
            .unwrap();
        assert!(found.starts_with('\u{fffd}'), "the bad byte is replaced");
        assert_eq!(parse(&found).unwrap().frames, Some(1834.0));
        // Small reads, as a slow disk gives them.
        let reader = std::io::BufReader::with_capacity(7, std::io::Cursor::new(&log));
        assert_eq!(last_line_with(reader, START).unwrap(), Some(found));
        assert_eq!(
            last_line_with(std::io::Cursor::new(b"nothing\n"), START).unwrap(),
            None
        );
        // The last line counts without its newline too.
        let tail = format!("a\n{LINE}");
        assert!(
            last_line_with(std::io::Cursor::new(tail.as_bytes()), START)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn several_needles_are_found_in_one_pass_each_its_last_line() {
        let log = "a one\nb one\na two\nno match\n\u{e9} b two";
        let reader = std::io::BufReader::with_capacity(5, std::io::Cursor::new(log.as_bytes()));
        assert_eq!(
            last_lines_with(reader, &["a ", "b ", "c "]).unwrap(),
            [Some("a two".to_owned()), Some("\u{e9} b two".to_owned()), None]
        );
        assert_eq!(last_lines_with(std::io::Cursor::new(b""), &["a"]).unwrap(), [None]);
        assert!(last_lines_with(std::io::Cursor::new(b"x\n"), &[]).unwrap().is_empty());
    }

    #[test]
    fn the_newest_log_with_the_line_is_used() {
        let dir = std::env::temp_dir().join(format!("larpcity-cardtimes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(find(&dir), None);
        // The timing run is the one before: play.log has none.
        std::fs::write(dir.join("play.log"), "a normal run\n").unwrap();
        std::fs::write(dir.join("play.prev.log"), format!("{LINE}\n")).unwrap();
        let found = find(&dir).unwrap();
        assert_eq!(found.log, dir.join("play.prev.log"));
        // The timing run is the last: play.log's line wins.
        let newer = LINE.replace("per frame over 1834", "per frame over 2000");
        std::fs::write(dir.join("play.log"), format!("{newer}\nmore\n")).unwrap();
        let found = find(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            (found.log.file_name().unwrap(), found.times.frames),
            ("play.log".as_ref(), Some(2000.0))
        );
    }
}
