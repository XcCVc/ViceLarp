use super::*;

/// A record of a frame of `us` with nothing seen.
fn record(us: u32) -> Record {
    Record {
        at_ms: 0,
        us,
        before_us: 8_300,
        median_us: 8_300,
        draws_before: 4_000,
        delta: [0; COUNTERS],
        gauges: Gauges::default(),
        seen: Seen::default(),
    }
}

fn with(mut r: Record, counts: &[(Counter, u64)]) -> Record {
    for &(c, n) in counts {
        r.delta[c as usize] = n;
    }
    r
}

fn cause(r: &Record) -> Cause {
    classify(r).cause
}

#[test]
fn a_hitch_is_past_the_floor_and_three_times_the_median() {
    // 120 fps: 8.3 ms frames. 49.9 ms is under the floor, 50 ms is a hitch.
    assert!(!is_hitch(49_999, Some(8_300)));
    assert!(is_hitch(50_000, Some(8_300)));
    // A cutscene at 30 fps: a frame of 66 ms or 99 ms is not, one of 100 ms is.
    assert!(!is_hitch(66_600, Some(33_333)));
    assert!(!is_hitch(99_998, Some(33_333)));
    assert!(is_hitch(99_999, Some(33_333)));
    // A scene held at 5 fps is not a run of hitches; a second in it is one.
    assert!(!is_hitch(200_000, Some(200_000)));
    assert!(!is_hitch(599_999, Some(200_000)));
    assert!(is_hitch(1_000_000, Some(200_000)));
    // No median yet: the floor alone.
    assert!(is_hitch(50_000, None));
    assert!(!is_hitch(49_999, None));
    // The longest time there is does not overflow the product.
    assert!(is_hitch(u32::MAX, Some(u32::MAX / 3)));
    assert!(!is_hitch(u32::MAX, Some(u32::MAX)));
}

#[test]
fn the_median_needs_eight_frames_and_is_the_upper_middle() {
    assert_eq!(median(&mut []), None);
    assert_eq!(median(&mut [5; 7]), None);
    assert_eq!(median(&mut [9, 1, 8, 2, 7, 3, 6, 4]), Some(6));
    assert_eq!(median(&mut [9, 1, 8, 2, 7, 3, 6, 4, 5]), Some(5));
    // One long frame among the 32 does not move it.
    let mut recent = [8_300u32; 32];
    recent[7] = 3_000_000;
    assert_eq!(median(&mut recent), Some(8_300));
}

#[test]
fn a_lost_device_comes_before_everything() {
    let mut r = with(record(2_000_000), &[(Counter::PipelineWaitUs, 1_900_000), (Counter::PipelinesCompiled, 2)]);
    r.gauges.device_lost = true;
    assert_eq!(classify(&r), Verdict { cause: Cause::DeviceLost, share: 100 });
}

#[test]
fn a_wait_for_a_pipeline_is_a_compile_only_where_the_driver_compiled() {
    let waited = [(Counter::PipelineWaits, 1), (Counter::PipelineWaitUs, 3_280_000)];
    let r = with(with(record(3_412_500), &waited), &[(Counter::PipelinesCompiled, 2)]);
    assert_eq!(classify(&r), Verdict { cause: Cause::ShaderCompile, share: 96 });
    // Made from its cached blob: not a compile.
    let r = with(with(record(3_412_500), &waited), &[(Counter::PipelinesLoaded, 2)]);
    assert_eq!(classify(&r), Verdict { cause: Cause::PipelineCreation, share: 96 });
    // Pipelines compiled by the workers while no title thread waited for one
    // do not make the frame a compile.
    let r = with(record(3_412_500), &[(Counter::PipelinesCompiled, 40)]);
    assert_eq!(cause(&r), Cause::Unknown);
}

#[test]
fn a_long_frame_alone_is_never_the_cards() {
    // Nothing measured: unknown, whatever its length.
    let r = record(5_000_000);
    assert_eq!(classify(&r), Verdict { cause: Cause::Unknown, share: 0 });
    // A wait for the card under the share: still unknown.
    let r = with(record(1_000_000), &[(Counter::GpuWaitUs, 390_000)]);
    assert_eq!(cause(&r), Cause::Unknown);
    // The wait and the present together reach it.
    let r = with(record(1_000_000), &[(Counter::GpuWaitUs, 390_000), (Counter::PresentUs, 10_000)]);
    assert_eq!(classify(&r), Verdict { cause: Cause::GpuWait, share: 40 });
}

#[test]
fn the_card_idle_says_cpu_side_only_with_the_cards_clock() {
    let idle = [(Counter::CardIdleUs, 1_900_000)];
    let mut r = with(record(2_000_000), &idle);
    // No clock: the count means nothing.
    assert_eq!(cause(&r), Cause::Unknown);
    r.gauges.card_clock = true;
    assert_eq!(classify(&r), Verdict { cause: Cause::UnknownCpu, share: 0 });
    // Idle for less than most of the frame: not said.
    let mut r = with(record(2_000_000), &[(Counter::CardIdleUs, 1_100_000)]);
    r.gauges.card_clock = true;
    assert_eq!(cause(&r), Cause::Unknown);
    // A stretch that ended in the frame and began before it counts as the
    // frame at most.
    let mut r = with(record(2_000_000), &[(Counter::CardIdleUs, 60_000_000)]);
    r.gauges.card_clock = true;
    assert_eq!(cause(&r), Cause::UnknownCpu);
}

#[test]
fn a_wait_for_the_card_over_the_budget_is_the_memory_budget() {
    let waited = [(Counter::GpuWaitUs, 900_000)];
    let mut r = with(record(1_000_000), &waited);
    r.gauges.vram_used_mb = Some(15_900);
    r.gauges.vram_budget_mb = Some(15_100);
    assert_eq!(classify(&r), Verdict { cause: Cause::MemoryBudget, share: 90 });
    // At the budget, or with no budget known: a wait for the card.
    r.gauges.vram_used_mb = Some(15_100);
    assert_eq!(cause(&r), Cause::GpuWait);
    r.gauges.vram_budget_mb = None;
    assert_eq!(cause(&r), Cause::GpuWait);
    // Over the budget with no wait for the card: not the budget.
    let mut r = record(1_000_000);
    r.gauges.vram_used_mb = Some(15_900);
    r.gauges.vram_budget_mb = Some(15_100);
    assert_eq!(cause(&r), Cause::Unknown);
}

