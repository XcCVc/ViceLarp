//! When frame generation shows its pictures: the schedule [`crate::dlssfg`]'s pacer follows, as plain arithmetic on
//! times, so that it is tested here.
//!
//! The title's presents come at the pace of its frame-rate cap give or take a millisecond. Pictures timed from the
//! present each frame happens to have carry all of that into one gap, the one between the title's own picture and the
//! next frame's first: at 6x and 60 frames a second a gap of 1 or 5 ms among gaps of 2.8. [`Cadence`] times them from
//! when the present was expected instead: it follows the presents with a small share of each miss (a phase and a period,
//! as a locked loop does; the share finds itself: a cap's misses do not add up, free-running frames' do), and shows the
//! first picture late enough that the usual miss is over by then, at most half a step. What is still late is spread
//! over the frame's steps. The delay that costs is the usual miss, a millisecond at most ([`DELAY`]).
//!
//! Where the misses are large beside a step ([`STEADY`]) no schedule holds, and [`Cadence::plan`] gives none: the
//! pictures are then timed from each present, as `dlssfg::made_shift` says.

use std::time::{Duration, Instant};

/// The share of a step the presents may miss their time by (as a standard deviation) and still be scheduled.
const STEADY: f64 = 0.2;
/// The share of a miss the phase first follows, and its bounds.
const GAIN: f64 = 0.25;
const GAINS: std::ops::RangeInclusive<f64> = 0.08..=0.7;
/// A miss past this share of the frame's time, within these seconds, is a hitch or another rate: followed at once.
const MISS: f64 = 0.25;
const MISSES: (f64, f64) = (0.001, 0.006);
/// The most the pictures are shown later than they are made, in seconds, to be over the usual miss by then.
const DELAY: f64 = 0.001;
/// How much shorter or longer than the frame's even step a step may be to make up for a miss.
const STEPS: (f64, f64) = (0.7, 1.15);

/// A time of `at` and `by` seconds, which may be negative.
fn moved(at: Instant, by: f64) -> Instant {
    let far = Duration::from_secs_f64(by.abs());
    if by >= 0.0 { at + far } else { at.checked_sub(far).unwrap_or(at) }
}

/// Seconds from `from` to `to`, negative where `to` is earlier.
fn seconds(from: Instant, to: Instant) -> f64 {
    if to >= from { (to - from).as_secs_f64() } else { -(from - to).as_secs_f64() }
}

/// The title's presents as a steady beat.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cadence {
    /// The last present, and when it was due by the beat.
    beat: Option<(Instant, Instant)>,
    /// The time between presents, in seconds; none before the second.
    period: Option<f64>,
    gain: f64,
    /// The last miss, the mean of their squares, and how far from the beat the presents come on average.
    miss: f64,
    squares: f64,
    off: f64,
    /// How long after its present a frame's first generated picture is made, on average.
    made: Option<f64>,
}

/// When one frame's pictures are shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plan {
    /// The first generated picture's time.
    pub first: Instant,
    /// From each picture to the next; the title's own is the last.
    pub step: Duration,
    /// The first picture is waited for until then where the card has not made it by its time; it is shown then
    /// whether made or not (behind the card's work, as all pictures are).
    pub until: Instant,
    /// When the next frame's first picture is due, and the latest the title's own should be shown: clear of the next
    /// present, which lets go of it.
    next: Instant,
    last: Instant,
    even: f64,
    each: u32,
}

impl Plan {
    /// The step that carries the pictures from `first` to the next frame's evenly.
    fn stepped(first: Instant, next: Instant, last: Instant, even: f64, each: u32) -> Duration {
        let to_next = seconds(first, next) / f64::from(each + 1);
        let to_last = seconds(first, last) / f64::from(each);
        Duration::from_secs_f64(to_next.min(to_last).clamp(even * STEPS.0, even * STEPS.1))
    }

    /// The plan where the first picture was only made at `now`: shown then, the rest spread over what is left.
    pub(crate) fn from(self, now: Instant) -> Plan {
        if now <= self.first {
            return self;
        }
        Plan { first: now, step: Self::stepped(now, self.next, self.last, self.even, self.each), ..self }
    }
}

