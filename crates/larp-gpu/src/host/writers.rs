//! Who writes title memory while flights are in the air: the searches of a
//! submission's steps.
//!
//! A submission asks of each of its refreshes whether another host copy's
//! shaders, or a read-back, may still write those bytes. Where the copy's own
//! shaders write there, as they do at each range a dispatch writes again,
//! every range in the air was looked at to say that nobody else does:
//! thousands of refreshes against a thousand ranges. [`Writers`] looks at each
//! range the first [`SCANS`] times and then puts the ranges in order by
//! address ([`Places`]), where an answer is two searches of a sorted list.

use std::cell::{Cell, OnceCell};

/// How often every range is looked at before they are put in order. Putting
/// them in order costs one to two times as much as looking at each of them
/// this often (`time_refreshes_against_the_air`): a submission that asks less
/// pays what it did, and the dearest, which asks once more, up to three times
/// that (32 us more for 1,000 ranges).
const SCANS: usize = 32;

/// What flights may write, as one look at the line of flights found it
/// (`super::Line`): title memory in order and joined, and `(owner, from, to)`
/// joined per owner. Asked by the thread that prepares a submission. The order
/// by address is made of these same lists, under no lock of its own, and goes
/// with them: it cannot be older or newer than they are.
pub(super) struct Writers<'a> {
    written: &'a [(usize, usize)],
    by_copy: &'a [(usize, usize, usize)],
    scans: Cell<usize>,
    places: OnceCell<Places>,
}

impl<'a> Writers<'a> {
    pub(super) fn new(written: &'a [(usize, usize)], by_copy: &'a [(usize, usize, usize)]) -> Self {
        Self {
            written,
            by_copy,
            scans: Cell::new(0),
            places: OnceCell::new(),
        }
    }

    /// Whether anything may be written.
    pub(super) fn any(&self) -> bool {
        !self.written.is_empty()
    }

    /// Whether a byte of `[from, to)` may be written, by whomever.
    pub(super) fn touches(&self, from: usize, to: usize) -> bool {
        super::touches(self.written, from, to)
    }

    /// The ranges by address, once they were looked at one by one often enough.
    fn places(&self) -> Option<&Places> {
        let scans = self.scans.get();
        if scans < SCANS {
            self.scans.set(scans + 1);
            return None;
        }
        Some(self.places.get_or_init(|| Places::of(self.by_copy)))
    }

    /// Whether `[from, to)` of `copy` overlaps a write of another host copy's
    /// shaders or of a read-back (`owner == 0`).
    pub(super) fn touches_other(&self, copy: usize, from: usize, to: usize) -> bool {
        self.touches(from, to)
            && match self.places() {
                Some(places) => places.touches_other(copy, from, to),
                None => self
                    .by_copy
                    .iter()
                    .any(|&(owner, a, b)| owner != copy && a < to && b > from),
            }
    }
}

/// The bytes `[from, to)`, written by `who`, or by more than one if `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    from: usize,
    to: usize,
    who: Option<usize>,
    /// The first place behind this one that is not `who`'s alone (or the
    /// number of places).
    other: usize,
}

/// `(owner, from, to)` ranges by address: in order, none over another.
#[derive(Debug)]
struct Places(Vec<Place>);