#[test]
fn the_largest_measured_share_is_the_cause() {
    let r = with(record(1_000_000), &[(Counter::FileReads, 300), (Counter::FileReadUs, 700_000), (Counter::GpuWaitUs, 450_000)]);
    assert_eq!(classify(&r), Verdict { cause: Cause::DiskRead, share: 70 });
    let r = with(record(1_000_000), &[(Counter::SaveWrites, 1), (Counter::SaveWriteUs, 820_000)]);
    assert_eq!(classify(&r), Verdict { cause: Cause::SaveWrite, share: 82 });
    let r = with(record(1_000_000), &[(Counter::HeapsMade, 12), (Counter::HeapMakeUs, 600_000)]);
    assert_eq!(classify(&r), Verdict { cause: Cause::HeapAllocation, share: 60 });
    // Reads summed over threads can pass the frame's time: all of it, no more.
    let r = with(record(1_000_000), &[(Counter::FileReadUs, 6_000_000)]);
    assert_eq!(classify(&r), Verdict { cause: Cause::DiskRead, share: 100 });
}

#[test]
fn the_layers_cpu_time_is_streaming_only_with_bytes_streamed() {
    let prepared = [(Counter::SubmitUs, 800_000)];
    assert_eq!(classify(&with(record(1_000_000), &prepared)), Verdict { cause: Cause::LayerCpu, share: 80 });
    let r = with(with(record(1_000_000), &prepared), &[(Counter::UploadBytes, 64 << 20)]);
    assert_eq!(cause(&r), Cause::Streaming);
    let r = with(with(record(1_000_000), &prepared), &[(Counter::StorageBytes, 16 << 20)]);
    assert_eq!(cause(&r), Cause::Streaming);
    let r = with(with(record(1_000_000), &prepared), &[(Counter::StorageBytes, (16 << 20) - 1)]);
    assert_eq!(cause(&r), Cause::LayerCpu);
    // Bytes streamed with no time of the layer's: not streaming.
    let r = with(record(1_000_000), &[(Counter::StorageBytes, 512 << 20)]);
    assert_eq!(cause(&r), Cause::Unknown);
}

#[test]
fn what_was_seen_decides_only_where_nothing_measured_does() {
    let mut r = record(3_000_000);
    r.seen = Seen { looks: 27, waits: [0, 0, 0, 0, 20, 0] };
    assert_eq!(classify(&r), Verdict { cause: Cause::LayerLock, share: 74 });
    // Under half of the looks: unknown.
    r.seen.waits = [0, 0, 0, 0, 13, 0];
    assert_eq!(cause(&r), Cause::Unknown);
    // Two looks are too few.
    r.seen = Seen { looks: 2, waits: [2, 0, 0, 0, 0, 0] };
    assert_eq!(cause(&r), Cause::Unknown);
    // A thread seen making a pipeline: a pipeline's wait, a compile where
    // the driver compiled.
    r.seen = Seen { looks: 10, waits: [9, 0, 0, 0, 0, 0] };
    assert_eq!(cause(&r), Cause::PipelineCreation);
    assert_eq!(cause(&with(r.clone(), &[(Counter::PipelinesCompiled, 1)])), Cause::ShaderCompile);
    // Seen waiting for the card.
    r.seen = Seen { looks: 10, waits: [0, 0, 3, 6, 0, 0] };
    assert_eq!(classify(&r), Verdict { cause: Cause::GpuWait, share: 60 });
    // A measured wait goes before what was seen.
    let mut r = with(record(3_000_000), &[(Counter::FileReadUs, 2_000_000)]);
    r.seen = Seen { looks: 27, waits: [0, 0, 0, 0, 27, 0] };
    assert_eq!(cause(&r), Cause::DiskRead);
}

#[test]
fn a_frame_is_of_the_world_by_its_draws_or_the_frame_befores() {
    let mut r = record(1_000_000);
    assert!(r.in_world());
    r.draws_before = 12;
    assert!(!r.in_world());
    r.delta[Counter::Draws as usize] = 1_000;
    assert!(r.in_world());
    assert!(record(500_000).is_freeze());
    assert!(!record(499_999).is_freeze());
}

#[test]
fn every_key_is_its_own() {
    let mut keys: Vec<&str> = Counter::ALL.iter().map(|c| c.key()).chain(Wait::ALL.iter().map(|w| w.key())).collect();
    keys.extend([
        "at_ms", "us", "before_us", "median_us", "scene", "cause", "share", "draws_before", "vram_used_mb", "vram_budget_mb",
        "pool_used_mb", "pool_budget_mb", "pressure", "pipelines_queued", "commit_free_mb", "device_lost", "card_clock", "seen",
    ]);
    let n = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), n);
    for (i, c) in Counter::ALL.into_iter().enumerate() {
        assert_eq!(c as usize, i);
    }
    for (i, w) in Wait::ALL.into_iter().enumerate() {
        assert_eq!(w as usize, i);
    }
    for c in Cause::ALL {
        assert_eq!(Cause::from_key(c.key()), Some(c));
    }
    assert_eq!(Cause::from_key("the weather"), None);
}

#[test]
fn the_ring_keeps_the_worst_and_the_last_and_counts_all() {
    let mut ring = Ring::new();
    // 100 hitches: the i-th at i seconds, i ms over the floor; every tenth a
    // freeze of i seconds.
    for i in 1..=100u32 {
        let mut r = record(if i % 10 == 0 { i * 1_000_000 } else { 50_000 + i * 1_000 });
        r.at_ms = u64::from(i) * 1000;
        if i == 100 {
            r.draws_before = 0;
        }
        ring.push(r);
    }
    assert_eq!((ring.freezes, ring.stutters, ring.count()), (10, 90, 100));
    assert_eq!(ring.longest_us, 100_000_000);
    assert_eq!(ring.at_loads, 1);
    // All unknown, with their time together.
    let unknown = Cause::ALL.iter().position(|&c| c == Cause::Unknown).unwrap();
    let total: u64 = (1..=100u64).map(|i| if i % 10 == 0 { i * 1_000_000 } else { 50_000 + i * 1_000 }).sum();
    assert_eq!(ring.by_cause[unknown], (100, total));
    assert_eq!(ring.by_cause.iter().map(|c| c.0).sum::<u64>(), 100);
    // The worst: the ten freezes, longest first, then the longest stutters.
    let worst: Vec<u32> = ring.worst().iter().map(|r| r.us).collect();
    assert_eq!(worst.len(), WORST);
    assert_eq!(&worst[..10], &[100, 90, 80, 70, 60, 50, 40, 30, 20, 10].map(|s| s * 1_000_000));
    assert_eq!(&worst[10..], &[149_000, 148_000, 147_000, 146_000, 145_000, 144_000]);
    // Kept: the last 24 and the worst not among them, each once, in order.
    let kept = ring.kept();
    let at: Vec<u64> = kept.iter().map(|r| r.at_ms / 1000).collect();
    let mut want: Vec<u64> = (77..=100).collect();
    want.extend([10, 20, 30, 40, 50, 60, 70]);
    want.sort_unstable();
    assert_eq!(at, want);
    assert!(kept.len() <= WORST + LAST);
}

