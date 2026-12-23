//! Group-wise submission pipelining (`sendprep`): splits a large title
//! submission's command lists at safe closed prefix boundaries so each group
//! goes to the host GPU queue as soon as it is prepared while the CPU prepares
//! the next group in parallel.
//!
//! Planning and all groups execute under a single `host.submitted` lock hold so
//! no other submission path (`drain_held`, `execute_own`, `watch_values`, or the
//! other queue) can interleave between groups or invalidate the `LINE` snapshot.
//!
//! A cut between `lists[..j]` and `lists[j..]` is taken only when the suffix
//! cannot invalidate or depend on the prefix's preparation:
//! - No `Step::Run` (arbitrary title memory write) in the suffix;
//! - No title buffer copy (`Step::Copy`) in the suffix overlapping any
//!   `watch::PAGE`-aligned range read by the prefix;
//! - No read in the suffix overlapping any `watch::PAGE`-aligned write (GPU
//!   write, readback, or in-flight card copy) produced by the prefix (with
//!   same-copy refreshes distinguished via `touches_other`);
//! - No non-carded `Shadow` refreshed in both the prefix and the suffix
//!   (preventing write-after-read into host-readable shadow memory while the
//!   prefix is still executing on the GPU).

use super::writers::Writers;
use crate::object::This;

/// Number of target groups for a large submission (2 groups -> single cut at 50%
/// weight, balancing CPU/GPU overlap against per-group pre-submission overhead).
const PARTS: usize = 2;
/// Minimum total submission weight before splitting is worthwhile.
const MIN_WEIGHT: u64 = 96;
/// Maximum failed cut checks before sending the remainder as one group.
const MAX_TRIES: usize = 4;

const K_REFRESH: u8 = 0;
const K_COPY: u8 = 1;
const K_FILL: u8 = 2;
const K_HOST: u8 = 3;

/// Aligns `[from, to)` outward to `crate::watch::PAGE` (64 KiB) boundaries so
/// overlap checks match the page granularity of `watch` / `Shadow::copy_stale`.
#[inline]
fn page_align(from: usize, to: usize) -> (usize, usize) {
    let page = crate::watch::PAGE;
    let mask = page - 1;
    let a = from & !mask;
    let b = to.saturating_add(mask) & !mask;
    (a, b.max(a))
}

#[derive(Default)]
struct Summary {
    weight: u64,
    /// A step that may write title memory anywhere (`Step::Run`).
    run: bool,
    /// What its steps read: `(copy_ptr for Refresh/Exact else 0, from, to, kind)` (page-aligned).
    reads: Vec<(usize, usize, usize, u8)>,
    /// What it writes for later preparation to see: `(owner_copy_ptr else 0, from, to)` (page-aligned).
    writes: Vec<(usize, usize, usize)>,
    /// Title memory ranges its buffer copies write: `(from, to)` (page-aligned).
    title_writes: Vec<(usize, usize)>,
    /// Non-carded `Shadow` pointers refreshed in this list, one or more times
    /// each (cannot be refreshed again in a later group while the earlier group
    /// is still reading them).
    non_carded_refreshes: Vec<usize>,
}

/// What refuses most cuts and costs least to know of a title list: its weight, whether a step may
/// write title memory anywhere, and the non-carded copies it refreshes. Its ranges come after
/// ([`ranges`]), only if a cut is left to look at.
fn summary(hosts: &[&super::HostList]) -> Summary {
    use super::Step;
    let mut s = Summary::default();
    for h in hosts {
        let d = h.deferred();
        s.weight += 1 + d.copies.len() as u64;
        for step in &d.copies {
            match step {
                &Step::Copy(_, _, len, _) | &Step::Fill(_, _, len, _) => s.weight += (len >> 16) as u64,
                Step::Refresh(copy, ..) | Step::Exact(copy, ..) if !copy.carded() => {
                    s.non_carded_refreshes.push(std::sync::Arc::as_ptr(copy) as usize);
                }
                Step::Run(_) => s.run = true,
                _ => {}
            }
        }
    }
    s
}

