//! A slow stretch times itself.
//!
//! The run's slow stretches (`larp_core::hitches::slow`) say that the card
//! was the wait, and not what it ran: that took another run with
//! `LARP_CARD_TIMES`, played to the same place. So where the world is held
//! under 25 fps with the card as the wait, the lists of the next
//! [`FRAMES`] frames take the timestamps they take with the switch on, their
//! time is summed by what ran ([`super::sum`]), and one line says it
//! ([`report`]). Then the lists take none again.
//!
//! **What it costs.** Off, nothing beyond the one word every mark looks at
//! anyway ([`super::WORD`]), and once a second a look at whether a stretch is
//! under way. On, a timestamp wherever a list's work becomes another kind,
//! and at a list's first mark its heap and read-back buffer, which the list
//! keeps for the next time. The line says how many lists made theirs and how
//! long that took. At most [`MOST`] times a run, [`APART_MS`] apart.
//!
//! `LARP_CARD_TIMES=0` keeps it off; with `=1` the whole run is timed and
//! this has nothing to add.

use super::*;
use larp_core::hitches::{Cause, Slow, classify};

/// The frames whose lists are timed.
const FRAMES: u32 = 60;
/// The frames after them, for lists on their way to land.
const LANDING: u32 = 4;
/// A stretch that ended before this many frames were timed is not said.
const LEAST: u32 = 10;
/// The stretches timed a run.
const MOST: u32 = 4;
/// From the start of one to the start of the next (ms of the run).
const APART_MS: u64 = 60_000;
/// The marks a list takes: with the close's and one more, its timestamps
/// twice fill 64 KB, the least a buffer of its own takes.
pub(super) const MARKS_LEAST: usize = 2045;

/// Whether `s` is one the card's time would explain.
fn worth(s: &Slow) -> bool {
    classify(&s.mean).cause == Cause::GpuWait
}

/// What a frame presented asks for.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    /// The lists take no more marks from here on.
    Unmark,
    /// Those that took some have landed: say this many frames' time.
    Say(u32),
}

/// The stretch being timed, and those before it.
struct Timer {
    /// Frames still to be timed, and those timed.
    left: u32,
    timed: u32,
    /// Frames still to wait for what is on its way.
    landing: u32,
    taken: u32,
    /// The run's time from which the next may start (ms).
    next_ms: u64,
}

impl Timer {
    const fn new() -> Timer {
        Timer {
            left: 0,
            timed: 0,
            landing: 0,
            taken: 0,
            next_ms: 0,
        }
    }

    /// Whether one is under way.
    fn busy(&self) -> bool {
        self.left > 0 || self.landing > 0
    }

    /// Starts one at `now_ms` of the run, if one may.
    fn start(&mut self, now_ms: u64) -> bool {
        if self.busy() || self.taken == MOST || now_ms < self.next_ms {
            return false;
        }
        *self = Timer {
            left: FRAMES,
            timed: 0,
            landing: 0,
            taken: self.taken + 1,
            next_ms: now_ms + APART_MS,
        };
        true
    }

    /// The stretch is over: no more of its frames.
    fn cut(&mut self) -> Step {
        if self.left == 0 {
            return Step::Nothing;
        }
        (self.left, self.landing) = (0, LANDING);
        Step::Unmark
    }

    /// At each frame presented.
    fn frame(&mut self) -> Step {
        if self.left > 0 {
            self.timed += 1;
            if self.left == 1 {
                return self.cut();
            }
            self.left -= 1;
        } else if self.landing > 0 {
            self.landing -= 1;
            if self.landing == 0 && self.timed >= LEAST {
                return Step::Say(self.timed);
            }
        }
        Step::Nothing
    }
}

static TIMER: Mutex<Timer> = Mutex::new(Timer::new());
/// The stretch being timed: its start (ms of the run) and its mean frame
/// then (us).
static OF: Mutex<(u64, u32)> = Mutex::new((0, 0));
/// The lists that made their timestamps since the last line, and how long
/// that took (us).
static MADE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn timer() -> std::sync::MutexGuard<'static, Timer> {
    TIMER.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn stamps_made(took: std::time::Duration) {
    MADE[0].fetch_add(1, Ordering::Relaxed);
    MADE[1].fetch_add(took.as_micros() as u64, Ordering::Relaxed);
}

/// Once a second, on the thread that presents: starts timing a stretch the
/// card holds slow, and stops where it ended.
pub(crate) fn look() {
    if larp_tracy::ON || word() & (ASKED | NEVER) != 0 {
        return;
    }
    act(larp_core::hitches::slow_now());
}

/// [`look`] with the stretch under way, if there is one.
fn act(now: Option<Slow>) {
    let Some(s) = now.filter(worth) else {
        let step = timer().cut();
        take(step);
        return;
    };
    if timer().start(s.mean.at_ms) {
        *OF.lock().unwrap_or_else(|e| e.into_inner()) = (s.from_ms, s.mean.us);
        // What landed late last time, and what other lists made meanwhile.
        for queue in 0..2 {
            take_sums(queue);
        }
        FULL.store(0, Ordering::Relaxed);
        MADE.iter().for_each(|n| n.store(0, Ordering::Relaxed));
        WORD.fetch_or(SLOW | LEFT, Ordering::Relaxed);
    }
}