impl Cadence {
    /// The title presented at `now`; `interval` is its usual frame time (`dlssfg::next_interval`), which a hitch does
    /// not change.
    pub(crate) fn arrived(&mut self, now: Instant, interval: Duration) {
        let Some((last, due)) = self.beat else {
            *self = Cadence { beat: Some((now, now)), gain: GAIN, off: 0.0003, squares: 1e-7, made: self.made, ..Default::default() };
            return;
        };
        let Some(period) = self.period else {
            self.period = Some(seconds(last, now).clamp(0.004, 0.16));
            self.beat = Some((now, now));
            return;
        };
        let expected = moved(due, period);
        let miss = seconds(expected, now);
        if miss.abs() > (period * MISS).clamp(MISSES.0, MISSES.1) {
            self.period = Some(interval.as_secs_f64());
            self.beat = Some((now, now));
            self.miss = 0.0;
            self.gain = GAIN;
            return;
        }
        self.squares += (miss * miss - self.squares) / 16.0;
        // Misses one way in a row: the beat follows too little; to and fro: too much.
        let turn = (0.06 * miss * self.miss / self.squares.max(1e-9)).clamp(-0.2, 0.2);
        self.gain = (self.gain * turn.exp()).clamp(*GAINS.start(), *GAINS.end());
        self.miss = miss;
        let beat = moved(expected, self.gain * miss);
        self.period = Some(period + self.gain * self.gain / 3.0 * miss);
        self.off += (seconds(beat, now).abs() - self.off) / 16.0;
        self.beat = Some((now, beat));
    }

    /// The first generated picture was made `after` its frame's present, or (`done` false) not made by then.
    pub(crate) fn made(&mut self, after: Duration, done: bool) {
        // (Not made by the time it was waited for: later than that by an unknown time.)
        let after = after.as_secs_f64() * if done { 1.0 } else { 2.0 };
        let mean = self.made.unwrap_or(after);
        self.made = Some(mean + (after.min(0.05) - mean) / 8.0);
    }