/// The page-aligned ranges `s`'s list, recorded into `hosts`, reads and writes, into `s`. `line`: what
/// flights in the air may write, and the same per owner.
fn ranges(s: &mut Summary, hosts: &[&super::HostList], line: Option<(&Writers, &[(usize, usize, usize)])>) {
    use super::Step;
    for h in hosts {
        let d = h.deferred();
        for step in &d.copies {
            match step {
                &Step::Copy(dst, src, len, _) => {
                    let src_end = src.saturating_add(len);
                    let dst_end = dst.saturating_add(len);
                    let (sa, sb) = page_align(src, src_end);
                    let (da, db) = page_align(dst, dst_end);
                    s.reads.push((0, sa, sb, K_COPY));
                    s.reads.push((0, da, db, K_COPY));
                    s.title_writes.push((da, db));
                    if let Some((w, _)) = line
                        && (w.touches(src, src_end) || w.touches(dst, dst_end))
                    {
                        s.writes.push((0, da, db));
                    }
                }
                &Step::Fill(_, src, len, _) => {
                    let (sa, sb) = page_align(src, src.saturating_add(len));
                    s.reads.push((0, sa, sb, K_FILL));
                }
                &Step::HostRead(src, len, _) => {
                    let (sa, sb) = page_align(src, src.saturating_add(len));
                    s.reads.push((0, sa, sb, K_HOST));
                }
                Step::Refresh(copy, address, len, _) | Step::Exact(copy, address, len, _) => {
                    let (from, to) = (*address, address.saturating_add(*len));
                    let (pa, pb) = page_align(from, to);
                    let mine = std::sync::Arc::as_ptr(copy) as usize;
                    s.reads.push((mine, pa, pb, K_REFRESH));
                    if matches!(step, Step::Refresh(..))
                        && let Some((w, by)) = line
                        && w.touches_other(mine, from, to)
                    {
                        for &(o, a, b) in by.iter().filter(|&&(o, a, b)| o != mine && a < to && from < b) {
                            let (oa, ob) = page_align(a.max(from), b.min(to));
                            s.writes.push((o, oa, ob));
                        }
                    }
                }
                Step::GpuWrite(copy, address, len) => {
                    let (wa, wb) = page_align(*address, address.saturating_add(*len));
                    s.writes.push((std::sync::Arc::as_ptr(copy) as usize, wa, wb));
                }
                Step::Run(_) | Step::Host(_) => {}
            }
        }
        for &(_, at, [row, rows, pitch]) in d.backs.iter() {
            if row > 0 && rows > 0 {
                let span = rows.saturating_sub(1).saturating_mul(pitch).saturating_add(row);
                let (ba, bb) = page_align(at, at.saturating_add(span));
                s.writes.push((0, ba, bb));
            }
        }
    }
}

/// What the lists before a cut write and read.
#[derive(Default)]
struct Prefix {
    written: Vec<(usize, usize)>,
    by_copy: Vec<(usize, usize, usize)>,
    read: Vec<(usize, usize)>,
}

impl Prefix {
    fn take(&mut self, lists: &[Summary]) {
        let writes = || lists.iter().flat_map(|s| s.writes.iter());
        super::join_ranges(&mut self.written, writes().map(|&(_, a, b)| (a, b)));
        super::join_copy_ranges(&mut self.by_copy, writes().copied());
        super::join_ranges(&mut self.read, lists.iter().flat_map(|s| s.reads.iter()).map(|&(_, a, b, _)| (a, b)));
    }
}

/// Whether `[from, to)` of `copy` overlaps a prefix write belonging to `copy`
/// itself (`by_copy`: in order, joined per owner).
fn touches_same(by_copy: &[(usize, usize, usize)], copy: usize, from: usize, to: usize) -> bool {
    let at = by_copy.partition_point(|&(owner, _, b)| (owner, b) <= (copy, from));
    copy != 0 && from < to && by_copy.get(at).is_some_and(|&(owner, a, _)| owner == copy && a < to)
}

