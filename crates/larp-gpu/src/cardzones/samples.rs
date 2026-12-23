//! The card's time over a few frames, taken without being asked.
//!
//! The run's report says how fast it went and, where it was held slow
//! (`larp_core::hitches`), that the card was the wait; not what the card
//! ran. That took another run with `LARP_CARD_TIMES`, played to the same
//! places. So the lists of [`FRAMES`] frames take the timestamps they take
//! with the switch on, their time is summed by what ran ([`super::sum`]),
//! and one line says it ([`lines`]). Then the lists take none again. Two
//! kinds of frames are timed:
//!
//! - where the world is held under 25 fps with the card as the wait
//!   ([`Of::Slow`]): at most [`SLOW_MOST`] times a run, [`APART_MS`] apart;
//! - the world as the run usually goes ([`Of::Usual`]): after
//!   [`USUAL_AFTER_MS`] of it.
//!
//! **What it costs.** Without a sample, the one word every mark looks at
//! anyway ([`super::WORD`]), and once a second a look at how the run goes.
//! With one, a timestamp wherever a list's work becomes another kind, and
//! before that a heap and a read-back buffer for each list: made as lists
//! are taken into use again, a few a frame ([`Of::room`]), so that no frame
//! pays for them all, and let go the same way behind it. The lines say how
//! many were made, how long that took, and how fast the timed frames came.
//!
//! `LARP_CARD_TIMES=0` keeps it off; with `=1` the whole run is timed and
//! this has nothing to add.

use super::*;
use larp_core::hitches::{Cause, Slow, Usual, classify};
use std::time::{Duration, Instant};

/// The frames whose lists are timed.
const FRAMES: u32 = 60;
/// The frames after them, for lists on their way to land.
const LANDING: u32 = 4;
/// A sample cut before this many frames were timed is not said.
const LEAST: u32 = 10;
/// The slow stretches timed a run.
const SLOW_MOST: u32 = 4;
/// From the start of one to the start of the next (ms of the run).
const APART_MS: u64 = 60_000;
/// How long the run has gone as usual (ms) when that is timed: past its
/// start, and well into it.
const USUAL_AFTER_MS: [u64; 2] = [120_000, 900_000];
/// The frames lists are given their heaps over: at least as many as pass
/// until a list comes back into use, and at most.
const READY_LEAST: u32 = 8;
const READY_MOST: u32 = 600;
/// The marks a list takes: with the close's and one more, its timestamps
/// twice fill 64 KB, the least a buffer of its own takes.
pub(super) const MARKS_LEAST: usize = 2045;

/// Whose frames are timed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Slow,
    Usual,
}

impl Of {
    /// The heaps made a frame: 16 frames a second take more of it without a
    /// frame that stands out than 80 do.
    fn room(self) -> u32 {
        match self {
            Of::Slow => 32,
            Of::Usual => 4,
        }
    }
}

/// Whether `s` is one the card's time would explain.
fn worth(s: &Slow) -> bool {
    classify(&s.mean).cause == Cause::GpuWait
}

/// What a frame presented asks for.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    /// The lists have their heaps: they take marks from here on.
    Mark,
    /// They take no more.
    Unmark,
    /// Nothing was timed after all.
    Drop,
    /// Those that took some have landed: say this many frames' time.
    Say(u32),
}

/// Where a sample stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    None,
    /// Lists get their heaps, for this many frames so far.
    Ready(u32),
    /// Lists take marks, for this many frames so far.
    Timed(u32),
    /// This many frames were; so many more until their lists have landed.
    Landing(u32, u32),
}

/// The sample under way, and those before it.
struct Timer {
    of: Of,
    stage: Stage,
    slows: u32,
    usuals: usize,
    /// The run's time from which the next slow stretch may be timed (ms).
    next_ms: u64,
}

impl Timer {
    const fn new() -> Timer {
        Timer {
            of: Of::Usual,
            stage: Stage::None,
            slows: 0,
            usuals: 0,
            next_ms: 0,
        }
    }

    /// The world is held slow at `now_ms` of the run: whether a sample of it
    /// starts. (One of the usual that has timed nothing yet makes room.)
    fn slow(&mut self, now_ms: u64) -> bool {
        let free = match self.stage {
            Stage::None => true,
            Stage::Ready(_) => self.of == Of::Usual,
            _ => false,
        };
        if !free || self.slows == SLOW_MOST || now_ms < self.next_ms {
            return false;
        }
        (self.of, self.stage) = (Of::Slow, Stage::Ready(0));
        self.next_ms = now_ms + APART_MS;
        true
    }