#[test]
fn equal_hitches_keep_the_earlier_among_the_worst() {
    let mut ring = Ring::new();
    for i in 0..40u64 {
        let mut r = record(60_000);
        r.at_ms = i;
        ring.push(r);
    }
    let at: Vec<u64> = ring.worst().iter().map(|r| r.at_ms).collect();
    assert_eq!(at, (0..WORST as u64).collect::<Vec<_>>());
    assert_eq!(ring.kept().len(), WORST + LAST);
}

/// Counters as a run has them `frame` frames in: 4,000 draws a frame.
fn counters(frame: u64) -> [u64; COUNTERS] {
    let mut now = [0; COUNTERS];
    now[Counter::Draws as usize] = frame * 4_000;
    now[Counter::SubmitUs as usize] = frame * 2_000;
    now
}

#[test]
fn frames_that_are_not_long_make_no_record_and_a_long_one_has_its_deltas() {
    let rec = Recorder::new();
    let no_gauges = || -> Gauges { panic!("asked for gauges on a frame that is no hitch") };
    let mut at = Duration::ZERO;
    for frame in 1..=200u64 {
        at += Duration::from_micros(8_300);
        assert_eq!(rec.frame(at, 8_300, &counters(frame), no_gauges), None);
    }
    // A frame of 40 ms is five times the median and under the floor.
    at += Duration::from_micros(40_000);
    assert_eq!(rec.frame(at, 40_000, &counters(201), no_gauges), None);
    // A frame of 3.4 s in which a title thread waited 3.28 s for a pipeline
    // the driver compiled.
    at += Duration::from_micros(3_412_500);
    let mut now = counters(202);
    now[Counter::PipelineWaits as usize] = 1;
    now[Counter::PipelineWaitUs as usize] = 3_280_100;
    now[Counter::PipelinesCompiled as usize] = 2;
    let gauges = Gauges { vram_used_mb: Some(9_120), vram_budget_mb: Some(15_100), card_clock: true, ..Gauges::default() };
    let r = rec.frame(at, 3_412_500, &now, || gauges).expect("a hitch");
    assert_eq!(r.us, 3_412_500);
    assert_eq!(r.before_us, 40_000);
    assert_eq!(r.median_us, 8_300);
    assert_eq!(r.at_ms, (200 * 8_300 + 40_000 + 3_412_500) / 1000);
    assert_eq!(r.draws_before, 4_000);
    assert_eq!(r.delta[Counter::Draws as usize], 4_000);
    assert_eq!(r.delta[Counter::SubmitUs as usize], 2_000);
    assert_eq!(r.delta[Counter::PipelineWaitUs as usize], 3_280_100);
    assert_eq!(r.delta[Counter::PipelinesCompiled as usize], 2);
    assert_eq!(r.gauges, gauges);
    assert_eq!(r.seen, Seen::default());
    assert_eq!(classify(&r), Verdict { cause: Cause::ShaderCompile, share: 96 });
    // The next frame's deltas are its own.
    at += Duration::from_micros(60_000);
    let mut next = counters(203);
    next[Counter::PipelineWaits as usize] = 1;
    next[Counter::PipelineWaitUs as usize] = 3_280_100;
    next[Counter::PipelinesCompiled as usize] = 2;
    let r = rec.frame(at, 60_000, &next, Gauges::default).expect("a hitch");
    assert_eq!(r.delta[Counter::PipelineWaitUs as usize], 0);
    assert_eq!(r.before_us, 3_412_500);
    let report = rec.report(at, Some(State::Ended), true);
    assert_eq!((report.freezes, report.stutters, report.longest_us), (1, 1, 3_412_500));
    assert_eq!(report.records.len(), 2);
    assert_eq!(report.by_cause, vec![(Cause::ShaderCompile, 1, 3_412_500), (Cause::Unknown, 1, 60_000)]);
}

#[test]
fn a_cutscene_at_thirty_and_a_slow_scene_are_no_hitches() {
    let rec = Recorder::new();
    let mut at = Duration::ZERO;
    for frame in 1..=300u64 {
        // 30 fps with a frame of 66 ms now and then.
        let us = if frame % 50 == 0 { 66_600 } else { 33_333 };
        at += Duration::from_micros(u64::from(us));
        assert_eq!(rec.frame(at, us, &counters(frame), Gauges::default), None, "frame {frame}");
    }
    // The scene falls to 8 fps and stays: its first frames are hitches (120
    // ms against 33), until half of the 32 frames before are slow ones (the
    // frame of 66 ms among them is one). The scene after that is not a hitch
    // a frame: a fall is said by its first two seconds, with what they saw.
    let hitches: Vec<bool> = (301..=400u64)
        .map(|frame| {
            at += Duration::from_micros(120_000);
            rec.frame(at, 120_000, &counters(frame), Gauges::default).is_some()
        })
        .collect();
    let n = RECENT / 2 - 1;
    assert!(hitches[..n].iter().all(|&h| h));
    assert!(hitches[n..].iter().all(|&h| !h));
}

#[test]
fn the_first_frame_counted_is_no_hitch_and_the_next_few_go_by_the_floor() {
    let rec = Recorder::new();
    assert!(!rec.any());
    // Counters that ran for the whole load before it: no base to hold them against.
    assert_eq!(rec.frame(Duration::from_secs(10), 2_000_000, &counters(5_000), Gauges::default), None);
    assert!(rec.any());
    let r = rec.frame(Duration::from_secs(11), 1_000_000, &counters(5_001), Gauges::default).expect("by the floor");
    assert_eq!(r.median_us, 0);
    assert_eq!(r.delta[Counter::Draws as usize], 4_000);
}