/// Returns `true` if the ranges of `rest` are closed against `p`: with what [`cuts`] looked at
/// before, it is safe to cut before `rest`.
fn is_cut_safe(p: &Prefix, rest: &[Summary]) -> bool {
    if rest.iter().flat_map(|s| s.title_writes.iter()).any(|&(a, b)| super::touches(&p.read, a, b)) {
        return false;
    }
    if p.written.is_empty() {
        return true;
    }
    // Page-aligned per-shadow refresh envelopes across the suffix (`(copy, min, max, count)`),
    // matching `Batch::add`'s `[min(from), max(to)]` widening.
    // - Cross-copy (`touches_other`): any suffix refresh envelope meeting a
    //   prefix write of *another* shadow or read-back blocks the cut.
    // - Same-copy (`touches_same`): a single same-copy refresh is safe, but a
    //   *widened* envelope (`count > 1`) spanning across a prefix `GpuWrite` of
    //   that same shadow would cause `Batch::update` to re-upload the intermediate
    //   stale host page over the bytes the prefix GPU write just produced.
    let mut envelopes: super::FastMap<usize, (usize, usize, usize)> = super::FastMap::default();
    for s in rest {
        for &(copy, a, b, kind) in &s.reads {
            if kind == K_REFRESH {
                let entry = envelopes.entry(copy).or_insert((a, b, 0));
                *entry = (entry.0.min(a), entry.1.max(b), entry.2 + 1);
            }
        }
    }
    let writers = Writers::new(&p.written, &p.by_copy);
    for (&copy, &(ea, eb, count)) in &envelopes {
        if writers.touches_other(copy, ea, eb) {
            return false;
        }
        if count > 1 && touches_same(&p.by_copy, copy, ea, eb) {
            return false;
        }
    }
    for s in rest {
        for &(_, a, b, kind) in &s.reads {
            if kind != K_REFRESH && super::touches(&p.written, a, b) {
                return false;
            }
        }
    }
    true
}

/// The cuts of `sums` worth a look, by the index of the list behind each: the first with half the
/// weight before it and those after it, [`MAX_TRIES`] in all, less those with a `Step::Run` behind
/// them or a non-carded copy refreshed on both sides.
fn cuts(sums: &[Summary]) -> Vec<usize> {
    let total: u64 = sums.iter().map(|s| s.weight).sum();
    if total < MIN_WEIGHT {
        return Vec::new();
    }
    let mut weight = 0u64;
    let Some(first) = (1..sums.len()).find(|&j| {
        weight += sums[j - 1].weight;
        weight >= total / PARTS as u64
    }) else {
        return Vec::new();
    };
    let last = sums.len().min(first + MAX_TRIES);
    // Behind the last list with such a step only.
    let first_free = sums.iter().rposition(|s| s.run).map_or(0, |at| at + 1);
    let refreshed = |lists: std::ops::Range<usize>| sums[lists].iter().flat_map(|s| s.non_carded_refreshes.iter().copied());
    let mut before = super::FastSet::default();
    let mut taken = 0;
    let mut cuts = Vec::new();
    for j in first.max(first_free)..last {
        before.extend(refreshed(taken..j));
        taken = j;
        if !refreshed(j..sums.len()).any(|copy| before.contains(&copy)) {
            cuts.push(j);
        }
    }
    cuts
}

/// Computes group boundaries `[0, ..., sums.len()]` for `sums`, whose ranges `ranges` fills in if a
/// cut hangs on them.
fn plan_bounds(sums: &mut [Summary], ranges: impl FnOnce(&mut [Summary])) -> Vec<usize> {
    let cuts = cuts(sums);
    if cuts.is_empty() {
        return vec![0, sums.len()];
    }
    ranges(sums);
    let mut prefix = Prefix::default();
    let mut taken = 0;
    for j in cuts {
        prefix.take(&sums[taken..j]);
        taken = j;
        if is_cut_safe(&prefix, &sums[j..]) {
            return vec![0, j, sums.len()];
        }
    }
    vec![0, sums.len()]
}

