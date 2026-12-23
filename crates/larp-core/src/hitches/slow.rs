//! Stretches held at a low frame rate, with what their frames waited for.
//!
//! A hitch stands out from the frames before it ([`super::is_hitch`]), so a
//! chase that sinks to 15 fps and stays there leaves no hitch at all: the
//! run's average says it was slower, and nothing says why. This looks at
//! the run once a second. A second of the world whose frames took
//! [`SLOW_US`] or more on average, and by their median (one freeze among
//! quick frames is a hitch, not a low rate), is slow; [`LOOKS_LEAST`] of
//! them in a row are a stretch, kept as its mean frame. That mean is a
//! [`Record`] like a hitch's, so [`classify`] names its cause by the same
//! rules and says "unknown" by them too.
//!
//! **What it costs.** A frame: one load and a compare. Once a second: the
//! counters taken from each other, under a lock only the file's writer also
//! takes. The layer's state ([`Gauges`]) is asked for in a slow second only,
//! with no lock held.

use super::*;

/// How long a look at the frame rate covers (µs).
pub const LOOK_US: u64 = 1_000_000;
/// From this mean frame a second is slow: 25 fps. A title held at 30 on
/// purpose, or a cutscene, is not.
pub const SLOW_US: u32 = 40_000;
/// A stretch under way goes on while its seconds are this slow (µs): a rate
/// that swings about 25 is one stretch, and one back at 30 ends it.
pub const STAY_US: u32 = 36_000;
/// Slow seconds in a row that make a stretch.
pub const LOOKS_LEAST: u32 = 3;
/// The stretches kept: those that lost the run the most time.
pub const KEPT: usize = 12;

/// A stretch of the world held at a low frame rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slow {
    /// When it began, in ms since the title's first present.
    pub from_ms: u64,
    pub frames: u64,
    /// Its mean frame: `at_ms` the stretch's end, `median_us` the run's
    /// usual frame of the world before it (0: no quick second yet), `delta` a frame's
    /// share of what each counter moved by, rounded up.
    pub mean: Record,
}

impl Slow {
    /// How long it lasted (ms).
    pub fn length_ms(&self) -> u64 {
        self.mean.at_ms.saturating_sub(self.from_ms)
    }

    /// Its frame rate.
    pub fn fps(&self) -> f64 {
        1e6 / f64::from(self.mean.us.max(1))
    }

    /// The run's usual frame rate of the world before it, if there was one.
    pub fn usual_fps(&self) -> Option<f64> {
        (self.mean.median_us > 0).then(|| 1e6 / f64::from(self.mean.median_us))
    }

    /// The time it lost against the run's usual frames (µs).
    pub fn lost_us(&self) -> u64 {
        u64::from(self.mean.us.saturating_sub(self.mean.median_us)).saturating_mul(self.frames)
    }
}

/// `s` in one line of words: when, how long, how slow, the cause and what
/// a frame of it cost.
pub fn slow_words(s: &Slow) -> String {
    let v = classify(&s.mean);
    let share = if v.share > 0 { format!(" ({}% of a frame)", v.share) } else { String::new() };
    let usual = match s.mean.median_us {
        0 => String::new(),
        us => format!(", the run's usual {} ms", ms(u64::from(us))),
    };
    format!(
        "from {} for {} s at {:.1} fps ({} ms a frame{usual}): {}{share}; a frame of it on average, counts rounded up: {}",
        clock(s.from_ms),
        s.length_ms() / 1000,
        s.fps(),
        ms(u64::from(s.mean.us)),
        v.cause.words(),
        evidence(&s.mean),
    )
}

/// A `slow=` line's value.
pub(super) fn slow_line(s: &Slow) -> String {
    format!("from_ms={}|frames={}|{}", s.from_ms, s.frames, record_line(&s.mean))
}

/// A stretch from its `slow=` line's value; none without its time.
pub(super) fn parse_slow(line: &str) -> Option<Slow> {
    let of = |key: &str| {
        line.split('|').filter_map(|p| p.split_once('=')).find(|(k, _)| k.trim() == key)?.1.trim().parse::<u64>().ok()
    };
    let mean = parse_record(line)?;
    let from_ms = of("from_ms")?;
    (from_ms < mean.at_ms).then(|| Slow { from_ms, frames: of("frames").unwrap_or(0), mean })
}

/// The run as it usually goes: its last second, one of the world at no low
/// rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usual {
    /// When that second ended (ms since the title's first present), and its
    /// mean frame.
    pub at_ms: u64,
    pub us: u32,
    /// How long the run has been like that in all (ms).
    pub played_ms: u64,
}

/// A second of the run, as [`Slows::measure`] found it.
pub(super) struct Look {
    since_us: u64,
    long_us: u64,
    frames: u64,
    delta: [u64; COUNTERS],
    world: bool,
    /// Its mean frame was quick: neither slow, nor one with a freeze in it
    /// nor the first of a fall the median does not show yet.
    quick: bool,
    pub(super) slow: bool,
}

/// The stretch under way.
struct Open {
    from_us: u64,
    until_us: u64,
    frames: u64,
    looks: u32,
    sum: [u64; COUNTERS],
    usual_us: u32,
    gauges: Gauges,
}