    /// The schedule of the frame presented last, `each` pictures generated to it; none where the presents are too
    /// uneven for one, or not known yet.
    pub(crate) fn plan(&self, each: u32) -> Option<Plan> {
        let ((present, beat), period, made) = (self.beat?, self.period?, self.made?);
        let even = period / f64::from(each + 1);
        let scatter = self.squares.sqrt();
        if each == 0 || scatter > STEADY * even {
            return None;
        }
        let delay = (made + self.off.min(DELAY)).min(even / 2.0);
        let first = moved(beat, delay).max(present).min(moved(present, even * 0.75));
        // The card makes it behind a frame or more of work: every picture then waits as long behind that, and waiting
        // for the first would only bring it closer to the next.
        let deep = made > even / 2.0;
        let until = if deep { first } else { first.max(moved(present, even / 2.0)) };
        let (next, last) = (moved(beat, period + delay), moved(beat, period - (1.5 * scatter).min(even)));
        Some(Plan { first, step: Plan::stepped(first, next, last, even, each), until, next, last, even, each })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Even numbers from 0 to 1, the same each run.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as f64 / (1u64 << 31) as f64
        }
        /// About a bell of this standard deviation.
        fn bell(&mut self, wide: f64) -> f64 {
            ((0..12).map(|_| self.roll()).sum::<f64>() - 6.0) * wide
        }
    }

    /// How the title's presents miss the pace of its cap.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Kind {
        /// Each by its own, on the frame clock's grid.
        Capped,
        /// Each frame takes a little more or less, and the next starts from there.
        Free,
    }

    /// The presents' times in seconds, `wide` ms of unevenness; every `hitch`th frame (0: none) takes 80 ms more.
    fn presents(fps: f64, wide: f64, kind: Kind, hitch: usize, dice: &mut Dice) -> Vec<f64> {
        let (period, mut at, mut late) = (1.0 / fps, 1.0, 0.0);
        (0..1500)
            .map(|n| {
                if hitch != 0 && n % hitch == hitch - 1 {
                    late += if kind == Kind::Capped { (0.08 / period).ceil() * period } else { 0.08 };
                }
                match kind {
                    Kind::Capped => 1.0 + n as f64 * period + late + dice.bell(wide / 1e3),
                    Kind::Free => {
                        at += (period + dice.bell(wide / 1e3)).max(period * 0.3);
                        at + late
                    }
                }
            })
            .collect()
    }

    #[derive(Debug, Clone, Copy)]
    struct Spacing {
        mean: f64,
        deviation: f64,
        worst: f64,
        /// Of the title's own pictures, those let go because the next frame came first.
        let_go: f64,
        /// From the present to the first picture, beyond when it was made.
        delay: f64,
    }

    /// The gaps between the pictures shown for these presents at `each`, the first generated one made `made` ms after
    /// its present (0.4 of deviation); as scheduled here, or (`shipped`) as before it: timed from each present, moved
    /// by the making's time, at most half a step.
    fn shown(presents: &[f64], each: u32, made: f64, shipped: bool, dice: &mut Dice) -> Spacing {
        let zero = Instant::now();
        let mut cadence = Cadence::default();
        let (mut interval, mut recent) = (Duration::from_micros(33_333), None);
        let (mut times, mut let_go, mut delay) = (Vec::<(f64, bool)>::new(), 0, 0.0);
        for (n, &at) in presents.iter().enumerate() {
            while times.last().is_some_and(|&(t, _)| t > at) {
                let_go += usize::from(times.pop().is_some_and(|(_, own)| own));
            }
            let present = moved(zero, at);
            if n > 0 {
                let step = Duration::from_secs_f64(at - presents[n - 1]);
                interval = crate::dlssfg::next_interval(interval, &mut recent, step);
            }
            cadence.arrived(present, interval);
            let took = (made + dice.bell(0.4)).max(0.3) / 1e3;
            let step = interval / (each + 1);
            let plan = cadence.plan(each).filter(|_| !shipped);
            let (first, step) = match plan {
                Some(plan) => {
                    let ready = moved(present, took).min(plan.until);
                    cadence.made(ready - present, seconds(present, ready) >= took - 1e-9);
                    let plan = plan.from(ready);
                    (plan.first, plan.step)
                }
                None => {
                    let shift = crate::dlssfg::made_shift(Duration::from_secs_f64(took), step);
                    cadence.made(shift, shift.as_secs_f64() >= took - 1e-9);
                    (present + shift, step)
                }
            };
            delay += seconds(present, first) - took.min(step.as_secs_f64() / 2.0);
            times.extend((0..=each).map(|k| (seconds(zero, first + step * k), k == each)));
        }
        let gaps: Vec<f64> = times[20..].windows(2).map(|w| (w[1].0 - w[0].0) * 1e3).collect();
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        Spacing {
            mean,
            deviation: (gaps.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / gaps.len() as f64).sqrt(),
            worst: gaps.iter().fold(0.0, |a, g| a.max((g - mean).abs())),
            let_go: let_go as f64 / presents.len() as f64,
            delay: delay * 1e3 / presents.len() as f64,
        }
    }

    /// The schedule against the rule before it, at every multiplier.
    #[test]
    fn pictures_are_shown_as_evenly_as_before_or_more_at_every_rate() {
        println!("base  x  uneven      made | gap mean  deviation, worst, let go: before -> now | added delay (ms)");
        for (kind, wide) in [(Kind::Capped, 0.3), (Kind::Capped, 0.8), (Kind::Capped, 2.0), (Kind::Free, 0.3), (Kind::Free, 1.0)] {
            for fps in [30.0, 40.0, 60.0, 80.0, 90.0] {
                for each in 1..=5 {
                    for made in [2.0, 14.0] {
                        let times = presents(fps, wide, kind, 0, &mut Dice(7));
                        let [was, now] = [true, false].map(|shipped| shown(&times, each, made, shipped, &mut Dice(11)));
                        println!(
                            "{fps:4} {}x  {kind:?} {wide} {made:4} | {:5.2}  {:.2} {:5.2} {:.3} -> {:.2} {:5.2} {:.3} | {:.2} -> {:.2}",
                            each + 1, now.mean, was.deviation, was.worst, was.let_go, now.deviation, now.worst, now.let_go, was.delay, now.delay
                        );
                        let what = format!("{fps} fps {}x {kind:?} {wide} ms, made after {made} ms: {was:?} -> {now:?}", each + 1);
                        assert!(now.deviation <= was.deviation * 1.05 + 0.02, "{what}");
                        assert!(now.let_go <= was.let_go + 0.005, "{what}");
                        assert!(now.worst <= was.worst + 0.5, "{what}");
                        assert!(now.delay <= was.delay + 1.25, "{what}");
                        // At a cap, on what a 165 Hz screen can show: half as uneven at most.
                        if kind == Kind::Capped && wide < 1.0 && now.mean > 6.0 {
                            assert!(now.deviation < was.deviation * 0.5, "{what}");
                        }
                    }
                }
            }
        }
    }

    /// A hitch costs its own gap: the frames after it are as even as before it.
    #[test]
    fn after_a_hitch_the_pictures_are_even_again_at_once() {
        for each in 1..=5 {
            for kind in [Kind::Capped, Kind::Free] {
                let times = presents(60.0, 0.3, kind, 100, &mut Dice(3));
                let [was, now] = [true, false].map(|shipped| shown(&times, each, 2.0, shipped, &mut Dice(4)));
                assert!(now.deviation <= was.deviation * 1.01, "{}x {kind:?}: {was:?} -> {now:?}", each + 1);
                assert!(now.worst <= was.worst + 1.0, "{}x {kind:?}: {was:?} -> {now:?}", each + 1);
                assert!(now.let_go <= was.let_go + 0.01, "{}x {kind:?}: {was:?} -> {now:?}", each + 1);
            }
        }
    }

    /// On an even beat every picture is a whole step from the one before, at every multiplier, the title's own among
    /// them, and that one is shown before the next present.
    #[test]
    fn on_an_even_beat_all_steps_are_the_same() {
        let zero = Instant::now();
        let period = Duration::from_micros(16_667);
        for each in 1..=5u32 {
            for took in [1u64, 2, 9, 20].map(Duration::from_millis) {
                let mut cadence = Cadence::default();
                let mut plans = Vec::new();
                for n in 0..120u32 {
                    cadence.arrived(zero + period * n, period);
                    if let Some(plan) = cadence.plan(each) {
                        let ready = (zero + period * n + took).min(plan.until);
                        cadence.made(ready - (zero + period * n), ready < plan.until || ready == zero + period * n + took);
                        plans.push((zero + period * n, plan.from(ready)));
                    } else {
                        cadence.made(took, true);
                    }
                }
                let even = period / (each + 1);
                for w in plans[60..].windows(2) {
                    let ((present, plan), (after, next)) = (w[0], w[1]);
                    let own = plan.first + plan.step * each;
                    assert!(own < after, "{}x made after {took:?}: the title's own past the next present", each + 1);
                    assert!(plan.first >= present);
                    for gap in [plan.step, next.first - own] {
                        let off = seconds(zero + even, zero + gap).abs();
                        assert!(off < 60e-6, "{}x made after {took:?}: {gap:?} beside {even:?}", each + 1);
                    }
                }
            }
        }
    }

    /// Another rate is followed within a few frames, up and down, and no schedule is made of one present or of
    /// presents with no beat at all.
    #[test]
    fn another_rate_is_followed_and_no_beat_makes_no_plan() {
        let zero = Instant::now();
        let mut cadence = Cadence::default();
        cadence.made(Duration::from_millis(2), true);
        assert_eq!(cadence.plan(1), None);
        cadence.arrived(zero, Duration::from_millis(33));
        assert_eq!(cadence.plan(1), None, "one present is no beat");
        let mut at = zero;
        for (ms, frames) in [(25.0, 40), (12.5, 8), (33.3, 8)] {
            for _ in 0..frames {
                at += Duration::from_secs_f64(ms / 1e3);
                cadence.arrived(at, Duration::from_secs_f64(ms / 1e3));
            }
            let period = cadence.period.unwrap() * 1e3;
            assert!((period - ms).abs() < 0.2, "{period} at {ms} ms");
        }
        let mut dice = Dice(5);
        for _ in 0..60 {
            at += Duration::from_secs_f64(0.016 + dice.bell(0.004).clamp(-0.01, 0.01));
            cadence.arrived(at, Duration::from_millis(16));
        }
        assert_eq!(cadence.plan(5), None, "6x steps of 2.8 ms under 4 ms of unevenness");
    }
}
