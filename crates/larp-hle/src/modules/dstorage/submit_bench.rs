#[test]
#[ignore = "scheduler benchmark; run alone in release mode with --nocapture"]
fn benchmark_submit_capacity_with_real_commands() {
    use std::hint::black_box;
    use std::time::Instant;
    for (batch, rounds) in [(1usize, 2000usize), (64, 2000), (4095, 300)] {
        let scheduler = Scheduler {
            lanes: Mutex::new(test_lanes(32 << 20)),
            work: Condvar::new(),
            finished: Condvar::new(),
            workers_started: AtomicUsize::new(1),
        };
        scheduler.lock().lanes.insert(1, Lane::new(0, 4160));
        let mut growth = 0usize;
        let mut submit_ns = Vec::with_capacity(rounds);
        let mut held_ns = Vec::with_capacity(rounds);
        let mut retained = 0;
        for round in 0..rounds + 10 {
            for n in 0..batch {
                let mut lanes = scheduler.lock();
                let lane = lanes.lanes.get_mut(&1).unwrap();
                let capacity = lane.unsubmitted.capacity();
                let mut request = test_req(64 << 10, 0);
                request.tag = black_box((round * batch + n) as u64);
                lane.unsubmitted.push(Command::Read(QueuedRequest::new(request), None));
                if round >= 10 && lane.unsubmitted.capacity() != capacity {
                    growth += 1;
                }
            }
            let mut lanes = scheduler.lock();
            let held = Instant::now();
            let begin = Instant::now();
            lanes.submit(1);
            let submit = begin.elapsed().as_nanos();
            let lane = &lanes.lanes[&1];
            retained = lane.unsubmitted.capacity();
            assert_eq!(lane.reads.len(), batch);
            let duration = held.elapsed().as_nanos();
            drop(lanes);
            scheduler.lock().lanes.get_mut(&1).unwrap().reads.clear();
            if round >= 10 {
                submit_ns.push(submit);
                held_ns.push(duration);
            }
        }
        submit_ns.sort_unstable();
        held_ns.sort_unstable();
        println!("submit_capacity batch={batch} rounds={rounds} command_bytes={} retained_commands={retained} retained_bytes={} vector_growth_events={growth} submit_p50_ns={} submit_p99_ns={} mutex_hold_p50_ns={} mutex_hold_p99_ns={}",
            size_of::<Command>(), retained * size_of::<Command>(), submit_ns[rounds / 2], submit_ns[rounds * 99 / 100], held_ns[rounds / 2], held_ns[rounds * 99 / 100]);
    }
}

/// A burst of streaming, 384 zlib reads of about 1 MiB in runs of eight that continue each other,
/// off a file the system's cache was emptied of, with twelve workers (a PC with 32 GB) under the
/// console's staging limit and under the one such a PC gets while memory is to spare
/// ([`staging_for`]): the time to the last read's end, and the time to half of them.
///
/// `cargo test --release -p larp-hle --lib -- --ignored --nocapture time_a_burst_of_merged_reads`
#[test]
#[ignore = "a measurement; writes a file of some 200 MB; run alone in release mode with --nocapture"]
fn time_a_burst_of_merged_reads() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};
    const READS: usize = 384;
    const WORKERS: usize = 12;
    let plain: Vec<u8> = {
        // Bytes that pack to about a half, as levels of textures do.
        let mut x = 7u64;
        (0..1 << 20)
            .map(|i: u32| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                if i % 16 < 7 { (x >> 40) as u8 } else { (i >> 8) as u8 }
            })
            .collect()
    };
    let mut packer = libdeflater::Compressor::new(libdeflater::CompressionLvl::default());
    let mut packed = vec![0u8; packer.zlib_compress_bound(plain.len())];
    let len = packer.zlib_compress(&plain, &mut packed).unwrap();
    let path = std::env::temp_dir().join(format!("larp-dstorage-burst-{}", std::process::id()));
    {
        use std::io::Write;
        let mut out = std::fs::File::create(&path).unwrap();
        for _ in 0..READS {
            out.write_all(&packed[..len]).unwrap();
        }
        out.sync_all().unwrap();
    }
    let schedulers = [STAGING, staging_for(WORKERS)].map(|limit| {
        let scheduler: &'static Scheduler = Box::leak(Box::new(Scheduler {
            lanes: Mutex::new(test_lanes(limit)),
            work: Condvar::new(),
            finished: Condvar::new(),
            workers_started: AtomicUsize::new(WORKERS),
        }));
        scheduler.lock().lanes.insert(1, Lane::new(0, 4096));
        for _ in 0..WORKERS {
            std::thread::spawn(move || work(scheduler));
        }
        (limit, scheduler)
    });
    let mut destinations = vec![0u8; READS << 20];
    let mut took: [Vec<(Duration, Duration)>; 2] = Default::default();
    for round in 0..9 {
        for arm in [round % 2, 1 - round % 2] {
            let (_, scheduler) = schedulers[arm];
            // Opened with no buffering and no other handle, a file loses its cached pages.
            drop(std::fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(&path).unwrap());
            let handle = std::fs::File::open(&path).unwrap();
            let file = Instance::create(Object::new("dstorage file", &FILE_VTABLE), File::new(handle, Some(false), None));
            let requests: Vec<Request> = destinations
                .chunks_exact_mut(1 << 20)
                .enumerate()
                .map(|(i, out)| {
                    // Runs of eight, the runs out of order.
                    let at = (i / 8 * 29 % (READS / 8)) * 8 + i % 8;
                    Request {
                        options: ZLIB,
                        destination: out.as_mut_ptr().cast(),
                        source: file.cast_const().cast(),
                        offset: (at * len) as u64,
                        source_size: len as u32,
                        destination_size: 1 << 20,
                        ..test_req(0, 0)
                    }
                })
                .collect();
            let began = Instant::now();
            let mut lanes = scheduler.lock();
            let lane = lanes.lanes.get_mut(&1).unwrap();
            lane.unsubmitted.extend(requests.into_iter().map(|r| Command::Read(QueuedRequest::new(r), Some(Destination::Title))));
            lanes.submit(1);
            scheduler.work.notify_all();
            let left = |lanes: &Lanes| lanes.lanes[&1].reads.len() + lanes.lanes[&1].running.len();
            let mut half = None;
            while left(&lanes) > 0 {
                lanes = scheduler.finished.wait(lanes).unwrap();
                if half.is_none() && left(&lanes) <= READS / 2 {
                    half = Some(began.elapsed());
                }
            }
            let whole = began.elapsed();
            assert!(lanes.lanes[&1].failures.is_empty(), "{:x?}", lanes.lanes[&1].failures);
            drop(lanes);
            assert!(destinations.chunks_exact(1 << 20).all(|out| out == plain));
            destinations.fill(0);
            release::<File>(file.cast());
            if round > 0 {
                took[arm].push((whole, half.unwrap_or(whole)));
            }
        }
    }
    for (arm, (limit, _)) in schedulers.iter().enumerate() {
        let mut whole: Vec<_> = took[arm].iter().map(|t| t.0.as_micros()).collect();
        let mut half: Vec<_> = took[arm].iter().map(|t| t.1.as_micros()).collect();
        whole.sort_unstable();
        half.sort_unstable();
        println!(
            "MERGED BURST staging {} MiB, {WORKERS} workers, {READS} reads of {} KiB | whole median {} us ({} to {}) | half of them median {} us ({} to {})",
            limit >> 20, len >> 10, whole[4], whole[0], whole[7], half[4], half[0], half[7]
        );
    }
    let _ = std::fs::remove_file(&path);
}
