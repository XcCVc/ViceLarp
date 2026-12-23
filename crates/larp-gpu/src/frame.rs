//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
//!
//! A cap above 60 a second or no cap at all (`LARP_FRAME_RATE`, parsed by
//! `larp_core::pacing` as the settings and the display modes parse it, else
//! the settings' `frame_rate`) puts our interval in place of the title's
//! 60 Hz one: no cap is a zero interval, so every wait ends at once and the
//! run is limited by the frame's work, not by a tick. Longer intervals the
//! title asks for (a 30 Hz sequence) are kept. Otherwise the title's own
//! interval paces as before.
//!
//! While the game's window is not the one in front (alt-tabbed), frames
//! begin at most 30 times a second ([`set_background`]), and those frames,
//! with the few after it comes back, are left out of the run's figures
//! ([`frame_counts`]). `LARP_BACKGROUND_FPS=0` keeps the full rate in the
//! back: the way back while this soaks, to be removed after.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use larp_core::pacing::Rate;

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// When the last blocking wait before a present ended, for even pacing
/// ([`even_pacing`]).
static LAST_PRESENT: Mutex<Option<Instant>> = Mutex::new(None);

/// `LARP_EVEN_PACING=1`: frames are presented at least one interval apart,
/// never sooner to catch up (see [`wait`]). Off unless set. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_EVEN_PACING");
        if on {
            tracing::info!("frame pacing: even (a frame is presented at least one interval after the last, never sooner to catch up)");
        }
        on
    })
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    REQUESTED_US.store(u64::try_from(interval.as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
    let selected = selected_interval(interval, asked_rate());
    tracing::info!(?interval, ?selected, "frame interval: requested and selected");
    start_clock(selected);
    S_OK
}

/// The interval the title last asked for, in microseconds (0: none yet).
static REQUESTED_US: AtomicU64 = AtomicU64::new(0);
/// No frame-rate cap from the settings applied yet ([`SETTING_RATE`]).
const NO_SETTING: u32 = u32::MAX;
/// The frame-rate cap of the title's settings as last applied (the F10
/// menu's or `settings.ini`'s `frame_rate`; 0 is no cap), [`NO_SETTING`]
/// before any.
static SETTING_RATE: AtomicU32 = AtomicU32::new(NO_SETTING);

/// The cap asked for: `LARP_FRAME_RATE` when set and well formed (it fixes
/// the setting), else the settings' `frame_rate`.
pub(crate) fn asked_rate() -> Option<Rate> {
    larp_core::pacing::asked_rate().or_else(|| match SETTING_RATE.load(Ordering::Relaxed) {
        NO_SETTING => None,
        rate => larp_core::pacing::parse_rate(&rate.to_string()),
    })
}

/// Our interval in place of the title's 60 Hz one, if the cap asked for
/// needs one: a rate above 60 a second, or zero for no cap.
fn faster_interval(asked: Option<Rate>) -> Option<Duration> {
    match asked? {
        Rate::Uncut => Some(Duration::ZERO),
        Rate::Fps(fps) if fps > 60 => Some(Rate::Fps(fps).interval()),
        Rate::Fps(_) => None,
    }
}

/// The title's frame-rate cap now, in frames a second, for AMD Anti-Lag 2's
/// limiter (`crate::antilag`): the cap [`asked_rate`] gives (`LARP_FRAME_RATE`
/// folded in), 0 when uncapped or before the settings apply, as the SDK's
/// `maxFPS` 0 turns the limiter off. The most the title aims for, not the
/// rate a frame happened to take.
pub fn target_fps() -> u32 {
    target_fps_of(asked_rate())
}

/// The frame-rate cap as a benchmark's result names it: a number of frames a
/// second, or `uncapped`; with none asked for, the title's own interval as a
/// rate (`None` before it asked for one).
pub(crate) fn cap_words() -> Option<String> {
    match asked_rate() {
        Some(Rate::Fps(fps)) => Some(fps.to_string()),
        Some(Rate::Uncut) => Some("uncapped".to_string()),
        None => match REQUESTED_US.load(Ordering::Relaxed) {
            0 => None,
            us => Some(((1_000_000 + us / 2) / us).to_string()),
        },
    }
}

fn target_fps_of(asked: Option<Rate>) -> u32 {
    match asked {
        Some(Rate::Fps(fps)) => fps,
        Some(Rate::Uncut) | None => 0,
    }
}

/// The clock's interval for a requested one. The title still requests a
/// 60 Hz device clock with a higher setting; requests for longer intervals,
/// such as a 30 Hz sequence, are kept.
fn selected_interval(interval: Duration, asked: Option<Rate>) -> Duration {
    faster_interval(asked)
        .filter(|_| interval <= SIXTIETH)
        .map_or(interval, |faster| interval.min(faster))
}

/// The clock runs at `interval` from now (at most [`BACKGROUND_FPS`] a
/// second while the window is in the back), after the last tick handed out.
fn start_clock(interval: Duration) {
    let interval = capped(interval, BACKGROUND.load(Ordering::Relaxed));
    let first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    *clock() = Some(Clock { start: Instant::now(), interval, first });
}

/// Frames a second at most while the game's window is not the one in front.
pub const BACKGROUND_FPS: u32 = 30;
/// The game's window is not the one in front ([`set_background`]).
static BACKGROUND: AtomicBool = AtomicBool::new(false);
/// Presents still to leave out of the run's figures after the window came
/// back to the front: frames begun on the slower clock.
static SKIP: AtomicU32 = AtomicU32::new(0);
/// Presents left out after the window comes back: the one in flight, and
/// one the title may have begun ahead.
const SKIP_AFTER_BACK: u32 = 3;

/// `interval`, no shorter than a [`BACKGROUND_FPS`]th of a second in the back
/// (no cap, a zero interval, included). A longer one the title asks for is kept.
fn capped(interval: Duration, background: bool) -> Duration {
    if background { interval.max(Rate::Fps(BACKGROUND_FPS).interval()) } else { interval }
}

/// `LARP_BACKGROUND_FPS` other than `0`, or unset: the cap in the back is on.
fn cap_from(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn background_cap() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = cap_from(std::env::var("LARP_BACKGROUND_FPS").ok().as_deref());
        tracing::info!(
            on,
            fps = BACKGROUND_FPS,
            "frame pacing: a cap while the window is in the back (LARP_BACKGROUND_FPS=0 turns it off)"
        );
        on
    })
}