    /// The run goes as usual, for `played_ms` in all: whether a sample of
    /// that starts.
    fn usual(&mut self, played_ms: u64) -> bool {
        let due = USUAL_AFTER_MS
            .get(self.usuals)
            .is_some_and(|&after| played_ms >= after);
        if self.stage != Stage::None || !due {
            return false;
        }
        (self.of, self.stage) = (Of::Usual, Stage::Ready(0));
        true
    }

    /// The run no longer goes as the sample's frames did.
    fn cut(&mut self) -> Step {
        match self.stage {
            Stage::Ready(_) => {
                self.stage = Stage::None;
                Step::Drop
            }
            Stage::Timed(n) => {
                self.stage = Stage::Landing(n, LANDING);
                Step::Unmark
            }
            Stage::None | Stage::Landing(..) => Step::Nothing,
        }
    }

    /// At each frame presented; `short`: since the last one a list went
    /// without the heap it needs.
    fn frame(&mut self, short: bool) -> Step {
        match self.stage {
            Stage::None => Step::Nothing,
            Stage::Ready(n) if (short || n < READY_LEAST) && n < READY_MOST => {
                self.stage = Stage::Ready(n + 1);
                Step::Nothing
            }
            Stage::Ready(_) => {
                self.stage = Stage::Timed(0);
                match self.of {
                    Of::Slow => self.slows += 1,
                    Of::Usual => self.usuals += 1,
                }
                Step::Mark
            }
            Stage::Timed(n) => {
                self.stage = Stage::Timed(n + 1);
                if n + 1 == FRAMES {
                    self.cut()
                } else {
                    Step::Nothing
                }
            }
            Stage::Landing(timed, left) if left > 1 => {
                self.stage = Stage::Landing(timed, left - 1);
                Step::Nothing
            }
            Stage::Landing(timed, _) => {
                self.stage = Stage::None;
                if timed >= LEAST {
                    Step::Say(timed)
                } else {
                    Step::Nothing
                }
            }
        }
    }
}

/// Of the sample under way: when its frames' kind began (ms of the run),
/// their mean frame then (us), and the time its own took.
struct Sample {
    from_ms: u64,
    us: u32,
    marking: Option<Instant>,
    took: Duration,
}

static TIMER: Mutex<Timer> = Mutex::new(Timer::new());
static SAMPLE: Mutex<Sample> = Mutex::new(Sample {
    from_ms: 0,
    us: 0,
    marking: None,
    took: Duration::ZERO,
});
/// The lists that made their timestamps since the last line, and how long
/// that took (us).
static MADE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The heaps that may still be made or let go before the next present, and
/// whether a list went without since the last. `Relaxed`: figures, each
/// right on its own.
static ROOM: AtomicU32 = AtomicU32::new(0);
static SHORT: AtomicBool = AtomicBool::new(false);

fn timer() -> std::sync::MutexGuard<'static, Timer> {
    TIMER.lock().unwrap_or_else(|e| e.into_inner())
}

fn sample() -> std::sync::MutexGuard<'static, Sample> {
    SAMPLE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn stamps_made(took: Duration) {
    MADE[0].fetch_add(1, Ordering::Relaxed);
    MADE[1].fetch_add(took.as_micros() as u64, Ordering::Relaxed);
}

/// Whether a list may make or let go its heap before the next present.
fn room() -> bool {
    let taken = ROOM.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    if taken.is_err() {
        SHORT.store(true, Ordering::Relaxed);
    }
    taken.is_ok()
}

/// For a list taken into use again, which no run of the card's holds: its
/// heap made ahead of a sample, and let go behind it. (A profiler's lists
/// keep theirs.)
pub(super) fn heap_of(stamps: &mut Option<Stamps>) {
    let w = word();
    if larp_tracy::ON || w & (ASKED | SAMPLED) != 0 {
        return;
    }
    if (w & READY != 0) != stamps.is_some() && room() {
        *stamps = if stamps.is_none() {
            super::stamps(MARKS_LEAST as u32 + 2)
        } else {
            None
        };
    }
}

/// Once a second, on the thread that presents: starts timing where there is
/// something to time, and stops where it ended.
pub(crate) fn look() {
    if larp_tracy::ON || word() & (ASKED | NEVER) != 0 {
        return;
    }
    act(
        larp_core::hitches::slow_now(),
        larp_core::hitches::usual_now(),
    );
}