#[test]
fn the_watch_looks_only_once_no_frame_came_and_its_looks_go_with_the_frame() {
    let rec = Recorder::new();
    let never = |_: &mut [bool; WAITS]| panic!("looked at the threads while frames were presented");
    // Before any frame, and right after one: nothing.
    assert_eq!(rec.watch(Duration::from_secs(5), never), None);
    let mut at = Duration::ZERO;
    for frame in 1..=40u64 {
        at += Duration::from_micros(8_300);
        rec.frame(at, 8_300, &counters(frame), Gauges::default);
    }
    assert_eq!(rec.watch(at + Duration::from_millis(100), never), None);
    assert_eq!(rec.watch(at + Duration::from_millis(249), never), None);
    // From 250 ms: a look every 100 ms; a thread makes a pipeline in each.
    let making = |found: &mut [bool; WAITS]| found[Wait::PipelineMake as usize] = true;
    let mut opened = Vec::new();
    for look in 0..30u64 {
        let since = at + Duration::from_millis(250 + 100 * look);
        if let Some(open) = rec.watch(since, making) {
            opened.push((look, open));
        }
    }
    // Said once, at the first look 2 s in (250 + 100 * 18 = 2050 ms).
    assert_eq!(opened.len(), 1);
    let (look, (us, seen)) = opened[0];
    assert_eq!((look, us), (18, 2_050_000));
    assert_eq!(seen, Seen { looks: 19, waits: [19, 0, 0, 0, 0, 0] });
    // The file would say the freeze under way.
    let report = rec.report(at + Duration::from_millis(3_150), None, true);
    assert_eq!(report.state, State::Frozen(3_150));
    assert_eq!(report.frozen_seen, Seen { looks: 30, waits: [30, 0, 0, 0, 0, 0] });
    assert!(rec.take_dirty());
    // The frame ends: its record has the looks, and nothing stands any more.
    let frozen = Duration::from_millis(3_200);
    let r = rec.frame(at + frozen, 3_200_000, &counters(41), Gauges::default).expect("a hitch");
    assert_eq!(r.seen, Seen { looks: 30, waits: [30, 0, 0, 0, 0, 0] });
    assert_eq!(classify(&r).cause, Cause::PipelineCreation);
    let report = rec.report(at + frozen, None, true);
    assert_eq!(report.state, State::Running);
    assert_eq!(report.frozen_seen, Seen::default());
    // The looks of one frame do not go with a later one.
    let later = at + frozen + Duration::from_micros(8_300);
    rec.frame(later, 8_300, &counters(42), Gauges::default);
    assert_eq!(rec.watch(later + Duration::from_millis(300), |_| {}), None);
    let r = rec.frame(later + Duration::from_secs(1), 1_000_000, &counters(43), Gauges::default).expect("a hitch");
    assert_eq!(r.seen, Seen { looks: 1, waits: [0; WAITS] });
}

/// A report as a run of 21 minutes writes it: a compile freeze, a freeze
/// nothing explains with the card idle, a stutter of file reads at a load.
fn sample() -> Report {
    let mut ring = Ring::new();
    let mut compile = with(
        record(3_412_500),
        &[
            (Counter::PipelineWaits, 2),
            (Counter::PipelineWaitUs, 3_280_100),
            (Counter::PipelinesCompiled, 2),
            (Counter::PipelineDriverUs, 3_105_000),
            (Counter::ShaderTranslateUs, 41_000),
            (Counter::SubmitUs, 61_200),
            (Counter::GpuWaitUs, 12_000),
            (Counter::CardIdleUs, 3_301_000),
            (Counter::PresentUs, 400),
            (Counter::Draws, 5_211),
        ],
    );
    compile.at_ms = 751_200;
    compile.gauges = Gauges {
        vram_used_mb: Some(9_120),
        vram_budget_mb: Some(15_100),
        pool_used_mb: Some(3_310),
        pool_budget_mb: Some(3_990),
        pressure: Some(0),
        pipelines_queued: Some(14),
        commit_free_mb: Some(21_800),
        device_lost: false,
        card_clock: true,
    };
    compile.seen = Seen { looks: 32, waits: [30, 0, 0, 1, 0, 0] };
    let mut unknown = with(
        record(1_204_000),
        &[(Counter::SubmitUs, 9_100), (Counter::GpuWaitUs, 3_000), (Counter::CardIdleUs, 1_150_000), (Counter::PresentUs, 300), (Counter::Draws, 4_890)],
    );
    unknown.at_ms = 1_023_900;
    unknown.gauges = Gauges { vram_used_mb: Some(9_340), vram_budget_mb: Some(15_100), card_clock: true, ..Gauges::default() };
    unknown.seen = Seen { looks: 10, waits: [0; WAITS] };
    let mut reads = with(
        record(96_000),
        &[
            (Counter::FileReads, 212),
            (Counter::FileReadBytes, 48 << 20),
            (Counter::FileReadUs, 71_500),
            (Counter::StorageRequests, 31),
            (Counter::StorageBytes, 22 << 20),
            (Counter::SubmitUs, 4_000),
            (Counter::Draws, 37),
        ],
    );
    reads.at_ms = 1_260_050;
    reads.before_us = 16_600;
    reads.median_us = 16_600;
    reads.draws_before = 41;
    ring.push(compile);
    ring.push(unknown);
    ring.push(reads);
    let mut report = Report::of(&ring, State::Ended);
    report.written = 1_797_279_302;
    report.build = Some("build v1.3.1-amd (AMD build), commit 0123456789ab".to_owned());
    report.gpu = Some("AMD Radeon RX 9070 (1002:7550), driver 32.0.21025.1024".to_owned());
    report.played_s = 1_262;
    report
}

#[test]
fn the_file_reads_back_as_it_was_written() {
    let report = sample();
    let written = text(&report);
    assert_eq!(parse(&written).as_ref(), Some(&report), "{written}");
    // A freeze under way, with what was seen of it.
    let mut frozen = sample();
    frozen.state = State::Frozen(12_300);
    frozen.frozen_seen = Seen { looks: 121, waits: [0, 0, 118, 3, 0, 0] };
    assert_eq!(parse(&text(&frozen)), Some(frozen));
    for state in [State::Running, State::Lost] {
        let mut r = sample();
        r.state = state;
        assert_eq!(parse(&text(&r)), Some(r));
    }
    // A run with none.
    let none = Report::of(&Ring::new(), State::Ended);
    assert_eq!(parse(&text(&none)), Some(none));
    // Every counter, wait and gauge at once.
    let mut ring = Ring::new();
    let mut all = record(700_000);
    all.at_ms = 5;
    all.delta = std::array::from_fn(|i| 1_000 + i as u64);
    all.gauges = Gauges {
        vram_used_mb: Some(1),
        vram_budget_mb: Some(2),
        pool_used_mb: Some(3),
        pool_budget_mb: Some(4),
        pressure: Some(5),
        pipelines_queued: Some(6),
        commit_free_mb: Some(7),
        device_lost: true,
        card_clock: true,
    };
    all.seen = Seen { looks: 9, waits: [1, 2, 3, 4, 5, 6] };
    ring.push(all);
    let report = Report::of(&ring, State::Lost);
    assert_eq!(parse(&text(&report)), Some(report));
}