/// Cheap zero-allocation weight pre-check: returns `true` only if `hosts`
/// reaches `MIN_WEIGHT`, stopping as soon as the threshold is crossed so small
/// submissions skip cloning `line` and allocating per-list `Summary` vectors.
fn reaches_min_weight(hosts: &[Vec<&super::HostList>]) -> bool {
    let mut weight = 0u64;
    for group in hosts {
        for h in group {
            let d = h.deferred();
            weight += 1 + d.copies.len() as u64;
            if weight >= MIN_WEIGHT {
                return true;
            }
            for step in &d.copies {
                match step {
                    &super::Step::Copy(_, _, len, _) | &super::Step::Fill(_, _, len, _) => {
                        weight += (len >> 16) as u64;
                        if weight >= MIN_WEIGHT {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    false
}

/// Splits `lists` into safe closed groups when worthwhile and sends each group
/// atomically under a single `host.submitted` lock hold via `execute_late_locked`.
pub(crate) fn execute(host: &super::Host, lists: &[This], queue: usize) {
    host.send_late(queue, |submitted| execute_locked(host, submitted, lists, queue));
}

fn execute_locked(host: &super::Host, submitted: &mut [u64; 2], lists: &[This], queue: usize) -> usize {
    let n = lists.len();
    if n < 2 || (1..n).any(|i| !lists[i].is_null() && lists[..i].contains(&lists[i])) {
        let (taken, order) = crate::list::detach(lists);
        return host.execute_late_locked(submitted, taken, order, queue, [0; 2]);
    }
    let hosts: Vec<Vec<&super::HostList>> = lists.iter().map(|&l| crate::list::host_lists_of(l)).collect();
    if !reaches_min_weight(&hosts) {
        drop(hosts);
        let (taken, order) = crate::list::detach(lists);
        return host.execute_late_locked(submitted, taken, order, queue, [0; 2]);
    }
    let mut sums: Vec<Summary> = hosts.iter().map(|h| summary(h)).collect();
    let bounds = plan_bounds(&mut sums, |sums| {
        let (written, by_copy) = {
            let line = super::line();
            (line.written.clone(), line.by_copy.clone())
        };
        let writers = Writers::new(&written, &by_copy);
        for (s, h) in sums.iter_mut().zip(&hosts) {
            ranges(s, h, Some((&writers, &by_copy)));
        }
    });
    let mut total_lists = 0;
    for pair in bounds.windows(2) {
        let (taken, order) = crate::list::detach(&lists[pair[0]..pair[1]]);
        total_lists += host.execute_late_locked(submitted, taken, order, queue, [0; 2]);
    }
    total_lists
}

#[cfg(test)]
mod tests {
    use super::{K_COPY, K_FILL, K_REFRESH, Summary, page_align};

    /// The bounds of `sums`, whose ranges are there from the start.
    fn plan_bounds(sums: &[Summary]) -> Vec<usize> {
        let mut sums: Vec<Summary> = sums.iter().map(copy).collect();
        super::plan_bounds(&mut sums, |_| ())
    }

    fn copy(s: &Summary) -> Summary {
        Summary {
            weight: s.weight,
            run: s.run,
            reads: s.reads.clone(),
            writes: s.writes.clone(),
            title_writes: s.title_writes.clone(),
            non_carded_refreshes: s.non_carded_refreshes.clone(),
        }
    }

    /// Whether the lists may be cut before `rest`, by the rule at the top of this file, each pair
    /// of steps looked at.
    fn may_cut(before: &[Summary], rest: &[Summary]) -> bool {
        let meet = |a: (usize, usize), b: (usize, usize)| a.0 < b.1 && b.0 < a.1;
        let writes = || before.iter().flat_map(|s| s.writes.iter());
        let reads = || rest.iter().flat_map(|s| s.reads.iter());
        let copies = |lists: &[Summary]| -> Vec<usize> {
            lists.iter().flat_map(|s| s.non_carded_refreshes.iter().copied()).collect()
        };
        let small = copies(before);
        !rest.iter().any(|s| s.run)
            && !copies(rest).iter().any(|c| small.contains(c))
            && !rest.iter().flat_map(|s| s.title_writes.iter()).any(|&w| {
                before.iter().flat_map(|s| s.reads.iter()).any(|&(_, a, b, _)| meet(w, (a, b)))
            })
            && !reads().any(|&(_, a, b, kind)| kind != K_REFRESH && writes().any(|&(_, c, d)| meet((a, b), (c, d))))
            && !reads().filter(|r| r.3 == K_REFRESH).any(|&(copy, ..)| {
                // A copy's refreshes go up as one range from the first to the last.
                let mine: Vec<_> = reads().filter(|r| r.3 == K_REFRESH && r.0 == copy).collect();
                let whole = (mine.iter().map(|r| r.1).min().unwrap(), mine.iter().map(|r| r.2).max().unwrap());
                writes().any(|&(owner, c, d)| (owner != copy || mine.len() > 1) && meet(whole, (c, d)))
            })
    }

    #[test]
    fn cuts_where_each_pair_of_steps_allows_it() {
        // A small generator of numbers: the same cases each run.
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut below = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % n
        };
        let mut cut = [0; 2];
        for case in 0..20_000 {
            // From few steps over much memory to many over little.
            let (pages, copies) = (8 << below(6), 2 << below(6));
            let sums: Vec<Summary> = (0..1 + below(9))
                .map(|_| {
                    let mut s = Summary { weight: below(90) as u64, run: below(40) == 0, ..Default::default() };
                    for _ in 0..below(6) {
                        let from = below(pages) * crate::watch::PAGE;
                        let to = from + (1 + below(3)) * crate::watch::PAGE;
                        let copy = 1 + below(copies);
                        match below(12) {
                            0 => s.title_writes.push((from, to)),
                            1 => s.writes.push((copy, from, to)),
                            2 => s.writes.push((0, from, to)),
                            3 => s.reads.push((0, from, to, K_COPY)),
                            4 => s.reads.push((0, from, to, K_FILL)),
                            // (The odd copies lie in the card's memory.)
                            _ => {
                                s.reads.push((copy, from, to, K_REFRESH));
                                if copy % 2 == 0 {
                                    s.non_carded_refreshes.push(copy);
                                }
                            }
                        }
                    }
                    s
                })
                .collect();
            let total: u64 = sums.iter().map(|s| s.weight).sum();
            let mut wanted = vec![0, sums.len()];
            if total >= super::MIN_WEIGHT {
                let half = |&j: &usize| sums[..j].iter().map(|s| s.weight).sum::<u64>() >= total / 2;
                let found = (1..sums.len()).filter(half).take(super::MAX_TRIES).find(|&j| may_cut(&sums[..j], &sums[j..]));
                wanted.splice(1..1, found);
            }
            assert_eq!(plan_bounds(&sums), wanted, "case {case}");
            cut[wanted.len() - 2] += 1;
        }
        assert!(cut.iter().all(|&n| n > 2_000), "both outcomes are looked at: {cut:?}");
    }

    #[test]
    fn a_list_s_ranges_are_asked_for_only_if_a_cut_hangs_on_them() {
        let lists = |copies: [usize; 4]| -> Vec<Summary> {
            copies.map(|c| Summary { weight: 32, non_carded_refreshes: vec![c], ..Default::default() }).into()
        };
        let asked = |copies| {
            let mut asked = false;
            let bounds = super::plan_bounds(&mut lists(copies), |_| asked = true);
            (asked, bounds)
        };
        assert_eq!(asked([1, 1, 1, 2]), (true, vec![0, 3, 4]));
        assert_eq!(asked([1, 2, 1, 2]), (false, vec![0, 4]));
        assert_eq!(asked([1, 2, 3, 4]), (true, vec![0, 2, 4]));
    }

    #[test]
    fn splits_independent_heavy_lists_into_groups() {
        let sums: Vec<Summary> = (0..8)
            .map(|_| Summary { weight: 20, ..Default::default() })
            .collect();
        let bounds = plan_bounds(&sums);
        assert_eq!(bounds, vec![0, 4, 8]);
    }

    #[test]
    fn refuses_cut_when_suffix_has_run_or_overlapping_write() {
        // Suffix with `Step::Run` blocks all cuts before it.
        let mut sums: Vec<Summary> = (0..8)
            .map(|_| Summary { weight: 20, ..Default::default() })
            .collect();
        sums[7].run = true;
        assert_eq!(plan_bounds(&sums), vec![0, 8]);

        // Suffix title write overlapping prefix read (even on different bytes
        // within the same 64 KiB watch::PAGE) blocks the cut.
        let mut sums2: Vec<Summary> = (0..4)
            .map(|_| Summary { weight: 32, ..Default::default() })
            .collect();
        let (ra, rb) = page_align(0x10_0000, 0x10_0100);
        let (wa, wb) = page_align(0x10_8000, 0x10_8100);
        sums2[0].reads.push((0, ra, rb, K_COPY));
        sums2[3].title_writes.push((wa, wb));
        assert_eq!(plan_bounds(&sums2), vec![0, 4]);

        // Suffix refresh of another copy overlapping prefix GPU write blocks cut,
        // while same-copy refresh (carded) allows cut.
        let mut sums3: Vec<Summary> = (0..4)
            .map(|_| Summary { weight: 32, ..Default::default() })
            .collect();
        sums3[0].writes.push((0xAAA, 0x40000, 0x50000));
        sums3[3].reads.push((0xBBB, 0x40000, 0x50000, K_REFRESH));
        assert_eq!(plan_bounds(&sums3), vec![0, 4]);

        sums3[3].reads[0].0 = 0xAAA;
        assert!(plan_bounds(&sums3).len() > 2);

        // Non-carded shadow refreshed in both prefix and suffix blocks the cut
        // (prevents WAR into host-readable shadow memory while prefix runs on GPU).
        let mut sums4: Vec<Summary> = (0..4)
            .map(|_| Summary { weight: 32, ..Default::default() })
            .collect();
        sums4[0].non_carded_refreshes.push(0xCCC);
        sums4[3].non_carded_refreshes.push(0xCCC);
        assert_eq!(plan_bounds(&sums4), vec![0, 4]);
    }

    #[test]
    fn refuses_cut_when_disjoint_suffix_refreshes_envelope_covers_prefix_write() {
        // Kronik19's exact same-copy envelope case:
        // - Prefix list 0: Step::GpuWrite(S, 0x40000..0x50000)
        // - Suffix list 2: Step::Refresh(S, 0x30000..0x31000) and Step::Refresh(S, 0x60000..0x61000)
        // Neither suffix refresh touches [0x40000..0x50000) on its own, but
        // `Batch::add` widens S's refresh to [0x30000..0x61000), which covers
        // the prefix write. Both cuts before list 2 (`j = 1` and `j = 2`) must
        // be refused.
        let mut sums: Vec<Summary> = (0..3)
            .map(|_| Summary { weight: 32, ..Default::default() })
            .collect();
        sums[0].writes.push((0xAAA, 0x40000, 0x50000));
        sums[1].reads.push((0xAAA, 0x30000, 0x31000, K_REFRESH));
        sums[2].reads.push((0xAAA, 0x30000, 0x31000, K_REFRESH));
        sums[2].reads.push((0xAAA, 0x60000, 0x61000, K_REFRESH));

        let mut p1 = super::Prefix::default();
        p1.take(&sums[..1]);
        assert!(!super::is_cut_safe(&p1, &sums[1..]));

        p1.take(&sums[1..2]);
        assert!(!super::is_cut_safe(&p1, &sums[2..]));
        assert_eq!(plan_bounds(&sums), vec![0, 3]);

        // Cross-copy envelope case: S_a written in prefix at [0x40000..0x50000),
        // S_b refreshed in suffix at [0x30000..0x31000) and [0x60000..0x61000).
        let mut cross: Vec<Summary> = (0..2)
            .map(|_| Summary { weight: 64, ..Default::default() })
            .collect();
        cross[0].writes.push((0xAAA, 0x40000, 0x50000));
        cross[1].reads.push((0xBBB, 0x30000, 0x31000, K_REFRESH));
        cross[1].reads.push((0xBBB, 0x60000, 0x61000, K_REFRESH));
        assert_eq!(plan_bounds(&cross), vec![0, 2]);
    }
}
