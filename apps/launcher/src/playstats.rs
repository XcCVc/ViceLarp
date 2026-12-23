//! The player's own play, kept day by day in `launcher.ini`: the seconds
//! of each local day for the last [`DAYS_KEPT`] days, the longest session
//! and when the counting began, and how the shaders stand for the Play
//! page's "Prepare shaders" button. The Play page no longer shows the
//! figures, but they keep being counted and saved, so nothing is lost.
//!
//! The total, the sessions and the last end are the launcher's own
//! (`play_seconds`, `sessions`, `last_played` in `launcher.ini`'s `[stats]`),
//! counted at each run's end since the launcher began to keep them. The
//! [`Tally`] adds what they lack, in the same section. Each run is counted
//! into it once, by its session number (`counted_runs`); the first start
//! after the update seeds it from the runs kept on disk, and only from an
//! unbroken line of them up to the newest, so no day reads as played less
//! than it was.

use crate::played::day;
use crate::runs::Run;

/// Days of play kept, each a line in `launcher.ini`.
pub const DAYS_KEPT: usize = 14;

const DAY: i64 = 86_400;

/// The day-by-day tally, as `launcher.ini` keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// When the day-by-day counting began, seconds since 1970 (0: not yet
    /// seeded).
    pub since: u64,
    /// When the first session started, if the tally saw it (0: not known,
    /// as for a launcher that counted before the tally).
    pub first_played: u64,
    /// The longest session counted, in seconds.
    pub longest: u64,
    /// The session number of the newest run counted: a run at or under it
    /// is not counted again.
    pub counted: u32,
    /// Seconds played on each local day (days since 1970), oldest first,
    /// the last [`DAYS_KEPT`] days at most.
    pub days: Vec<(i64, u64)>,
}

/// The seconds of `start` to `end` on each local day they cover.
pub fn split(start: u64, end: u64, offset: i64) -> Vec<(i64, u64)> {
    let mut out = Vec::new();
    if end <= start {
        return out;
    }
    let mut at = start;
    while at < end {
        let d = day(at, offset);
        let next = ((d + 1) * DAY - offset).max(at as i64 + 1) as u64;
        let to = next.min(end);
        out.push((d, to - at));
        at = to;
    }
    out
}

impl Tally {
    /// Counts the run numbered `number` (the launcher's session count at
    /// its end), played from `start` to `end`: once only. Gives whether it
    /// was counted.
    pub fn add(&mut self, number: u32, start: u64, end: u64, offset: i64) -> bool {
        if number == 0 || number <= self.counted || end < start {
            return false;
        }
        self.counted = number;
        if self.since == 0 {
            self.since = start;
        }
        if number == 1 && self.first_played == 0 {
            self.first_played = start;
        }
        self.longest = self.longest.max(end - start);
        for (day, secs) in split(start, end, offset) {
            match self.days.iter_mut().find(|(d, _)| *d == day) {
                Some((_, s)) => *s += secs,
                None => self.days.push((day, secs)),
            }
        }
        self.trim(day(end, offset));
        true
    }

    /// Keeps the last [`DAYS_KEPT`] days up to `today`, oldest first.
    pub fn trim(&mut self, today: i64) {
        self.days.sort_by_key(|(d, _)| *d);
        self.days.retain(|(d, _)| *d > today - DAYS_KEPT as i64);
        let extra = self.days.len().saturating_sub(DAYS_KEPT);
        self.days.drain(..extra);
    }

    /// The first start after the update: the tally begins with the runs
    /// kept on disk, but only those in an unbroken line of session numbers
    /// down from the newest (`sessions`), each with its played time, so the
    /// days it covers are whole. With none, it begins `now`. Done once.
    pub fn seed(&mut self, runs: &[Run], sessions: u32, now: u64, offset: i64) {
        if self.since != 0 {
            return;
        }
        let mut chain: Vec<&Run> = Vec::new();
        let mut want = sessions;
        while want > 0 {
            match runs.iter().find(|r| r.number == want) {
                Some(r) if r.seconds > 0 && r.ended >= r.seconds && r.ended <= now => chain.push(r),
                _ => break,
            }
            want -= 1;
        }
        for r in chain.iter().rev() {
            self.add(r.number, r.ended - r.seconds, r.ended, offset);
        }
        if chain.is_empty() {
            self.since = now;
        }
        self.counted = self.counted.max(sessions);
        self.trim(day(now, offset));
    }