#[test]
fn the_file_is_read_leniently_and_only_as_version_one() {
    assert_eq!(parse(""), None);
    assert_eq!(parse("freezes=3\n"), None);
    assert_eq!(parse("version=2\nfreezes=3\n"), None);
    let read = parse(
        "\u{feff}# words\r\nversion=1\r\nstate=ended\r\nfreezes=many\r\nstutters= 4 \r\nsomething=new\r\nno equals sign\r\n\
         cause.unknown=2|1000\r\ncause.unknown=9|9\r\ncause.the_weather=1|1\r\ncause.disk_read=x|1\r\n\
         freeze=us=60000|at_ms=12|file_reads=7|new_counter=3|seen=oops|scene=world\r\nfreeze=at_ms=5\r\nfreeze=\r\n",
    )
    .expect("version 1");
    assert_eq!(read.state, State::Ended);
    assert_eq!((read.freezes, read.stutters), (0, 4));
    assert_eq!(read.by_cause, vec![(Cause::Unknown, 2, 1000)]);
    assert_eq!(read.records.len(), 1, "a record without its time is none");
    let r = &read.records[0];
    assert_eq!((r.us, r.at_ms, r.delta[Counter::FileReads as usize], r.seen.looks), (60_000, 12, 7, 0));
    // A state it does not know reads as a run not ended.
    assert_eq!(parse("version=1\nstate=paused\n").unwrap().state, State::Running);
    // The time frozen may come before the state.
    assert_eq!(parse("version=1\nfrozen_ms=2100\nstate=frozen\n").unwrap().state, State::Frozen(2_100));
}

#[test]
fn every_hitch_leaves_a_mark_and_the_last_ones_are_kept() {
    let mut ring = Ring::new();
    let mut compile = with(record(700_000), &[(Counter::PipelineWaitUs, 600_000), (Counter::PipelinesCompiled, 1)]);
    compile.at_ms = 1_000;
    ring.push(compile);
    let mut load = with(record(60_000), &[(Counter::FileReadUs, 50_000), (Counter::Draws, 10)]);
    load.at_ms = 2_000;
    load.draws_before = 12;
    ring.push(load);
    let marks: Vec<Mark> = ring.marks().copied().collect();
    assert_eq!(
        marks,
        vec![
            Mark { at_ms: 1_000, us: 700_000, cause: Cause::ShaderCompile, world: true },
            Mark { at_ms: 2_000, us: 60_000, cause: Cause::DiskRead, world: false },
        ]
    );
    assert!(marks[0].is_freeze() && !marks[1].is_freeze());
    // Past MARKS the oldest go; the counts are of all of them, and the
    // room is taken once.
    for i in 0..MARKS as u64 + 10 {
        let mut r = record(55_000);
        r.at_ms = 10_000 + i;
        ring.push(r);
    }
    assert_eq!(ring.count(), MARKS as u64 + 12);
    assert_eq!(ring.marks().count(), MARKS);
    assert_eq!(ring.marks().next().map(|m| m.at_ms), Some(10_000 + 10));
    assert_eq!(ring.marks.capacity(), MARKS);
    let report = Report::of(&ring, State::Ended);
    assert_eq!(report.marks.len(), MARKS);
    assert_eq!(parse(&text(&report)).map(|r| r.marks), Some(report.marks));
}

#[test]
fn marks_are_read_leniently_and_a_file_without_them_has_none() {
    let read = parse(
        "version=1\nmarks=12:60000:texture_streaming:w 40:0:unknown:w 50:70000:the_weather:w x:1:unknown:w          90:80000:pipeline_creation:l 95:90000:unknown 96:70000\n",
    )
    .expect("version 1");
    assert_eq!(
        read.marks,
        vec![
            Mark { at_ms: 12, us: 60_000, cause: Cause::Streaming, world: true },
            Mark { at_ms: 90, us: 80_000, cause: Cause::PipelineCreation, world: false },
            Mark { at_ms: 95, us: 90_000, cause: Cause::Unknown, world: true },
        ]
    );
    // A file from before the marks: its records stay, and no marks.
    let mut old = text(&sample());
    old = old.lines().filter(|l| !l.starts_with("marks=")).map(|l| format!("{l}\n")).collect();
    let read = parse(&old).expect("version 1");
    assert!(read.marks.is_empty());
    assert_eq!(read.records.len(), 3);
}

#[test]
fn nothing_personal_or_line_breaking_gets_into_the_file() {
    let mut report = sample();
    report.build = Some("build\r\nfreezes=99|x".to_owned());
    report.gpu = Some("  ".to_owned());
    let written = text(&report);
    assert!(written.contains("build=build  freezes=99 x\n"), "{written}");
    assert!(!written.contains("\ngpu="), "{written}");
    let read = parse(&written).unwrap();
    assert_eq!(read.freezes, 2);
    // No path of any kind: no drive, no folder separator.
    let written = text(&sample());
    assert!(!written.contains(":\\") && !written.contains('/') && !written.contains("Users"), "{written}");
}