/// [`look`], with how the run goes.
fn act(slow: Option<Slow>, usual: Option<Usual>) {
    let slow = slow.filter(worth);
    let mut t = timer();
    let begun = match (&slow, usual) {
        (Some(s), _) => t.slow(s.mean.at_ms).then_some((s.from_ms, s.mean.us)),
        (None, Some(u)) => t.usual(u.played_ms).then_some((u.at_ms, u.us)),
        (None, None) => None,
    };
    let goes_on = match t.of {
        Of::Slow => slow.is_some(),
        Of::Usual => slow.is_none() && usual.is_some(),
    };
    let step = if goes_on { Step::Nothing } else { t.cut() };
    let of = t.of;
    drop(t);
    if let Some((from_ms, us)) = begun {
        {
            let mut s = sample();
            (s.from_ms, s.us) = (from_ms, us);
        }
        MADE.iter().for_each(|n| n.store(0, Ordering::Relaxed));
        ROOM.store(of.room(), Ordering::Relaxed);
        SHORT.store(false, Ordering::Relaxed);
        WORD.fetch_or(READY | LEFT, Ordering::Relaxed);
    }
    take(step);
}

/// At each frame presented, once there was a sample.
pub(super) fn frame() {
    let short = SHORT.swap(false, Ordering::Relaxed);
    let mut t = timer();
    let (step, room) = (t.frame(short), t.of.room());
    drop(t);
    ROOM.store(room, Ordering::Relaxed);
    take(step);
}

fn take(step: Step) {
    match step {
        Step::Nothing => {}
        Step::Mark => {
            // What landed late last time, and what other lists made since.
            for queue in 0..2 {
                take_sums(queue);
            }
            FULL.store(0, Ordering::Relaxed);
            sample().marking = Some(Instant::now());
            WORD.fetch_or(SAMPLED, Ordering::Relaxed);
            WORD.fetch_and(!READY, Ordering::Relaxed);
        }
        Step::Unmark => {
            WORD.fetch_and(!SAMPLED, Ordering::Relaxed);
            let mut s = sample();
            s.took = s
                .marking
                .take()
                .map_or(Duration::ZERO, |began| began.elapsed());
        }
        Step::Drop => {
            WORD.fetch_and(!READY, Ordering::Relaxed);
        }
        Step::Say(frames) => lines(frames)
            .iter()
            .for_each(|line| tracing::info!("{line}")),
    }
}