    /// The days as `launcher.ini` keeps them: `played_day=<day>:<secs>`.
    pub fn day_lines(&self) -> impl Iterator<Item = String> + '_ {
        self.days.iter().map(|(d, s)| format!("{d}:{s}"))
    }

    /// One `played_day` value read back (none for a broken one).
    pub fn parse_day(value: &str) -> Option<(i64, u64)> {
        let (d, s) = value.split_once(':')?;
        let (d, s) = (d.trim().parse::<i64>().ok()?, s.trim().parse::<u64>().ok()?);
        // A day of more than a day's seconds is not one.
        (d > 0 && s <= DAY as u64).then_some((d, s))
    }

    /// Adds a day read back; past [`DAYS_KEPT`] the oldest go.
    pub fn keep_day(&mut self, day: (i64, u64)) {
        match self.days.iter_mut().find(|(d, _)| *d == day.0) {
            Some(slot) => slot.1 = day.1,
            None => self.days.push(day),
        }
        let newest = self.days.iter().map(|(d, _)| *d).max().unwrap_or(day.0);
        self.trim(newest);
    }
}

/// What the shaders are, for the hero's "Prepare shaders" button (none
/// while nothing is known).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderState {
    Ready,
    Checking,
    Preparing,
    OutOfDate,
    Never,
}

impl ShaderState {
    pub fn of(s: &crate::readysum::Shaders) -> Option<ShaderState> {
        use crate::readysum::Shaders as S;
        match s {
            S::Ready => Some(Self::Ready),
            S::Checking => Some(Self::Checking),
            S::Preparing => Some(Self::Preparing),
            S::Stale(_) => Some(Self::OutOfDate),
            S::Never => Some(Self::Never),
            S::Unknown | S::NotChecked | S::Failed(_) => None,
        }
    }