impl Open {
    /// The stretch so far, if it is long enough to be one.
    fn slow(&self) -> Option<Slow> {
        if self.looks < LOOKS_LEAST || self.frames == 0 {
            return None;
        }
        let mean = (self.until_us - self.from_us) / self.frames;
        Some(Slow {
            from_ms: self.from_us / 1000,
            frames: self.frames,
            mean: Record {
                at_ms: self.until_us / 1000,
                us: u32::try_from(mean).unwrap_or(u32::MAX),
                before_us: 0,
                median_us: self.usual_us,
                draws_before: 0,
                delta: self.sum.map(|n| n.div_ceil(self.frames)),
                gauges: self.gauges,
                seen: Seen::default(),
            },
        })
    }
}

/// The run's slow stretches.
pub(super) struct Slows {
    /// The look under way: when it began, and the frames counted and the
    /// counters then. `None` before the first.
    start: Option<(u64, u64, [u64; COUNTERS])>,
    /// The world's quick seconds ([`Look::quick`]): their time (µs) and
    /// frames.
    usual: (u64, u64),
    /// The last second, if it was one of them.
    now: Option<Usual>,
    open: Option<Open>,
    kept: Vec<Slow>,
    /// Of every stretch ended: how many, and their time together (ms).
    ended: (u64, u64),
}

impl Slows {
    pub(super) const fn new() -> Slows {
        Slows { start: None, usual: (0, 0), now: None, open: None, kept: Vec::new(), ended: (0, 0) }
    }

    /// The time since the last look, and the next one begun: `counted`
    /// frames so far, the counters at `now`, `median` of the last frames.
    pub(super) fn measure(&mut self, since_us: u64, counted: u64, now: &[u64; COUNTERS], median: Option<u32>) -> Option<Look> {
        let (from, before, base) = self.start.replace((since_us, counted, *now))?;
        let frames = counted.saturating_sub(before);
        let long_us = since_us.saturating_sub(from);
        if frames == 0 || long_us == 0 {
            return None;
        }
        let delta: [u64; COUNTERS] = std::array::from_fn(|i| now[i].saturating_sub(base[i]));
        let world = delta[Counter::Draws as usize] / frames >= WORLD_DRAWS;
        let from_us = u64::from(if self.open.is_some() { STAY_US } else { SLOW_US });
        let quick = long_us / frames < from_us;
        let slow = world && !quick && median.is_none_or(|m| u64::from(m) >= from_us);
        Some(Look { since_us, long_us, frames, delta, world, quick, slow })
    }

    /// Takes `look` in, with the layer's state (`gauges`, asked for where
    /// it is slow). Returns the stretch it ended, if one was under way, and
    /// whether the file lacks something now.
    pub(super) fn take(&mut self, look: &Look, gauges: Option<Gauges>) -> (Option<Slow>, bool) {
        self.now = None;
        if !look.slow {
            if look.world && look.quick {
                self.usual.0 += look.long_us;
                self.usual.1 += look.frames;
                let us = u32::try_from(look.long_us / look.frames).unwrap_or(u32::MAX);
                self.now = Some(Usual { at_ms: look.since_us / 1000, us, played_ms: self.usual.0 / 1000 });
            }
            let ended = self.open.take().and_then(|o| o.slow());
            if let Some(s) = &ended {
                self.keep(s.clone());
            }
            let new = ended.is_some();
            return (ended, new);
        }
        let usual_us = self.usual.0.checked_div(self.usual.1).map_or(0, |us| u32::try_from(us).unwrap_or(u32::MAX));
        let open = self.open.get_or_insert_with(|| Open {
            from_us: look.since_us - look.long_us,
            until_us: look.since_us,
            frames: 0,
            looks: 0,
            sum: [0; COUNTERS],
            usual_us,
            gauges: Gauges::default(),
        });
        open.until_us = look.since_us;
        open.frames += look.frames;
        open.looks += 1;
        for (sum, n) in open.sum.iter_mut().zip(look.delta) {
            *sum = sum.saturating_add(n);
        }
        if let Some(gauges) = gauges {
            open.gauges = gauges;
        }
        // The file has the stretch under way from its third second, then as
        // it doubles: a run ended in the middle of it still leaves it.
        (None, open.looks == LOOKS_LEAST || (open.looks > LOOKS_LEAST && open.looks.is_power_of_two()))
    }

    /// Counts `s` and keeps it while it is among those that lost the most.
    fn keep(&mut self, s: Slow) {
        self.ended.0 += 1;
        self.ended.1 += s.length_ms();
        self.kept.push(s);
        if self.kept.len() > KEPT
            && let Some(least) = (0..self.kept.len()).min_by_key(|&i| self.kept[i].lost_us())
        {
            self.kept.remove(least);
        }
    }

    pub(super) fn usual_now(&self) -> Option<Usual> {
        self.now
    }

    /// The stretch under way, once it is one.
    pub(super) fn under_way(&self) -> Option<Slow> {
        self.open.as_ref().and_then(Open::slow)
    }

    /// The stretches kept with the one under way, in the run's order, how
    /// many there were, and their time together (ms).
    pub(super) fn report(&self) -> (Vec<Slow>, u64, u64) {
        let mut all = self.kept.clone();
        let (mut count, mut long_ms) = self.ended;
        if let Some(open) = self.under_way() {
            count += 1;
            long_ms += open.length_ms();
            all.push(open);
        }
        all.sort_by_key(|s| s.from_ms);
        (all, count, long_ms)
    }
}