/// The game's window went to the back (`true`, alt-tabbed) or came to the
/// front: the clock is set again, capped in the back, and the run's figures
/// stop or start counting (`larp_core::frametimes::background`).
pub fn set_background(background: bool) {
    if !background_cap() || BACKGROUND.swap(background, Ordering::Relaxed) == background {
        return;
    }
    SKIP.store(SKIP_AFTER_BACK, Ordering::Relaxed);
    larp_core::frametimes::background(background);
    let requested = REQUESTED_US.load(Ordering::Relaxed);
    if requested == 0 {
        return; // set_interval has not run yet; it reads the flag then.
    }
    let selected = selected_interval(Duration::from_micros(requested), asked_rate());
    tracing::info!(background, ?selected, "frame interval: the window went to the {}", if background { "back" } else { "front" });
    start_clock(selected);
}

/// Whether the frame presented now counts in the run's figures (its frame
/// times, the frame-rate hold, the freeze log): not in the back, nor the
/// few after the window came to the front. Once per present.
pub fn frame_counts() -> bool {
    counts(BACKGROUND.load(Ordering::Relaxed), &SKIP)
}

fn counts(background: bool, skip: &AtomicU32) -> bool {
    !background && skip.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_err()
}

/// The title's settings applied a frame-rate cap of `rate` frames a second
/// (`frame_rate`, field 0x660; 0 is no cap). The title keeps asking for a
/// 60 Hz device clock whatever its cap, so a cap of 120 or 240, or none,
/// takes effect here: the clock is set again from the interval the title
/// asked for.
pub fn setting_rate(rate: u32) {
    if SETTING_RATE.swap(rate, Ordering::Relaxed) == rate {
        return;
    }
    let requested = REQUESTED_US.load(Ordering::Relaxed);
    if requested == 0 {
        return; // set_interval has not run yet; it reads the rate then.
    }
    let interval = Duration::from_micros(requested);
    let selected = selected_interval(interval, asked_rate());
    if clock_interval() != capped(selected, BACKGROUND.load(Ordering::Relaxed)) {
        tracing::info!(rate, ?interval, ?selected, "frame interval: the settings' frame-rate cap changed");
        start_clock(selected);
    }
}