impl Places {
    /// The places of `by_copy`, joined per owner (`super::join_copy_ranges`): so an owner begins
    /// and ends once over any byte.
    fn of(by_copy: &[(usize, usize, usize)]) -> Self {
        debug_assert!(by_copy.iter().all(|r| r.1 < r.2));
        debug_assert!(
            by_copy
                .windows(2)
                .all(|r| r[0].0 < r[1].0 || r[0].0 == r[1].0 && r[0].2 < r[1].1)
        );
        let mut ends: Vec<(usize, usize, bool)> = Vec::with_capacity(by_copy.len() * 2);
        ends.extend(
            by_copy
                .iter()
                .flat_map(|&(owner, from, to)| [(from, owner, true), (to, owner, false)]),
        );
        ends.sort_unstable_by_key(|e| e.0);
        let mut places: Vec<Place> = Vec::with_capacity(ends.len());
        // How many write the bytes from `at` on, and the sum of who: the one's own if it is one.
        let (mut at, mut writers, mut sum) = (0, 0usize, 0usize);
        for (here, owner, begins) in ends {
            if here > at && writers > 0 {
                let who = (writers == 1).then_some(sum);
                match places.last_mut() {
                    Some(last) if last.to == at && last.who == who => last.to = here,
                    _ => places.push(Place {
                        from: at,
                        to: here,
                        who,
                        other: 0,
                    }),
                }
            }
            at = here;
            // (Those that end and begin at one address come in any order.)
            (writers, sum) = if begins {
                (writers.wrapping_add(1), sum.wrapping_add(owner))
            } else {
                (writers.wrapping_sub(1), sum.wrapping_sub(owner))
            };
        }
        let (mut other, mut behind) = (places.len(), None);
        for (i, place) in places.iter_mut().enumerate().rev() {
            if behind.is_some_and(|who| who != place.who) {
                other = i + 1;
            }
            behind = Some(place.who);
            place.other = other;
        }
        Self(places)
    }

    /// Whether any owner but `copy` writes a byte of `[from, to)`.
    fn touches_other(&self, copy: usize, from: usize, to: usize) -> bool {
        if from >= to {
            return false;
        }
        let at = self.0.partition_point(|p| p.to <= from);
        let Some(place) = self.0.get(at).filter(|p| p.from < to) else {
            return false;
        };
        place.who != Some(copy) || self.0.get(place.other).is_some_and(|o| o.from < to)
    }
}

#[cfg(test)]
mod tests {
    use super::{Places, SCANS, Writers};
    use crate::host::{join_copy_ranges, join_ranges, touches};

    /// The answer by looking at each range.
    fn touches_other(
        written: &[(usize, usize)],
        by_copy: &[(usize, usize, usize)],
        copy: usize,
        from: usize,
        to: usize,
    ) -> bool {
        touches(written, from, to)
            && by_copy
                .iter()
                .any(|&(owner, a, b)| owner != copy && a < to && b > from)
    }