    /// Whether "Prepare shaders" is worth offering.
    pub fn wants_prep(self) -> bool {
        matches!(self, Self::OutOfDate | Self::Never)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::FrameReport;

    const NOW: u64 = 1_797_000_000; // 11 Dec 2026, a Friday afternoon (UTC)

    fn run(number: u32, ended: u64, seconds: u64) -> Run {
        Run {
            number,
            ended,
            seconds,
            build: None,
            report: FrameReport { average_fps: 104.2, p99_ms: 14.1, low1_fps: 71.3, on_screen_fps: None, compiled: None, card_busy: None, card_at_limit: None, card_memory: None },
            switches: Vec::new(),
        }
    }

    #[test]
    fn a_run_is_counted_once_and_split_across_midnight() {
        let mut t = Tally::default();
        let midnight = (day(NOW, 0) + 1) as u64 * 86_400;
        assert!(t.add(1, midnight - 1800, midnight + 600, 0));
        assert_eq!(t.days, vec![(day(NOW, 0), 1800), (day(NOW, 0) + 1, 600)]);
        let on = |t: &Tally, d: i64| t.days.iter().find(|x| x.0 == d).map_or(0, |x| x.1);
        assert_eq!((t.longest, t.counted, t.first_played, t.since), (2400, 1, midnight - 1800, midnight - 1800));
        // The same run again, or an older one: not counted.
        assert!(!t.add(1, midnight - 1800, midnight + 600, 0));
        assert!(!t.add(0, NOW, NOW + 60, 0));
        assert_eq!(on(&t, day(NOW, 0)), 1800);
        // A newer one adds to its day; the longest stays the longest.
        assert!(t.add(2, midnight + 3600, midnight + 4200, 0));
        assert_eq!(on(&t, day(NOW, 0) + 1), 1200);
        assert_eq!(t.longest, 2400);
        // A clock an hour ahead moves the day's end.
        let ahead = split(midnight - 1800, midnight + 600, 3600);
        assert_eq!(ahead, vec![(day(NOW, 0) + 1, 2400)]);
        assert!(split(NOW, NOW, 0).is_empty() && split(NOW + 5, NOW, 0).is_empty());
    }

    #[test]
    fn only_the_last_fourteen_days_are_kept() {
        let mut t = Tally::default();
        for n in 1..=30u32 {
            let end = NOW + u64::from(n) * 86_400;
            t.add(n, end - 600, end, 0);
        }
        assert_eq!(t.days.len(), DAYS_KEPT);
        assert_eq!(t.days.last().map(|d| d.0), Some(day(NOW + 30 * 86_400, 0)));
        assert!(t.days.windows(2).all(|w| w[0].0 < w[1].0));
        // Read back from a file with more: still fourteen, the newest.
        let mut back = Tally::default();
        for d in 0..40 {
            back.keep_day((20_000 + d, 60));
        }
        assert_eq!(back.days.len(), DAYS_KEPT);
        assert_eq!(back.days[0].0, 20_000 + 40 - DAYS_KEPT as i64);
        assert_eq!(Tally::parse_day("20802:3600"), Some((20_802, 3600)));
        assert_eq!(Tally::parse_day("20802:999999"), None);
        assert_eq!(Tally::parse_day("x:1"), None);
        assert_eq!(Tally::parse_day("20802"), None);
    }

    #[test]
    fn the_seed_takes_only_an_unbroken_line_of_runs_and_only_once() {
        // Runs 21 to 23 kept with their time, 20 without: 21 to 23 seed it.
        let runs = vec![run(20, NOW - 9 * 86_400, 0), run(21, NOW - 5 * 86_400, 3600), run(22, NOW - 2 * 86_400, 1800), run(23, NOW - 3600, 600)];
        let mut t = Tally::default();
        t.seed(&runs, 23, NOW, 0);
        assert_eq!(t.since, NOW - 5 * 86_400 - 3600);
        assert_eq!(t.counted, 23);
        assert_eq!(t.longest, 3600);
        assert_eq!(t.days.iter().map(|d| d.1).sum::<u64>(), 6000);
        // The launcher counted sessions before the tally: its first is unknown.
        assert_eq!(t.first_played, 0);
        // Seeded once: a second seed changes nothing, and run 23 is not
        // counted again when it ends.
        let before = t.clone();
        t.seed(&runs, 23, NOW + 50, 0);
        assert_eq!(t, before);
        assert!(!t.add(23, NOW - 4200, NOW - 3600, 0));
        assert!(t.add(24, NOW, NOW + 60, 0));
        // A gap at the newest (run 23 has no time): nothing is seeded, the
        // counting begins now.
        let gap = vec![run(22, NOW - 2 * 86_400, 1800), run(23, NOW - 3600, 0)];
        let mut t = Tally::default();
        t.seed(&gap, 23, NOW, 0);
        assert_eq!((t.since, t.counted, t.days.len(), t.longest), (NOW, 23, 0, 0));
        // Every session on disk: the first is known.
        let all = vec![run(1, NOW - 86_400, 900), run(2, NOW - 60, 60)];
        let mut t = Tally::default();
        t.seed(&all, 2, NOW, 0);
        assert_eq!(t.first_played, NOW - 86_400 - 900);
        // A fresh launcher: counting begins now, the first run sets the first.
        let mut t = Tally::default();
        t.seed(&[], 0, NOW, 0);
        assert_eq!((t.since, t.counted), (NOW, 0));
        assert!(t.add(1, NOW + 100, NOW + 700, 0));
        assert_eq!(t.first_played, NOW + 100);
        // A run that ends in the future (a clock put back) is not seeded.
        let odd = vec![run(1, NOW + 9000, 60)];
        let mut t = Tally::default();
        t.seed(&odd, 1, NOW, 0);
        assert_eq!((t.since, t.days.len()), (NOW, 0));
    }
}