/// The card's time over the sample's `frames`, by what ran, as
/// [`super::report`] says it of a whole run, and what the timing cost. (The
/// time between lists is not told: it takes a reading of the queue's clock
/// at every submission.)
fn lines(frames: u32) -> Vec<String> {
    let of = match timer().of {
        Of::Slow => "a slow stretch",
        Of::Usual => "usual play",
    };
    let per = f64::from(frames);
    let (from_s, fps, timed_fps) = {
        let s = sample();
        (
            s.from_ms / 1000,
            1e6 / f64::from(s.us.max(1)),
            per / s.took.as_secs_f64().max(1e-6),
        )
    };
    let mut kinds = ByKind::default();
    for queue in 0..2 {
        if let (Some(sums), Some(hz)) = (take_sums(queue), clock_hz(queue)) {
            kinds.add(queue, sums, hz, per);
        }
    }
    let [made, took] = MADE.each_ref().map(|n| n.swap(0, Ordering::Relaxed));
    let mut lines = vec![format!(
        "the card's time by what ran in {of} (from {from_s} s, {fps:.1} fps), per frame over {frames} frames: {}",
        kinds.text(FULL.swap(0, Ordering::Relaxed) as f64 / per)
    )];
    if !kinds.phases.is_empty() {
        lines.push(format!(
            "the card's time by render phase in {of}, as ms a frame (stretches a frame, the longest stretch in ms): {}",
            kinds.phases()
        ));
    }
    lines.push(format!(
        "timing it: {made} lists made their timestamps, in {:.1} ms together; the timed frames came at {timed_fps:.1} fps",
        took as f64 / 1e3
    ));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presents until the timer is done: the frames whose lists took marks,
    /// and what it said.
    fn run(t: &mut Timer) -> (u32, Option<u32>) {
        let (mut marked, mut marking) = (0, false);
        for _ in 0..2_000 {
            marked += u32::from(marking);
            match t.frame(false) {
                Step::Nothing | Step::Drop => {}
                Step::Mark => marking = true,
                Step::Unmark => marking = false,
                Step::Say(n) => return (marked, Some(n)),
            }
            if t.stage == Stage::None {
                return (marked, None);
            }
        }
        panic!("it never ended");
    }

    #[test]
    fn a_sample_is_timed_for_its_frames_and_said_once_they_landed() {
        let mut t = Timer::new();
        assert_eq!(t.frame(false), Step::Nothing, "nothing under way");
        assert!(t.slow(5_000));
        assert!(!t.slow(5_000) && !t.usual(u64::MAX), "one at a time");
        assert_eq!(run(&mut t), (FRAMES, Some(FRAMES)));
        assert_eq!((t.stage, t.frame(false)), (Stage::None, Step::Nothing));
    }

    #[test]
    fn a_run_times_only_so_many_slow_stretches_and_not_one_behind_the_other() {
        let mut t = Timer::new();
        for i in 0..u64::from(SLOW_MOST) {
            let at = i * APART_MS;
            assert!(i == 0 || !t.slow(at - 1), "{i}: a minute apart");
            assert!(t.slow(at), "{i}");
            run(&mut t);
        }
        assert!(!t.slow(u64::MAX / 2), "no more in this run");
        // They leave the usual its own.
        assert!(t.usual(USUAL_AFTER_MS[0]));
    }

    #[test]
    fn the_usual_is_timed_past_the_start_and_well_into_the_run() {
        let mut t = Timer::new();
        let [first, second] = USUAL_AFTER_MS;
        assert!(!t.usual(first - 1) && t.usual(first));
        run(&mut t);
        assert!(!t.usual(second - 1) && t.usual(second));
        run(&mut t);
        assert!(!t.usual(u64::MAX), "no more in this run");
        // One that ended before its lists were ready is made up for.
        let mut t = Timer::new();
        assert!(t.usual(first));
        assert_eq!(t.cut(), Step::Drop);
        assert!(t.usual(first + 1_000));
        // A slow stretch does not wait for one that has timed nothing.
        assert!(t.slow(200_000));
        assert_eq!(run(&mut t), (FRAMES, Some(FRAMES)));
        assert!(t.usual(first + 90_000));
        run(&mut t);
        assert!(!t.usual(first + 100_000));
    }

    #[test]
    fn frames_are_timed_once_every_list_has_its_heap() {
        let mut t = Timer::new();
        assert!(t.usual(USUAL_AFTER_MS[0]));
        for i in 0..100 {
            assert_eq!(t.frame(true), Step::Nothing, "{i}: a list went without");
        }
        assert_eq!(t.frame(false), Step::Mark);
        // The first frames say nothing of it, and lists without end do not
        // hold it up for ever.
        let mut t = Timer::new();
        assert!(t.slow(0));
        assert_eq!(
            (0..=READY_LEAST)
                .map(|_| t.frame(false))
                .position(|s| s == Step::Mark),
            Some(READY_LEAST as usize)
        );
        let mut t = Timer::new();
        assert!(t.slow(0));
        assert_eq!(
            (0..=READY_MOST)
                .map(|_| t.frame(true))
                .position(|s| s == Step::Mark),
            Some(READY_MOST as usize)
        );
    }

    #[test]
    fn a_stretch_that_ends_early_is_said_by_the_frames_it_had() {
        let ready = |t: &mut Timer| while t.frame(false) != Step::Mark {};
        let mut t = Timer::new();
        assert!(t.slow(0));
        ready(&mut t);
        for _ in 0..20 {
            assert_eq!(t.frame(false), Step::Nothing);
        }
        assert_eq!(t.cut(), Step::Unmark);
        assert_eq!(t.cut(), Step::Nothing, "cut once");
        assert_eq!(
            (0..LANDING).map(|_| t.frame(false)).last(),
            Some(Step::Say(20))
        );
        // Too few to say anything of.
        assert!(t.slow(APART_MS));
        ready(&mut t);
        t.frame(false);
        t.cut();
        assert!((0..LANDING).all(|_| t.frame(false) == Step::Nothing) && t.stage == Stage::None);
    }

    /// A stretch of the world at 15 fps, the card the wait of it all.
    fn stretch(at_ms: u64) -> Slow {
        use larp_core::hitches::{COUNTERS, Counter, Record};
        let mut delta = [0; COUNTERS];
        delta[Counter::GpuWaitUs as usize] = 60_000;
        delta[Counter::Draws as usize] = 9_000;
        let mean = Record {
            at_ms,
            us: 66_667,
            before_us: 0,
            median_us: 0,
            draws_before: 9_000,
            delta,
            gauges: Default::default(),
            seen: Default::default(),
        };
        Slow {
            from_ms: at_ms - 3_000,
            frames: 45,
            mean,
        }
    }

    #[test]
    fn only_a_stretch_the_card_holds_is_worth_it() {
        use larp_core::hitches::Counter;
        let mut s = stretch(10_000);
        assert!(worth(&s));
        s.mean.delta[Counter::GpuWaitUs as usize] = 0;
        s.mean.delta[Counter::SubmitUs as usize] = 60_000;
        assert!(!worth(&s), "the processor's");
    }

    /// The whole way, without `LARP_CARD_TIMES`: a slow stretch gives lists
    /// their heaps and then turns the marks on, lists land theirs, one the
    /// end cuts lands nothing, what is said is of the lists between, and the
    /// heaps are let go. Then the same of usual play.
    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_sample_is_taken_on_the_card_and_leaves_nothing_behind() {
        use crate::cardzones::owner_landed_tests::Bench;
        const BEFORE: &str = "test: before the stretch";
        const WORK: &str = "test: the stretch's work";
        const CUT: &str = "test: cut by the stretch's end";
        const AFTER: &str = "test: after the stretch";
        if word() & (ASKED | NEVER) != 0 {
            eprintln!("skipped: LARP_CARD_TIMES is set, so no sample is taken");
            return;
        }
        assert!(!on());
        let host = crate::host::host().expect("a D3D12 device");
        let bench = Bench::new(host);
        let mut marks = OwnerLanded::default();
        let mut runs = 0;
        let mut list = |marks: &mut OwnerLanded, name, inside: &dyn Fn()| {
            runs += 1;
            bench.open();
            marks.begin(&bench.list, name);
            bench.copies();
            inside();
            marks.close(host, &bench.list);
            bench.run(runs);
            marks.landed();
        };
        let has_heap = |marks: &OwnerLanded| marks.zones.marks().stamps.is_some();
        // The lists taken into use before the marks begin, each with a frame.
        let ready = |list: &mut dyn FnMut(&mut OwnerLanded, &'static str, &dyn Fn()),
                     marks: &mut OwnerLanded| {
            assert!(!on(), "nothing is timed while lists are made ready");
            for _ in 0..=READY_LEAST {
                list(marks, BEFORE, &|| ());
                crate::cardzones::frame();
            }
            assert!(on() && !times());
        };
        list(&mut marks, BEFORE, &|| ());
        act(None, None);
        assert!(
            !on() && !may_hold() && !has_heap(&marks),
            "no sample, no marks"
        );

        act(Some(stretch(10_000)), None);
        ready(&mut list, &mut marks);
        assert!(has_heap(&marks), "made ahead of the first timed frame");
        for _ in 0..LEAST {
            list(&mut marks, WORK, &|| ());
            crate::cardzones::frame();
        }
        list(&mut marks, CUT, &|| act(None, None));
        assert!(!on(), "the stretch ended");
        list(&mut marks, AFTER, &|| ());
        assert!(!has_heap(&marks), "let go");
        let step = (0..LANDING).map(|_| timer().frame(false)).last();
        assert_eq!(step, Some(Step::Say(LEAST)));
        let said = lines(LEAST);
        eprintln!("{}", said.join("\n"));
        assert!(said[0].starts_with("the card's time by what ran in a slow stretch (from 7 s, 15.0 fps), per frame over 10 frames: "));
        let work = said[0]
            .split(WORK)
            .nth(1)
            .expect("its work is said")
            .trim_start();
        assert!(
            work.split(' ').next().unwrap().parse::<f64>().unwrap() > 0.0,
            "{work}"
        );
        assert!(work.contains("(1.0, "), "once a frame: {work}");
        for name in [BEFORE, CUT, AFTER] {
            assert!(!said[0].contains(name), "{name}");
        }
        assert!(
            said.last()
                .unwrap()
                .starts_with("timing it: 1 lists made their timestamps"),
            "{said:?}"
        );

        // The usual: its 60 frames, all by the frames presented.
        let usual = Usual {
            at_ms: 200_000,
            us: 20_000,
            played_ms: USUAL_AFTER_MS[0],
        };
        act(None, Some(usual));
        ready(&mut list, &mut marks);
        for _ in 0..FRAMES - 1 {
            list(&mut marks, WORK, &|| ());
            crate::cardzones::frame();
            act(None, Some(usual));
            assert!(on());
        }
        list(&mut marks, WORK, &|| ());
        crate::cardzones::frame();
        assert!(!on());
        let step = (0..LANDING).map(|_| timer().frame(false)).last();
        assert_eq!(step, Some(Step::Say(FRAMES)));
        let said = lines(FRAMES);
        assert!(said[0].starts_with("the card's time by what ran in usual play (from 200 s, 50.0 fps), per frame over 60 frames: "));
        assert!(
            said[0].contains(WORK) && !said[0].contains(BEFORE),
            "{said:?}"
        );
    }
}