/// At each frame presented, once a stretch was timed.
pub(super) fn frame() {
    let step = timer().frame();
    take(step);
}

fn take(step: Step) {
    match step {
        Step::Nothing => {}
        Step::Unmark => {
            WORD.fetch_and(!SLOW, Ordering::Relaxed);
        }
        Step::Say(frames) => lines(frames)
            .iter()
            .for_each(|line| tracing::info!("{line}")),
    }
}

/// The card's time over `frames` of the stretch, by what ran, as
/// [`super::report`] says it of a whole run, and what the timing cost. (The
/// time between lists is not told: it takes a reading of the queue's clock
/// at every submission.)
fn lines(frames: u32) -> Vec<String> {
    let (from_ms, us) = *OF.lock().unwrap_or_else(|e| e.into_inner());
    let per = f64::from(frames);
    let mut kinds = ByKind::default();
    for queue in 0..2 {
        if let (Some(sums), Some(hz)) = (take_sums(queue), clock_hz(queue)) {
            kinds.add(queue, sums, hz, per);
        }
    }
    let [made, took] = MADE.each_ref().map(|n| n.swap(0, Ordering::Relaxed));
    let mut lines = vec![format!(
        "the card's time by what ran in a slow stretch (from {} s, {:.1} fps), per frame over {frames} frames: {}",
        from_ms / 1000,
        1e6 / f64::from(us.max(1)),
        kinds.text(FULL.swap(0, Ordering::Relaxed) as f64 / per)
    )];
    if !kinds.phases.is_empty() {
        lines.push(format!(
            "the card's time by render phase in that stretch, as ms a frame (stretches a frame, the longest stretch \
             in ms): {}",
            kinds.phases()
        ));
    }
    lines.push(format!(
        "timing it: {made} lists made their timestamps, in {:.1} ms together",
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
        let (mut marked, mut marking) = (0, true);
        for _ in 0..1_000 {
            marked += u32::from(marking);
            match t.frame() {
                Step::Nothing => {}
                Step::Unmark => marking = false,
                Step::Say(n) => return (marked, Some(n)),
            }
            if !t.busy() {
                return (marked, None);
            }
        }
        panic!("it never ended");
    }

    #[test]
    fn a_stretch_is_timed_for_its_frames_and_said_once_they_landed() {
        let mut t = Timer::new();
        assert_eq!(t.frame(), Step::Nothing, "nothing under way");
        assert!(t.start(5_000));
        assert!(!t.start(5_000), "one at a time");
        assert_eq!(run(&mut t), (FRAMES, Some(FRAMES)));
        assert!(!t.busy());
        assert_eq!(t.frame(), Step::Nothing);
    }

    #[test]
    fn a_run_times_only_so_many_and_not_one_behind_the_other() {
        let mut t = Timer::new();
        for i in 0..u64::from(MOST) {
            let at = i * APART_MS;
            assert!(i == 0 || !t.start(at - 1), "{i}: a minute apart");
            assert!(t.start(at), "{i}");
            run(&mut t);
        }
        assert!(!t.start(u64::MAX / 2), "no more in this run");
    }

    #[test]
    fn a_stretch_that_ends_early_is_said_by_the_frames_it_had() {
        let mut t = Timer::new();
        assert!(t.start(0));
        for _ in 0..20 {
            assert_eq!(t.frame(), Step::Nothing);
        }
        assert_eq!(t.cut(), Step::Unmark);
        assert_eq!(t.cut(), Step::Nothing, "cut once");
        assert_eq!((0..LANDING).map(|_| t.frame()).last(), Some(Step::Say(20)));
        // Too few to say anything of.
        assert!(t.start(APART_MS));
        t.frame();
        t.cut();
        assert!((0..LANDING).all(|_| t.frame() == Step::Nothing) && !t.busy());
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

    /// The whole way, without `LARP_CARD_TIMES`: a slow stretch turns the
    /// marks on, lists land theirs, one the end cuts lands nothing, and what
    /// is said is of the lists between.
    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_slow_stretch_is_timed_on_the_card_and_then_nothing_is() {
        use crate::cardzones::owner_landed_tests::Bench;
        const BEFORE: &str = "test: before the stretch";
        const WORK: &str = "test: the stretch's work";
        const CUT: &str = "test: cut by the stretch's end";
        const AFTER: &str = "test: after the stretch";
        if word() & (ASKED | NEVER) != 0 {
            eprintln!("skipped: LARP_CARD_TIMES is set, so no stretch is timed by itself");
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
        list(&mut marks, BEFORE, &|| ());
        act(None);
        assert!(!on() && !may_hold(), "no stretch, no marks");

        act(Some(stretch(10_000)));
        assert!(on() && !times());
        for _ in 0..LEAST {
            list(&mut marks, WORK, &|| ());
            crate::cardzones::frame();
        }
        list(&mut marks, CUT, &|| act(None));
        assert!(!on(), "the stretch ended");
        list(&mut marks, AFTER, &|| ());
        let step = (0..LANDING).map(|_| timer().frame()).last();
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
        // Another minute's: the list takes its heap up again.
        act(Some(stretch(10_000 + APART_MS)));
        assert!(on());
        list(&mut marks, WORK, &|| ());
        act(None);
        assert!(lines(1)[0].contains(WORK));
    }
}