/// The clock's interval now (a sixtieth before the title set one).
fn clock_interval() -> Duration {
    clock().as_ref().map_or(SIXTIETH, |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: SIXTIETH,
        first: 0,
    });
    if c.interval.is_zero() {
        // No wait: every wait ends at once, on a tick of its own.
        let tick = last(kind).load(Ordering::Relaxed) + 1;
        return (tick, Duration::ZERO, Duration::ZERO);
    }
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval;
    let interval_ns = interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval_ns + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval_ns;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
        interval,
    )
}
/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait, interval) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < interval {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    let even = even_applies(origin, even_pacing(), limit, clock_interval());
    if even {
        // Even pacing (`LARP_EVEN_PACING=1`): the wait before a present ends one interval
        // after the last one ended, or at once if it is late, but never sooner. On the grid a
        // late frame is followed by one presented on the next tick to catch up (presents 14 ms
        // apart after a 52 ms one at a 33 ms cap), which frame generation shows as a judder.
        // The origin keeps the grid: what is seen is when frames are presented.
        let presented = *LAST_PRESENT.lock().unwrap_or_else(|e| e.into_inner());
        wait = even_wait(presented, clock_interval(), Instant::now());
    } else if limit >= wait
        && tick > last(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    let fed = hold_feed_us(BACKGROUND.load(Ordering::Relaxed), wait.min(limit));
    if fed != 0 {
        larp_core::hold::feed::waited(fed);
    }
    let hr = if wait > limit {
        std::thread::sleep(limit);
        TIMEOUT
    } else {
        std::thread::sleep(wait);
        last(kind).fetch_max(tick, Ordering::Relaxed);
        if even {
            let mut presented = LAST_PRESENT.lock().unwrap_or_else(|e| e.into_inner());
            *presented = Some(even_mark(*presented, clock_interval(), Instant::now(), !wait.is_zero()));
        }
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::cardmem::pressure_tick(frame);
        crate::stall::start();
        crate::hitchfeed::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Whether even pacing ([`even_pacing`], `on`) times this wait instead of the
/// grid: the blocking wait before a present (`limit` at least the clock's
/// `interval`; the title's other wait in a frame is its origin poll).
fn even_applies(origin: bool, on: bool, limit: Duration, interval: Duration) -> bool {
    !origin && on && limit >= interval
}

/// How long an evenly paced wait sleeps: until one `interval` after the
/// `last` one ended, none when that has passed or there was none.
fn even_wait(last: Option<Instant>, interval: Duration, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |l| (l + interval).saturating_duration_since(now))
}

/// When an evenly paced wait that ended `now` counts as having ended: on the
/// even schedule when it `slept` to it (the sleep's few hundred microseconds
/// over do not add up), now when it came late and did not sleep. A frame a
/// little late counted as on time let the next quick one come that much
/// sooner (11 ms after a frame 1.5 ms late at an 80 cap).
fn even_mark(last: Option<Instant>, interval: Duration, now: Instant, slept: bool) -> Instant {
    let target = last.map_or(now, |l| l + interval);
    if slept && now.saturating_duration_since(target) < Duration::from_millis(2) { target } else { now }
}

/// What a wait that slept `slept` gives the frame-rate hold, in microseconds:
/// the clock time the title's submit thread spent waiting in its frame (its
/// origin poll and the wait before the present, where the spare time is
/// slept); none in the back (the time the cap there adds).
fn hold_feed_us(background: bool, slept: Duration) -> u64 {
    if background { 0 } else { u64::try_from(slept.as_micros()).unwrap_or(u64::MAX) }
}

/// Device method: no statistics are kept. The GDK reports unavailable records with S_FALSE.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_FALSE
}

/// The next frame, for a test that presents nothing.
#[cfg(test)]
pub(crate) fn next() {
    FRAME.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_back_caps_at_thirty_and_keeps_longer_intervals() {
        let thirtieth = Rate::Fps(BACKGROUND_FPS).interval();
        assert_eq!(capped(Duration::ZERO, true), thirtieth, "no cap");
        assert_eq!(capped(Rate::Fps(144).interval(), true), thirtieth);
        assert_eq!(capped(SIXTIETH, true), thirtieth);
        assert_eq!(capped(Duration::from_millis(50), true), Duration::from_millis(50), "a 20 Hz sequence");
        for front in [Duration::ZERO, Rate::Fps(144).interval(), SIXTIETH] {
            assert_eq!(capped(front, false), front);
        }
    }

    #[test]
    fn larp_background_fps_0_turns_the_cap_off() {
        assert!(cap_from(None));
        assert!(cap_from(Some("1")));
        assert!(cap_from(Some("")));
        assert!(!cap_from(Some("0")));
        assert!(!cap_from(Some(" 0 ")));
    }

    #[test]
    fn frames_in_the_back_and_just_after_are_not_counted() {
        let skip = AtomicU32::new(0);
        assert!(counts(false, &skip));
        // In the back: none, and the count after is not used up.
        skip.store(SKIP_AFTER_BACK, Ordering::Relaxed);
        assert!(!counts(true, &skip));
        assert!(!counts(true, &skip));
        assert_eq!(skip.load(Ordering::Relaxed), SKIP_AFTER_BACK);
        // Back in front: the first few are left out, then all count.
        for _ in 0..SKIP_AFTER_BACK {
            assert!(!counts(false, &skip));
        }
        assert!(counts(false, &skip));
        assert!(counts(false, &skip));
    }

    #[test]
    fn missing_frame_statistics_are_unavailable_and_leave_output_untouched() {
        let mut count = 1;
        let mut out = [0xa5; 64];
        let status = statistics(std::ptr::null(), 1, 0x11100, &mut count, out.as_mut_ptr());
        assert_eq!(status, S_FALSE);
        assert_eq!(count, 0);
        assert_eq!(out, [0xa5; 64]);
    }

    #[test]
    fn target_fps_is_the_cap_asked_for_and_zero_without_one() {
        assert_eq!(target_fps_of(Some(Rate::Fps(30))), 30);
        assert_eq!(target_fps_of(Some(Rate::Fps(144))), 144);
        // No cap, or none applied yet: the limiter is off.
        assert_eq!(target_fps_of(Some(Rate::Uncut)), 0);
        assert_eq!(target_fps_of(None), 0);
    }

    #[test]
    fn faster_caps_replace_the_sixty_hertz_interval_and_keep_longer_ones() {
        let sixtieth = Duration::from_micros(16_667);
        let thirtieth = Duration::from_micros(33_333);
        // Unset, 30, 40 or 60: the title's own interval.
        for asked in [None, Some(Rate::Fps(30)), Some(Rate::Fps(40)), Some(Rate::Fps(60))] {
            assert_eq!(selected_interval(sixtieth, asked), sixtieth, "{asked:?}");
        }
        // Above 60: ours in place of the title's 60 Hz one.
        assert_eq!(selected_interval(sixtieth, Some(Rate::Fps(120))), Duration::from_nanos(8_333_333));
        assert_eq!(selected_interval(sixtieth, Some(Rate::Fps(240))), Duration::from_nanos(4_166_666));
        // No cap: no wait at all.
        assert_eq!(selected_interval(sixtieth, Some(Rate::Uncut)), Duration::ZERO);
        // A 30 Hz sequence keeps its pace whatever the cap.
        assert_eq!(selected_interval(thirtieth, Some(Rate::Uncut)), thirtieth);
        assert_eq!(selected_interval(thirtieth, Some(Rate::Fps(144))), thirtieth);
    }

    /// Present times (ms) of frames whose work takes `works` ms each at a cap
    /// of `interval` ms, as the title runs them: the origin polled (no wait),
    /// the work, then the blocking wait before the present, on the grid with
    /// its catch-up ([`wait`], [`next_tick`]) or evenly paced.
    fn present_times(works: &[f64], interval: f64, even: bool) -> Vec<f64> {
        let base = Instant::now();
        let at = |ms: f64| base + Duration::from_secs_f64(ms / 1000.0);
        let iv = Duration::from_secs_f64(interval / 1000.0);
        let (mut now, mut last_tick, mut last_end, mut out) = (0.0f64, 0u64, None::<Instant>, vec![]);
        for work in works {
            now += work;
            let slept = if even_applies(false, even, Duration::from_secs(1), iv) {
                even_wait(last_end, iv, at(now)).as_secs_f64() * 1000.0
            } else {
                let mut tick = ((now / interval).floor() as u64 + 1).max(last_tick + 1);
                let mut wait = tick as f64 * interval - now;
                if tick > last_tick + 1 {
                    tick -= 1;
                    wait = 0.0;
                }
                last_tick = tick;
                wait
            };
            now += slept;
            last_end = Some(even_mark(last_end, iv, at(now), slept > 0.0));
            out.push(now);
        }
        out
    }

    fn gaps(times: &[f64]) -> Vec<f64> {
        times.windows(2).map(|w| w[1] - w[0]).collect()
    }

    #[test]
    fn even_pacing_spaces_the_presents_after_a_late_frame() {
        // A 52 ms frame at a 33 ms cap, then two quick ones.
        let grid = present_times(&[52.0, 10.0, 10.0], 33.333, false);
        for (got, want) in grid.iter().zip([52.0, 66.667, 100.0]) {
            assert!((got - want).abs() < 0.05, "grid {grid:?}");
        }
        let even = present_times(&[52.0, 10.0, 10.0], 33.333, true);
        assert!(gaps(&even).iter().all(|g| *g >= 33.233), "even {even:?}");
        for (got, want) in even.iter().zip([52.0, 85.333, 118.667]) {
            assert!((got - want).abs() < 0.05, "even {even:?}");
        }
        // Frames on time present on the interval either way.
        let steady = present_times(&[5.0; 6], 8.333, true);
        assert!(gaps(&steady).iter().all(|g| (g - 8.333).abs() < 0.05), "{steady:?}");
    }

    #[test]
    fn a_frame_a_little_late_does_not_count_as_on_time() {
        // An 80 cap (12.5 ms): a frame 1.5 ms late, then a quick one. Counted
        // as on time, the quick one came 11 ms after it, the catch-up even
        // pacing is there to stop.
        let even = present_times(&[5.0, 14.0, 8.0, 8.0], 12.5, true);
        assert!(gaps(&even).iter().all(|g| *g >= 12.45), "even {even:?}");
    }

    #[test]
    fn even_pacing_times_the_wait_before_the_present_not_the_origin() {
        let iv = Duration::from_micros(33_333);
        assert!(even_applies(false, true, Duration::from_millis(100), iv), "the blocking wait before a present");
        assert!(!even_applies(true, true, Duration::from_millis(100), iv), "the origin keeps the grid");
        assert!(!even_applies(false, false, Duration::from_millis(100), iv), "switch off");
        assert!(!even_applies(false, true, Duration::ZERO, iv), "a poll");
    }

    #[test]
    fn the_hold_is_fed_every_wait_of_the_frame_but_not_in_the_back() {
        let slept = Duration::from_micros(4_000);
        assert_eq!(hold_feed_us(false, slept), 4_000, "the flip wait holds the frame's spare time");
        assert_eq!(hold_feed_us(true, slept), 0, "the cap in the back");
        assert_eq!(hold_feed_us(false, Duration::ZERO), 0);
    }

    #[test]
    fn a_zero_interval_never_waits() {
        *clock() = Some(Clock {
            start: Instant::now(),
            interval: Duration::ZERO,
            first: 0,
        });
        let (tick, wait, _) = next_tick(0);
        assert_eq!(wait, Duration::ZERO, "a zero interval slept");
        assert!(tick >= 1);
        *clock() = None;
    }
}