#[test]
fn the_file_and_the_logs_line_say_this() {
    let report = sample();
    let want = "\
# LarpCity V2 freezes: every long frame of the last run, with what was seen over it
version=1
state=ended
written=2026-12-14T20:15:02Z
written_unix=1797279302
build=build v1.3.1-amd (AMD build), commit 0123456789ab
gpu=AMD Radeon RX 9070 (1002:7550), driver 32.0.21025.1024
played_s=1262
floor_ms=50
times_median=3
freeze_from_ms=500
freezes=2
stutters=1
at_loads=1
longest_us=3412500
cause.shader_compile=1|3412500
cause.disk_read=1|96000
cause.unknown_cpu=1|1204000
# every hitch (the last 512), in the run's order: at_ms:us:cause:w (in the world) or l (a load or a menu)
marks=751200:3412500:shader_compile:w 1023900:1204000:unknown_cpu:w 1260050:96000:disk_read:l
# the 16 longest and the last 24, in the run's order; times are into the run, since the first frame
# at 0:12:31 a frame of 3412.5 ms (the one before 8.3 ms, median 8.3 ms), in the world: shader compile (96% of the frame); pipelines: title threads waited 3280.1 ms in 2 waits, 2 compiled by the driver and 0 made from the cache meanwhile (3105.0 ms in the driver for those waited for), 14 still queued; shaders translated for 41.0 ms; card: waited for 12.0 ms, the present took 0.4 ms, submissions prepared for 61.2 ms, the card idle 3301.0 ms; card memory 9120 of 15100 MB, streamed pool 3310 of 3990 MB, 21800 MB of commit left; seen while it stood (32 looks): making a pipeline in 30, waiting for submissions to land in 1
freeze=at_ms=751200|us=3412500|before_us=8300|median_us=8300|scene=world|cause=shader_compile|share=96|draws_before=4000|pipeline_waits=2|pipeline_wait_us=3280100|pipelines_compiled=2|pipeline_driver_us=3105000|shader_translate_us=41000|submit_us=61200|gpu_wait_us=12000|card_idle_us=3301000|present_us=400|draws=5211|vram_used_mb=9120|vram_budget_mb=15100|pool_used_mb=3310|pool_budget_mb=3990|pressure=0|pipelines_queued=14|commit_free_mb=21800|card_clock=1|seen=32|seen_pipeline_make=30|seen_line_wait=1
# at 0:17:03 a frame of 1204.0 ms (the one before 8.3 ms, median 8.3 ms), in the world: unknown: CPU side; card: waited for 3.0 ms, the present took 0.3 ms, submissions prepared for 9.1 ms, the card idle 1150.0 ms; card memory 9340 of 15100 MB; seen while it stood (10 looks): no thread of the layer's waiting
freeze=at_ms=1023900|us=1204000|before_us=8300|median_us=8300|scene=world|cause=unknown_cpu|share=0|draws_before=4000|submit_us=9100|gpu_wait_us=3000|card_idle_us=1150000|present_us=300|draws=4890|vram_used_mb=9340|vram_budget_mb=15100|card_clock=1|seen=10
# at 0:21:00 a frame of 96.0 ms (the one before 16.6 ms, median 16.6 ms), at a load or a menu (few draws): disk read (74% of the frame); card: waited for 0.0 ms, the present took 0.0 ms, submissions prepared for 4.0 ms; files: 212 reads, 48.0 MB, 71.5 ms (summed over threads); streaming: 31 storage requests, 22.0 MB; 0.0 MB copied for the card
freeze=at_ms=1260050|us=96000|before_us=16600|median_us=16600|scene=load|cause=disk_read|share=74|draws_before=41|submit_us=4000|file_reads=212|file_read_bytes=50331648|file_read_us=71500|storage_requests=31|storage_bytes=23068672|draws=37
";
    assert_eq!(text(&report), want);
    assert_eq!(
        report.line(),
        "freezes over the whole run (frames of 50 ms or more that were 3 times the median before them): 2 of half a second \
         or more, 1 shorter, 1 of them at a load or a menu; longest 3412.5 ms; by likely cause: shader compile 1 (3412.5 \
         ms), unknown: CPU side 1 (1204.0 ms), disk read 1 (96.0 ms); each is in logs\\freezes.txt"
    );
    assert!(report.line().starts_with(LINE_START));
    assert_eq!(
        Report::of(&Ring::new(), State::Ended).line(),
        "freezes over the whole run (frames of 50 ms or more that were 3 times the median before them): 0 of half a second \
         or more, 0 shorter, 0 of them at a load or a menu; longest 0.0 ms"
    );
}