    /// The same numbers in each run.
    fn numbers() -> impl FnMut(usize) -> usize {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        move |n| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % n
        }
    }

    #[test]
    fn answers_as_each_range_looked_at() {
        let mut below = numbers();
        // How often the answer was yes, no with nothing there, and no with the copy's own there.
        let mut met = [0u32; 3];
        for case in 0..3_000 {
            // From few ranges over much memory to many over little; owner 0 is a read-back, and the
            // others are as far apart as pointers are.
            let (bytes, owners) = (16 << below(6), 1 + below(6));
            let owner = |n: usize| n * 0x7FF6_1234_5670;
            let (mut written, mut by_copy) = (Vec::new(), Vec::new());
            // (Joined to in several goes, as submissions join the line.)
            for _ in 0..1 + below(3) {
                let more: Vec<(usize, usize, usize)> = (0..below(40))
                    .map(|_| {
                        let from = below(bytes);
                        // Empty ones too, and some of the whole memory.
                        let len = if below(30) == 0 { bytes } else { below(9) };
                        (owner(below(owners + 1)), from, from + len)
                    })
                    .collect();
                join_ranges(&mut written, more.iter().map(|&(_, a, b)| (a, b)));
                join_copy_ranges(&mut by_copy, more);
                let writers = Writers::new(&written, &by_copy);
                let places = Places::of(&by_copy);
                for _ in 0..200 {
                    let from = below(bytes + 4);
                    let to = if below(20) == 0 {
                        from.saturating_sub(below(3))
                    } else {
                        from + below(bytes / 2)
                    };
                    let copy = owner(below(owners + 2));
                    let wanted = touches_other(&written, &by_copy, copy, from, to);
                    let said =
                        format!("case {case}: {copy:#x} {from}..{to} in {by_copy:?}: {places:?}");
                    assert_eq!(places.touches_other(copy, from, to), wanted, "{said}");
                    assert_eq!(writers.touches_other(copy, from, to), wanted, "{said}");
                    met[if wanted {
                        0
                    } else {
                        1 + usize::from(touches(&written, from, to))
                    }] += 1;
                }
            }
        }
        assert!(met.iter().all(|&n| n > 10_000), "{met:?}");
    }

    #[test]
    fn touching_ranges_do_not_meet() {
        let places = Places::of(&[
            (1, 0x1000, 0x2000),
            (2, 0x2000, 0x3000),
            (3, 0x2000, 0x2800),
        ]);
        assert!(!places.touches_other(1, 0x1000, 0x2000));
        assert!(places.touches_other(1, 0x1000, 0x2001));
        assert!(places.touches_other(2, 0x1fff, 0x3000));
        assert!(!places.touches_other(2, 0x2800, 0x3000));
        assert!(places.touches_other(2, 0x27ff, 0x2800));
        assert!(!places.touches_other(9, 0x3000, 0x9000));
        assert!(!places.touches_other(9, 0x1800, 0x1800));
        assert!(!Places::of(&[]).touches_other(9, 0, usize::MAX));
    }

    #[test]
    fn the_order_is_made_only_when_it_is_asked_for_often() {
        let (written, by_copy) = ([(0x1000, 0x2000)], [(1, 0x1000, 0x2000)]);
        let writers = Writers::new(&written, &by_copy);
        for _ in 0..SCANS {
            // Memory nobody writes is not looked for in the ranges at all.
            assert!(!writers.touches_other(1, 0x2000, 0x3000));
            assert!(!writers.touches_other(1, 0x1000, 0x2000));
        }
        assert!(writers.places.get().is_none());
        assert!(!writers.touches_other(1, 0x1000, 0x2000));
        assert!(writers.places.get().is_some());
    }

    /// Refreshes over bytes their own copy's shaders write, against the ranges in the air, by each
    /// range looked at, by [`Writers`] and by the order made at once:
    /// `cargo test --release -p larp-gpu --lib -- --ignored --nocapture time_refreshes_against_the_air`.
    #[test]
    #[ignore = "a measurement"]
    fn time_refreshes_against_the_air() {
        use std::hint::black_box;
        let mut below = numbers();
        for ranges in [30, 100, 300, 1_000, 3_000] {
            // Ranges of 100 copies of 4 MiB, which are not in the order of their memory.
            let by: Vec<(usize, usize, usize)> = (0..ranges)
                .map(|i| {
                    let from = (i % 100) * 0x40_0000 + (i / 100) * 0x4000;
                    (1 + i % 100 * 37 % 101, from, from + 0x800)
                })
                .collect();
            let (mut written, mut by_copy) = (Vec::new(), Vec::new());
            join_ranges(&mut written, by.iter().map(|&(_, a, b)| (a, b)));
            join_copy_ranges(&mut by_copy, by.iter().copied());
            for refreshes in [5, SCANS, SCANS + 1, 100, 700, 7_000] {
                let asked: Vec<(usize, usize, usize)> =
                    (0..refreshes).map(|_| by[below(ranges)]).collect();
                let mut best = [f64::MAX; 4];
                let mut time = |i: usize, f: &dyn Fn()| {
                    for _ in 0..50 {
                        let began = std::time::Instant::now();
                        f();
                        best[i] = best[i].min(began.elapsed().as_nanos() as f64 / 1e3);
                    }
                };
                let (written, by_copy) = (black_box(&written[..]), black_box(&by_copy[..]));
                time(0, &|| {
                    for &(copy, from, to) in &asked {
                        black_box(touches_other(written, by_copy, copy, from, to));
                    }
                });
                time(1, &|| {
                    let writers = Writers::new(written, by_copy);
                    for &(copy, from, to) in &asked {
                        black_box(writers.touches_other(copy, from, to));
                    }
                });
                time(2, &|| {
                    let places = Places::of(by_copy);
                    for &(copy, from, to) in &asked {
                        black_box(
                            touches(written, from, to) && places.touches_other(copy, from, to),
                        );
                    }
                });
                time(3, &|| {
                    black_box(Places::of(by_copy));
                });
                eprintln!(
                    "AIR {ranges:5} ranges, {refreshes:5} refreshes: each looked at {:8.1} us, as it is {:8.1}, in \
                     order at once {:8.1} (putting them in order {:6.1})",
                    best[0], best[1], best[2], best[3]
                );
            }
        }
    }
}