#[test]
fn the_file_is_written_whole_and_the_run_before_is_kept() {
    let dir = std::env::temp_dir().join(format!("larp-hitches-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // The folder is made; a first write with nothing there keeps nothing.
    let path = write_into(&dir, "version=1\nfreezes=1\n", true).unwrap();
    assert_eq!(path, dir.join(FILE));
    assert!(!dir.join(FILE_BEFORE).exists());
    // A later write of the same run replaces it.
    write_into(&dir, "version=1\nfreezes=2\n", false).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "version=1\nfreezes=2\n");
    assert!(!dir.join(FILE_BEFORE).exists());
    // The next run's first write keeps it as the run before's.
    write_into(&dir, "version=1\nfreezes=0\n", true).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join(FILE_BEFORE)).unwrap(), "version=1\nfreezes=2\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "version=1\nfreezes=0\n");
    assert!(!dir.join(format!("{FILE}.part")).exists());
    // Where the folder cannot be made (a file is in its place): an error,
    // and nothing left behind.
    let blocked = dir.join(FILE).join("under-a-file");
    assert!(write_into(&blocked, "x", true).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "version=1\nfreezes=0\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a frame that is no hitch costs: every counter read and kept. Run
/// with `--ignored --nocapture` for the figure (a debug build's; the
/// optimised one is a fraction of it).
#[test]
#[ignore = "a measurement, not a check"]
fn what_a_frame_costs() {
    let rec = Recorder::new();
    let frames = 5_000_000u32;
    let began = Instant::now();
    let mut at = Duration::ZERO;
    for _ in 0..frames {
        add(Counter::Draws, 4_000);
        at += Duration::from_micros(8_300);
        std::hint::black_box(rec.frame(at, 8_300, &snapshot(), Gauges::default));
    }
    let ns = began.elapsed().as_nanos() as f64 / f64::from(frames);
    println!("a frame that is no hitch: {ns:.1} ns ({COUNTERS} counters read and kept)");
}

#[test]
fn textures_and_buffer_copies_made_are_named_by_their_time() {
    // Streamed textures made for most of the frame: texture streaming.
    let r = with(record(800_000), &[(Counter::TexturesMade, 40), (Counter::TextureMakeUs, 500_000)]);
    assert_eq!(cause(&r), Cause::Streaming);
    assert!(evidence(&r).contains("40 textures made in 500.0 ms"));
    // Inside the submissions' preparing, they name it too.
    let r = with(record(800_000), &[(Counter::TexturesMade, 40), (Counter::TextureMakeUs, 300_000), (Counter::SubmitUs, 500_000)]);
    assert_eq!(cause(&r), Cause::Streaming);
    // Title buffers' host copies made at first use: memory made on the card.
    let r = with(record(800_000), &[(Counter::HostCopies, 12), (Counter::HostCopyUs, 400_000)]);
    assert_eq!(cause(&r), Cause::HeapAllocation);
    assert!(evidence(&r).contains("12 buffer copies in 400.0 ms"));
    // A little of either names nothing.
    let r = with(record(800_000), &[(Counter::TexturesMade, 1), (Counter::TextureMakeUs, 2_000)]);
    assert_eq!(cause(&r), Cause::Unknown);
}

#[test]
fn a_thread_seen_at_the_card_is_not_the_cause_of_a_frame_the_card_idled_through() {
    let mut r = record(2_000_000);
    r.seen = Seen { looks: 18, waits: [0; WAITS] };
    r.seen.waits[Wait::Card as usize] = 18;
    assert_eq!(cause(&r), Cause::GpuWait);
    r.gauges.card_clock = true;
    r.delta[Counter::CardIdleUs as usize] = 1_900_000;
    assert_eq!(cause(&r), Cause::UnknownCpu);
}

/// Structure calls and memory mappings are said where there were any.
#[test]
fn ray_tracings_work_is_said_where_there_was_any() {
    assert!(!evidence(&record(60_000)).contains("ray tracing"));
    let r = with(
        record(60_000),
        &[(Counter::Structures, 212), (Counter::StructureUs, 9_400), (Counter::TileMaps, 3), (Counter::TileMapUs, 1_250)],
    );
    let said = "ray tracing: 212 structures built or copied in 9.4 ms; 3 mappings of card memory in 1.2 ms";
    assert!(evidence(&r).contains(said), "{}", evidence(&r));
}

/// A run fed to a recorder as the title's presents are, frame by frame.
struct Played {
    rec: Recorder,
    at: Duration,
    now: [u64; COUNTERS],
    gauges: Gauges,
    ended: Vec<Slow>,
}

impl Played {
    fn new() -> Played {
        Played { rec: Recorder::new(), at: Duration::ZERO, now: [0; COUNTERS], gauges: Gauges::default(), ended: Vec::new() }
    }

    /// `seconds` of frames of `us`, each moving the counters by `each`.
    fn play(&mut self, seconds: f64, us: u32, each: &[(Counter, u64)]) {
        for _ in 0..(seconds * 1e6 / f64::from(us)).round() as u64 {
            self.frame(us, each);
        }
    }

    fn frame(&mut self, us: u32, each: &[(Counter, u64)]) {
        self.at += Duration::from_micros(u64::from(us));
        for &(c, n) in each {
            self.now[c as usize] += n;
        }
        let gauges = self.gauges;
        self.rec.frame(self.at, us, &self.now, || gauges);
        self.ended.extend(self.rec.slow_look(self.at, &self.now, || gauges));
    }

    fn report(&self) -> Report {
        self.rec.report(self.at, Some(State::Ended), true)
    }
}

const WORLD: (Counter, u64) = (Counter::Draws, 4_000);

#[test]
fn a_scene_held_at_fifteen_is_a_slow_stretch_with_its_cause() {
    let mut run = Played::new();
    run.play(60.0, 12_500, &[WORLD, (Counter::GpuWaitUs, 1_000)]);
    // A chase: 66.6 ms a frame, 55 of them waiting for the card.
    run.gauges = Gauges { vram_used_mb: Some(9_000), vram_budget_mb: Some(15_100), ..Gauges::default() };
    run.play(80.0, 66_600, &[WORLD, (Counter::GpuWaitUs, 55_000), (Counter::SubmitUs, 6_000)]);
    // Under way: the file has it already, as one that has not ended.
    let now = run.rec.slow_now().expect("a stretch under way");
    assert_eq!(classify(&now.mean).cause, Cause::GpuWait);
    let under_way = run.report();
    assert_eq!((under_way.slow_count, under_way.slows.len(), run.ended.len()), (1, 1, 0));
    run.play(30.0, 12_500, &[WORLD]);
    assert_eq!(run.ended.len(), 1, "it ends where the rate comes back");
    assert_eq!(run.rec.slow_now(), None);
    let report = run.report();
    assert_eq!(report.slow_count, 1);
    let s = &report.slows[0];
    assert_eq!(s, &run.ended[0]);
    assert!((14.9..15.2).contains(&s.fps()), "{}", s.fps());
    assert!((79.0..81.0).contains(&s.usual_fps().unwrap()), "{:?}", s.usual_fps());
    assert!((58_000..=62_500).contains(&s.from_ms), "{}", s.from_ms);
    assert!((77_000..=82_000).contains(&s.length_ms()), "{}", s.length_ms());
    assert_eq!(classify(&s.mean).cause, Cause::GpuWait);
    assert!(s.mean.in_world());
    assert_eq!(s.mean.gauges.vram_used_mb, Some(9_000), "the state is of the stretch");
    assert_eq!(report.slow_ms, s.length_ms());
    // It is said in words and read back from the file as it was.
    let words = slow_words(s);
    assert!(words.contains("GPU wait/present") && words.contains("15.0 fps"), "{words}");
    assert_eq!(parse(&text(&report)), Some(report));
}

#[test]
fn a_slow_stretch_is_put_down_to_the_card_only_when_the_card_was_waited_for() {
    // The card idle for 50 of 66.6 ms, and nothing of the layer's long: the
    // title's own threads, or the system.
    let mut run = Played::new();
    run.gauges.card_clock = true;
    run.play(10.0, 12_500, &[WORLD]);
    run.play(10.0, 66_600, &[WORLD, (Counter::CardIdleUs, 50_000), (Counter::GpuWaitUs, 2_000)]);
    assert_eq!(classify(&run.report().slows[0].mean).cause, Cause::UnknownCpu);
    // The layer's own work.
    let mut run = Played::new();
    run.play(10.0, 12_500, &[WORLD]);
    run.play(10.0, 66_600, &[WORLD, (Counter::SubmitUs, 40_000)]);
    assert_eq!(classify(&run.report().slows[0].mean).cause, Cause::LayerCpu);
    // Nothing measured: not known, and not made up.
    let mut run = Played::new();
    run.play(20.0, 66_600, &[WORLD]);
    let report = run.report();
    assert_eq!(classify(&report.slows[0].mean).cause, Cause::Unknown);
    assert_eq!(report.slows[0].usual_fps(), None, "no other second to hold it against");
}

#[test]
fn only_the_world_held_slow_is_a_slow_stretch() {
    let none = |run: &Played, why: &str| {
        let r = run.report();
        assert!(r.slows.is_empty() && r.slow_count == 0 && run.ended.is_empty(), "{why}: {:?}", r.slows);
    };
    // 30 fps, held on purpose or in a cutscene.
    let mut run = Played::new();
    run.play(60.0, 33_333, &[WORLD]);
    none(&run, "30 fps");
    // A load or a full-screen menu: few draws.
    let mut run = Played::new();
    run.play(60.0, 100_000, &[(Counter::Draws, 40)]);
    none(&run, "a load");
    // Two seconds: a dip.
    let mut run = Played::new();
    run.play(10.0, 12_500, &[WORLD]);
    run.play(2.0, 66_600, &[WORLD]);
    run.play(10.0, 12_500, &[WORLD]);
    none(&run, "a dip");
    // A freeze every second between quick frames: hitches, each with its
    // own record, and not a low frame rate.
    let mut run = Played::new();
    for _ in 0..20 {
        run.play(0.3, 12_500, &[WORLD]);
        run.frame(900_000, &[WORLD]);
    }
    assert!(run.report().freezes >= 19);
    none(&run, "freezes");
}

#[test]
fn a_rate_that_swings_about_the_floor_is_one_stretch_and_thirty_ends_it() {
    let mut run = Played::new();
    run.play(10.0, 12_500, &[WORLD]);
    for _ in 0..5 {
        run.play(3.0, 45_000, &[WORLD]);
        // 27 fps: past the floor a stretch begins at, not past the one it
        // stays by.
        run.play(3.0, 37_000, &[WORLD]);
    }
    run.play(10.0, 33_333, &[WORLD]);
    let report = run.report();
    assert_eq!((report.slow_count, run.ended.len()), (1, 1));
    assert!((28_000..=32_000).contains(&report.slows[0].length_ms()), "{}", report.slows[0].length_ms());
}

#[test]
fn the_stretches_that_lost_the_most_are_kept_and_all_are_counted() {
    let mut run = Played::new();
    run.play(5.0, 12_500, &[WORLD]);
    let of = SLOWS_KEPT as u64 + 5;
    for i in 0..of {
        run.play(5.0 + i as f64, 66_600, &[WORLD]);
        run.play(3.0, 12_500, &[WORLD]);
    }
    let report = run.report();
    assert_eq!((report.slow_count, report.slows.len()), (of, SLOWS_KEPT));
    assert!(report.slows.iter().all(|s| s.length_ms() >= 9_000), "the five shortest are the ones dropped");
    assert!(report.slows.is_sorted_by_key(|s| s.from_ms), "in the run's order");
    assert!(report.slow_ms > report.slows.iter().map(Slow::length_ms).sum::<u64>());
    assert!(report.line().contains("; held under 25 fps in the world 17 times, "), "{}", report.line());
    assert_eq!(parse(&text(&report)), Some(report));
}

/// From a player's log: the world's first frame took 6.4 s, among quick
/// ones, and the 43 s after it at 117 ms were held against "the run's usual
/// 6451.4 ms". A second with a freeze in it says nothing of the usual rate.
#[test]
fn a_second_with_a_freeze_in_it_is_not_the_runs_usual() {
    let menu = [(Counter::Draws, 30)];
    let mut run = Played::new();
    run.play(4.0, 16_600, &menu);
    run.frame(6_451_493, &[WORLD]);
    run.play(40.0, 117_404, &[WORLD, (Counter::GpuWaitUs, 93_404)]);
    let s = &run.report().slows[0];
    assert_eq!(s.usual_fps(), None, "no quick second of the world yet: {} us", s.mean.median_us);
    // With quick seconds of the world before it, those alone are the usual.
    let mut run = Played::new();
    run.play(4.0, 16_600, &menu);
    run.frame(6_451_493, &[WORLD]);
    run.play(20.0, 12_500, &[WORLD]);
    run.frame(3_000_000, &[WORLD]);
    run.play(20.0, 12_500, &[WORLD]);
    run.play(40.0, 66_600, &[WORLD, (Counter::GpuWaitUs, 50_000)]);
    let usual = run.report().slows[0].usual_fps().expect("quick seconds before it");
    assert!((76.0..=82.0).contains(&usual), "{usual:.1}");
}

#[test]
fn the_run_as_it_usually_goes_is_the_worlds_quick_seconds() {
    let mut run = Played::new();
    run.play(5.0, 12_500, &[(Counter::Draws, 30)]);
    assert_eq!(run.rec.usual_now(), None, "a menu");
    run.play(20.0, 20_000, &[WORLD]);
    let now = run.rec.usual_now().expect("the world at 50 fps");
    assert!((19_000..=21_000).contains(&now.us), "{now:?}");
    assert!((17_000..=20_100).contains(&now.played_ms), "{now:?}");
    assert!((23_000..=25_100).contains(&now.at_ms), "{now:?}");
    run.play(10.0, 66_600, &[WORLD]);
    assert_eq!(run.rec.usual_now(), None, "a slow stretch");
    run.play(5.0, 20_000, &[WORLD]);
    let later = run.rec.usual_now().expect("the world again");
    // (The second the rate came back in may count on either side.)
    assert!((3_000..=6_100).contains(&(later.played_ms - now.played_ms)), "{later:?}");
}

#[test]
fn slow_lines_are_read_leniently() {
    let read = parse(
        "version=1\nslow_stretches=2\nslow_ms=oops\nslow=from_ms=1000|frames=60|at_ms=5000|us=66600|draws=4000|new=1\n\
         slow=from_ms=9000|at_ms=5000|us=66600\nslow=at_ms=5000|us=66600\nslow=\n",
    )
    .unwrap();
    assert_eq!((read.slow_count, read.slow_ms, read.slows.len()), (2, 0, 1));
    assert_eq!((read.slows[0].length_ms(), read.slows[0].frames), (4_000, 60));
}

/// As [`what_a_frame_costs`], with the look at the frame rate behind it.
#[test]
#[ignore = "a measurement, not a check"]
fn what_a_look_at_the_frame_rate_costs() {
    for us in [8_300u64, 66_600] {
        for look in [false, true, false, true] {
            let rec = Recorder::new();
            let frames = 5_000_000u32;
            let began = Instant::now();
            let mut at = Duration::ZERO;
            for _ in 0..frames {
                add(Counter::Draws, 4_000);
                at += Duration::from_micros(us);
                let now = snapshot();
                std::hint::black_box(rec.frame(at, us as u32, &now, Gauges::default));
                if look {
                    std::hint::black_box(rec.slow_look(at, &now, Gauges::default));
                }
            }
            let ns = began.elapsed().as_nanos() as f64 / f64::from(frames);
            println!("{us} us frames, {}: {ns:.1} ns a frame", if look { "with the look" } else { "without" });
        }
    }
}
