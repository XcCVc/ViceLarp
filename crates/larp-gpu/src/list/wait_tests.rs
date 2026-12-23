use std::mem::transmute;
use std::ptr::null;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC,
    D3D12_COMPARISON_FUNC_EQUAL,
};

use super::{
    ALLOCATOR_IIDS, LIST_FUNCTIONS, LIST_IIDS, List, NEWER_LIST_FUNCTIONS, Object, PAGEABLE_IIDS,
    S_OK, This, Written, close, create_allocator, defer_write, new_list,
};
use crate::host::wait_test_support::{QueueGate, adapter_name, queue_state};
use crate::host::{Host, host, late};
use crate::queue::{
    Plane, Releaser, TEST_LOCK as QUEUE_TESTS, release_held, release_held_at_present_with,
};
use crate::queues::{COMPUTE, GRAPHICS, for_kind};

const DIRECT: u32 = D3D12_COMMAND_LIST_TYPE_DIRECT.0 as u32;
const COMPUTE_KIND: u32 = D3D12_COMMAND_LIST_TYPE_COMPUTE.0 as u32;
const EQUAL: u32 = D3D12_COMPARISON_FUNC_EQUAL.0 as u32;
const TIMEOUT: Duration = Duration::from_secs(5);

struct GuestObject(This);

impl GuestObject {
    fn slot(&self, index: usize) -> *const () {
        // SAFETY: this wrapper owns a live COM object; its vtable pointer is
        // valid, and each caller supplies a slot in the interface table under test.
        unsafe { *(*self.0).table().add(index) }
    }

    fn queue_slot(&self, legacy: usize) -> *const () {
        self.slot(legacy + if crate::device::newer() { 2 } else { 0 })
    }
}

impl Drop for GuestObject {
    fn drop(&mut self) {
        // SAFETY: this wrapper still owns a live COM object; slot 2 is
        // IUnknown::Release in the interface table and has this signature.
        let release: extern "system" fn(This) -> u32 = unsafe { transmute(self.slot(2)) };
        release(self.0);
    }
}

fn queue(kind: u32) -> GuestObject {
    let desc = D3D12_COMMAND_QUEUE_DESC {
        Type: if kind == COMPUTE_KIND {
            D3D12_COMMAND_LIST_TYPE_COMPUTE
        } else {
            D3D12_COMMAND_LIST_TYPE_DIRECT
        },
        ..Default::default()
    };
    let mut result = null();
    assert_eq!(
        crate::queue::create(
            null(),
            (&raw const desc).cast(),
            &PAGEABLE_IIDS[0],
            &mut result,
        ),
        S_OK
    );
    GuestObject(result)
}

fn fence() -> GuestObject {
    let mut result = null();
    assert_eq!(
        crate::fence::create(null(), 0, 0, &crate::fence::FENCE_IIDS[0], &mut result),
        S_OK
    );
    GuestObject(result)
}

fn completed(fence: &GuestObject) -> u64 {
    // SAFETY: `fence` is a live fence object built by this module; slot 8 is
    // GetCompletedValue in the vtable layout under test, and the transmuted
    // signature matches that method.
    let get_completed_value: extern "system" fn(This) -> u64 = unsafe { transmute(fence.slot(8)) };
    get_completed_value(fence.0)
}

fn queue_wait(queue: &GuestObject, fence: &GuestObject, value: u64) {
    // SAFETY: `queue` is a live queue object built by this module; slot 15 is
    // QueueWait in the vtable layout under test, and the transmuted signature
    // matches that method.
    let wait: extern "system" fn(This, This, u64) -> i32 =
        unsafe { transmute(queue.queue_slot(15)) };
    assert_eq!(wait(queue.0, fence.0, value), S_OK);
}

fn queue_signal(queue: &GuestObject, fence: &GuestObject, value: u64) {
    // SAFETY: `queue` is a live queue object built by this module; slot 14 is
    // QueueSignal in the vtable layout under test, and the transmuted
    // signature matches that method.
    let signal: extern "system" fn(This, This, u64) -> i32 =
        unsafe { transmute(queue.queue_slot(14)) };
    assert_eq!(signal(queue.0, fence.0, value), S_OK);
}

fn fence_signal(fence: &GuestObject, value: u64) {
    // SAFETY: `fence` is a live fence object built by this module; slot 10 is
    // Signal in the vtable layout under test, and the transmuted signature
    // matches that method.
    let signal: extern "system" fn(This, u64) -> i32 = unsafe { transmute(fence.slot(10)) };
    assert_eq!(signal(fence.0, value), S_OK);
}

fn present_x(queue: &GuestObject) {
    // SAFETY: `queue` is a live queue object built by this module; slot 30 is
    // PresentX in the vtable layout under test, and the transmuted signature
    // matches that method.
    let present: extern "system" fn(This, u32, *const Plane, *const u8) -> i32 =
        unsafe { transmute(queue.queue_slot(30)) };
    assert_eq!(present(queue.0, 0, null(), null()), S_OK);
}

fn list(kind: u32, newer: bool) -> GuestObject {
    let mut allocator = null();
    assert_eq!(
        create_allocator(null(), kind, &ALLOCATOR_IIDS[0], &mut allocator),
        S_OK
    );
    let allocator = GuestObject(allocator);
    let mut result = null();
    assert_eq!(
        new_list(kind, allocator.0, null(), &LIST_IIDS[0], &mut result),
        S_OK
    );
    // SAFETY: new_list returned a live List owned by this test; it selects
    // the guest interface before the object is shared with any other caller.
    unsafe {
        (*result.cast_mut().cast::<List>()).object = Object::new(if newer {
            &NEWER_LIST_FUNCTIONS
        } else {
            &LIST_FUNCTIONS
        });
    }
    crate::object::add_ref(result);
    assert!(super::host_list(result).is_some());
    GuestObject(result)
}

fn submit(queue: &GuestObject, list: &GuestObject) {
    assert_eq!(close(list.0), S_OK);
    // SAFETY: queue is a live command queue; slot 10 is ExecuteCommandLists
    // in its vtable, and the function signature matches that method.
    let execute: extern "system" fn(This, u32, *const This) = unsafe { transmute(queue.slot(10)) };
    execute(queue.0, 1, &list.0);
}

struct GuestWords {
    word: AtomicU64,
    count: AtomicU64,
}

impl GuestWords {
    const fn new(word: u64) -> Self {
        Self {
            word: AtomicU64::new(word),
            count: AtomicU64::new(0),
        }
    }

    fn address(&self) -> u64 {
        self.word.as_ptr() as u64
    }

    fn count(&self) -> u64 {
        self.count.load(Ordering::Acquire)
    }

    fn increment_after(&'static self, list: &GuestObject) {
        static ONE: u64 = 1;
        defer_write(
            list.0,
            self.count.as_ptr() as u64,
            Written::Add((&raw const ONE) as usize),
            8,
        );
    }
}

fn submit_wait32(
    queue: &GuestObject,
    kind: u32,
    newer: bool,
    words: &'static GuestWords,
    mask: u32,
) {
    let list = list(kind, newer);
    // SAFETY: list() installed the matching legacy/newer guest table; slot 71
    // or 73 is its 32-bit memory-wait method with this signature.
    let wait: extern "system" fn(This, u64, u32, u32, u32, u32) =
        unsafe { transmute(list.slot(if newer { 73 } else { 71 })) };
    wait(list.0, words.address(), EQUAL, 1, mask, 0);
    words.increment_after(&list);
    submit(queue, &list);
}

fn pump() {
    release_held(Releaser::Queue);
}

fn check_runs_once(host: &Host, words: &GuestWords, case: &str) {
    let deadline = Instant::now() + TIMEOUT;
    while words.count() == 0 && Instant::now() < deadline {
        pump();
        sleep(Duration::from_millis(1));
    }
    assert_eq!(words.count(), 1, "{case}");
    let signalled = queue_state(host, GRAPHICS).signalled;
    pump();
    assert_eq!(
        queue_state(host, GRAPHICS).signalled,
        signalled,
        "{case}: repeat poll"
    );
    assert_eq!(words.count(), 1, "{case}: repeat poll");
    println!("{case}: guest counter 1 after the command and after a repeat poll");
}

fn check_held(host: &Host, words: &GuestWords, signalled: u64, case: &str) {
    pump();
    assert_eq!(words.count(), 0, "{case}");
    assert_eq!(
        queue_state(host, GRAPHICS).signalled,
        signalled,
        "{case}: consumer submitted"
    );
    println!("{case}: guest counter 0 after processing ready work");
}

fn check_gpu_producer(host: &Host, consumer: &GuestObject) {
    // The relay can retain these addresses until completion, including
    // when an assertion fails on the test thread.
    static WORDS: GuestWords = GuestWords::new(0x0001_0000);

    let producer = queue(COMPUTE_KIND);
    let producer_list = list(COMPUTE_KIND, false);
    let graphics_before = queue_state(host, GRAPHICS).signalled;
    submit_wait32(consumer, DIRECT, false, &WORDS, 0xffff);
    check_held(
        host,
        &WORDS,
        graphics_before,
        "cross-queue wait before the producer",
    );

    // SAFETY: producer_list is a live command list; slot 69 is the guest
    // Write32 method, whose signature matches this function pointer.
    let write: extern "system" fn(This, u64, u32, u32, u32) =
        unsafe { transmute(producer_list.slot(69)) };
    write(producer_list.0, WORDS.address(), 0x1234_0001, 0, 0);

    let compute_before = queue_state(host, COMPUTE).signalled;
    let gate = QueueGate::new(host, COMPUTE, TIMEOUT);
    submit(&producer, &producer_list);

    let compute = queue_state(host, COMPUTE);
    let graphics = queue_state(host, GRAPHICS);
    assert!(
        compute.signalled > compute_before,
        "producer was not submitted"
    );
    assert!(
        graphics.signalled > graphics_before,
        "pending masked write did not release the consumer"
    );
    assert!(
        compute_before < graphics.waited_for_other
            && graphics.waited_for_other <= compute.signalled,
        "consumer did not wait for the producer's fence: {compute:?}, {graphics:?}",
    );
    assert!(
        compute.completed < graphics.waited_for_other,
        "producer finished before the gate opened"
    );
    assert!(
        graphics.completed < graphics.signalled,
        "consumer finished while the gate was closed"
    );
    assert_eq!(WORDS.count(), 0, "consumer ran while the gate was closed");
    assert!(
        gate.is_closed(),
        "the test gate timed out during submission"
    );
    println!(
        "cross-queue wait: producer and consumer submitted, guest counter 0 with producer held"
    );

    drop(gate);
    check_runs_once(host, &WORDS, "cross-queue wait after producer completion");
}

#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers and two host queues"]
fn wait32_mask_on_guest_queues() {
    let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(host) = host() else {
        println!("skipping: no D3D12 device with enhanced barriers");
        return;
    };
    println!("D3D12 adapter: {}", adapter_name(host));
    assert!(late(), "test requires deferred submissions");
    assert_eq!(
        for_kind(COMPUTE_KIND),
        COMPUTE,
        "test requires separate host queues"
    );
    let consumer = queue(DIRECT);

    static LEGACY: GuestWords = GuestWords::new(0xabcd_0001);
    static NEWER: GuestWords = GuestWords::new(0xabcd_0001);
    submit_wait32(&consumer, DIRECT, false, &LEGACY, 0xffff);
    check_runs_once(host, &LEGACY, "legacy table masked EQUAL");
    submit_wait32(&consumer, DIRECT, true, &NEWER, 0xffff);
    check_runs_once(host, &NEWER, "newer table masked EQUAL");

    static CPU_PUBLISHED: GuestWords = GuestWords::new(0x0001_0000);
    let before = queue_state(host, GRAPHICS).signalled;
    submit_wait32(&consumer, DIRECT, false, &CPU_PUBLISHED, 0xffff);
    check_held(
        host,
        &CPU_PUBLISHED,
        before,
        "masked EQUAL with only high bits set",
    );
    CPU_PUBLISHED.word.store(0x1234_0001, Ordering::Release);
    check_runs_once(host, &CPU_PUBLISHED, "masked EQUAL after CPU publication");

    static WIDE: GuestWords = GuestWords::new(0x0000_0002_0000_0001);
    let wide_list = list(DIRECT, false);
    // SAFETY: wide_list is a live legacy guest command list; slot 72 is its
    // 64-bit memory-wait method, whose signature matches this function pointer.
    let wait: extern "system" fn(This, u64, u32, u64, u32) =
        unsafe { transmute(wide_list.slot(72)) };
    let reference = 0x0000_0001_0000_0001;
    wait(wide_list.0, WIDE.address(), EQUAL, reference, 0);
    WIDE.increment_after(&wide_list);
    let before = queue_state(host, GRAPHICS).signalled;
    submit(&consumer, &wide_list);
    check_held(host, &WIDE, before, "64-bit EQUAL with differing high bits");
    WIDE.word.store(reference, Ordering::Release);
    check_runs_once(host, &WIDE, "64-bit EQUAL after exact CPU publication");

    check_gpu_producer(host, &consumer);

    static ZERO_MASK: GuestWords = GuestWords::new(0xffff_ffff);
    let before = queue_state(host, GRAPHICS).signalled;
    submit_wait32(&consumer, DIRECT, false, &ZERO_MASK, 0);
    check_held(
        host,
        &ZERO_MASK,
        before,
        "zero mask with a nonzero reference",
    );
}

#[test]
fn present_x_keeps_other_fence_waits() {
    let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let observed = [(COMPUTE_KIND, "different kinds"), (DIRECT, "same kind")].map(|(consumer_kind, case)| {
        let producer = fence();
        let done = fence();
        let progress = fence();
        let presenting = queue(DIRECT);
        let consumer = queue(consumer_kind);
        let independent = queue(DIRECT);
        assert_eq!((completed(&producer), completed(&done)), (0, 0));

        queue_wait(&consumer, &producer, 1);
        queue_signal(&consumer, &done, 7);
        present_x(&presenting);
        let first = completed(&done);

        queue_signal(&independent, &progress, 3);
        let between = (completed(&progress), completed(&done));
        present_x(&presenting);
        let second = completed(&done);

        // A present count is not evidence that an unrelated queue's
        // producer has signalled. Keep its wait blocked beyond 120 presents.
        for _ in 0..256 {
            present_x(&presenting);
        }
        let after_many_presents = completed(&done);

        fence_signal(&producer, 1);
        pump();
        let after_producer = completed(&done);
        println!(
            "{case}: done {first} after the first PresentX, {between:?} (progress, done) between presents, done {second} after the second PresentX, {after_many_presents} after 256 more presents, done {after_producer} after Signal(F, 1)"
        );
        (first, between, second, after_many_presents, after_producer)
    });
    assert_eq!(observed, [(0, (3, 0), 0, 0, 7); 2]);
}

#[test]
fn present_x_overrides_only_its_own_wait() {
    let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let producer = fence();
    let presenting_done = fence();
    let consumer_done = fence();
    let progress = fence();
    let presenting = queue(DIRECT);
    let consumer = queue(COMPUTE_KIND);
    let following = queue(DIRECT);

    // Visit this queue before the presenter releases its signal. It can
    // make progress once the pass revisits its now-satisfied wait.
    queue_wait(&following, &presenting_done, 5);
    queue_signal(&following, &progress, 3);
    queue_wait(&presenting, &producer, 1);
    queue_wait(&consumer, &producer, 1);
    queue_signal(&presenting, &presenting_done, 5);
    queue_signal(&consumer, &consumer_done, 7);
    assert_eq!(
        (completed(&presenting_done), completed(&consumer_done)),
        (0, 0)
    );

    present_x(&presenting);
    let after_present = (completed(&presenting_done), completed(&consumer_done));
    let progress_at_present = completed(&progress);
    assert_eq!(completed(&producer), 0);
    fence_signal(&producer, 1);
    let after_producer = (completed(&presenting_done), completed(&consumer_done));
    println!(
        "(presenting, consumer): {after_present:?} after PresentX with progress {progress_at_present}, {after_producer:?} after Signal(F, 1)"
    );
    assert_eq!(after_present, (5, 0));
    assert_eq!(progress_at_present, 3);
    assert_eq!(after_producer, (5, 7));
}

#[test]
fn present_x_late_pass_runs_ready_producer_first() {
    let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let gate = fence();
    let ready = fence();
    let consumer = queue(DIRECT);
    let producer = queue(COMPUTE_KIND);

    // Visit the consumer first. Its signal overwrites the producer's
    // signal only if the producer was released before the consumer.
    queue_wait(&consumer, &ready, 1);
    queue_signal(&consumer, &ready, 2);
    queue_wait(&producer, &gate, 1);
    queue_signal(&producer, &ready, 1);
    assert_eq!(completed(&ready), 0);

    release_held_at_present_with(consumer.0, true, || crate::fence::set(gate.0, 1));

    // Normally both signals complete inline. If a hardware test left
    // flights to settle, wait for their deferred signals before reading.
    if completed(&ready) < 2 {
        crate::host::settle_for_fence();
    }
    let observed = completed(&ready);
    println!("late=true: guest fence {observed}");
    assert_eq!(observed, 2);
}

#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers"]
fn present_x_keeps_other_address_wait() {
    let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(host) = host() else {
        println!("skipping: no D3D12 device with enhanced barriers");
        return;
    };
    println!("D3D12 adapter: {}", adapter_name(host));
    static WORDS: GuestWords = GuestWords::new(0);
    let progress = fence();
    let presenting = queue(DIRECT);
    let consumer = queue(COMPUTE_KIND);
    let independent = queue(DIRECT);
    submit_wait32(&consumer, COMPUTE_KIND, false, &WORDS, u32::MAX);

    // Complete work actually submitted so an early release cannot be hidden
    // by the time the GPU and host relay take to run it.
    let read_count = || {
        crate::host::settle_for_fence();
        WORDS.count()
    };
    let host_queue = if late() {
        for_kind(COMPUTE_KIND)
    } else {
        GRAPHICS
    };
    let submissions = || queue_state(host, host_queue).signalled;
    let before = read_count();
    let before_submissions = submissions();
    present_x(&presenting);
    let first = read_count();
    let first_submissions = submissions();
    queue_signal(&independent, &progress, 3);
    let between = (read_count(), completed(&progress));
    present_x(&presenting);
    let second = read_count();
    let second_submissions = submissions();

    WORDS.word.store(1, Ordering::Release);
    let deadline = Instant::now() + TIMEOUT;
    while WORDS.count() == 0 && Instant::now() < deadline {
        sleep(Duration::from_millis(1));
    }
    let after_write = WORDS.count();
    pump();
    let after_recheck = read_count();
    println!(
        "guest counter: {before} before PresentX, {first} after the first PresentX, {} at independent progress {}, {second} after the second PresentX, {after_write} after publication, {after_recheck} after a repeat poll",
        between.0, between.1
    );
    assert_eq!(
        (before, first, between, second, after_write, after_recheck),
        (0, 0, (0, 3), 0, 1, 1)
    );
    assert_eq!(
        (first_submissions, second_submissions),
        (before_submissions, before_submissions)
    );
}

#[test]
fn masks_the_observed_word_only() {
    let word = 0x0000_0002_ABCD_0001_u64;
    use super::ValueWait;

    let wait = ValueWait {
        address: std::ptr::from_ref(&word) as u64,
        comparison: 3,
        reference: 1,
        mask: Some(0xffff),
    };
    assert!(wait.met());
    assert!(wait.holds_for(word));

    let unmasked_reference = ValueWait {
        reference: 0xABCD_0001,
        ..wait
    };
    assert!(!unmasked_reference.met());
    assert!(!unmasked_reference.holds_for(word));

    let zero_mask = ValueWait {
        mask: Some(0),
        ..wait
    };
    assert!(!zero_mask.holds_for(u64::MAX));
    let zero_reference = ValueWait {
        reference: 0,
        ..zero_mask
    };
    assert!(zero_reference.holds_for(u64::MAX));
}

#[test]
fn now_reports_the_current_value() {
    use super::ValueWait;

    let word = 0x0000_0002_ABCD_0001_u64;
    let wait = ValueWait {
        address: std::ptr::from_ref(&word) as u64,
        comparison: 7,
        reference: word,
        mask: None,
    };
    assert_eq!(wait.now(), Some(word));
}

#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers"]
fn the_titles_submissions_are_timed_by_stage() {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

    use crate::submitzones::{Place, looked_through, timed};
    let name = "the_titles_submissions_are_timed_by_stage";
    crate::host::alone_in_process::alone(module_path!(), name, &[("LARP_CARD_TIMES", "1")], || {
        let Some(host) = host() else {
            eprintln!("skipped: no host GPU here");
            return;
        };
        println!("D3D12 adapter: {}", adapter_name(host));
        assert!(late(), "test requires deferred submissions");
        let queue = queue(DIRECT);
        let before = timed(Place::Execute);
        submit(&queue, &list(DIRECT, false));
        let after = timed(Place::Execute);
        assert_eq!(after.0 - before.0, 1, "one call of the title's, one submission in the line");
        assert!(after.1 > before.1, "the host's execute took no time");

        // Two ranges of a buffer that shaders write, in the air while a list refreshes the buffer.
        let bytes = 1 << 18;
        // SAFETY: memory of the test's own, for the rest of its process.
        let at = unsafe { VirtualAlloc(null(), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(at, 0);
        crate::shadow::register(at, at as u64, bytes as u64);
        let copy = crate::shadow::find(at as u64, 4096).expect("a copy of the buffer");
        let ask = crate::askwhy::Ask::sized(crate::askwhy::Who::TableUav, 4096);
        let gate = QueueGate::new(host, GRAPHICS, TIMEOUT);
        for (declared, refreshed) in [(2, 0), (0, 3)] {
            let next = list(DIRECT, false);
            let to = crate::list::host_list(next.0).expect("a host list");
            for i in 0..declared {
                copy.gpu_writes(to, at as u64 + i * 0x1_0000, 4096);
            }
            for i in 0..refreshed {
                copy.refresh(to, at as u64 + 0x2_0000 + i * 0x4000, 4096, ask);
            }
            submit(&queue, &next);
        }
        assert!(gate.is_closed(), "the test gate timed out during submission");
        let l = looked_through();
        assert_eq!((l.writes, l.refreshes), (2, 3));
        assert_eq!((l.in_the_air, l.pending, l.most_pending), (2, 6, 2));

        // A refresh of bytes a flight writes, of memory whose writes nobody notes: the flights are
        // settled, and the line says why and for how long.
        crate::shadow::BETWEEN_LOOKS.set(Some(Box::new(move || {
            sleep(Duration::from_millis(20));
            drop(gate);
        })));
        let next = list(DIRECT, false);
        copy.refresh(crate::list::host_list(next.0).expect("a host list"), at as u64, 4096, ask);
        submit(&queue, &next);
        let line = crate::submitzones::by_stage(1.0);
        println!("{line}");
        assert!(line.contains("not write-watched 1 times, "), "{line}");
        assert!(line.contains("no snapshot 0 times, 0.00 (0.00)"), "{line}");
    });
}

/// A page of the write watch.
const PAGE: u64 = 1 << 16;
/// What the card writes in the tests below, and what the title does.
const CARD: u32 = 0x1234_5678;
const TITLE: u32 = 0x5566_7788;

/// Title memory of the test's own, for the rest of its process, whose writes the kernel notes, with
/// a buffer over all of it.
fn watched_memory(bytes: u64) -> u64 {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
    const MEM_WRITE_WATCH: u32 = 0x0020_0000;
    // SAFETY: no memory of anyone else's.
    let at = unsafe { VirtualAlloc(null(), bytes as usize, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE) };
    assert!(!at.is_null());
    crate::shadow::register(at as usize, at as u64, bytes);
    at as u64
}

/// The title writes its word at `at`.
fn title_writes(at: u64) {
    // SAFETY: a word of the memory of one of these tests.
    unsafe { (at as *mut u32).write_volatile(TITLE) };
}

/// Submits a list told to write `len` bytes of `copy` at `at`, which writes the card's word at each
/// of `words`, behind a gate of its own.
fn card_writes(
    host: &'static Host,
    queue: &GuestObject,
    copy: &std::sync::Arc<crate::shadow::Shadow>,
    (at, len): (u64, u64),
    words: &[u64],
) -> QueueGate {
    use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList2, D3D12_WRITEBUFFERIMMEDIATE_PARAMETER};
    use windows::core::Interface;

    let gate = QueueGate::new(host, GRAPHICS, TIMEOUT);
    let next = list(DIRECT, false);
    let to = crate::list::host_list(next.0).expect("a host list");
    copy.refresh(to, at, len, crate::askwhy::Ask::sized(crate::askwhy::Who::TableUav, len));
    copy.gpu_writes(to, at, len);
    let to: ID3D12GraphicsCommandList2 = to.list.cast().expect("a list that writes numbers");
    let numbers: Vec<_> =
        words.iter().map(|&at| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: copy.gpu(at), Value: CARD }).collect();
    // SAFETY: a recording list; the numbers lie in the copy's buffer.
    unsafe { to.WriteBufferImmediate(numbers.len() as u32, numbers.as_ptr(), None) };
    submit(queue, &next);
    gate
}

/// Submits a list that reads `len` bytes of each of `copies` at an address.
fn card_reads(queue: &GuestObject, copies: &[(&std::sync::Arc<crate::shadow::Shadow>, u64, u64)]) {
    let next = list(DIRECT, false);
    let to = crate::list::host_list(next.0).expect("a host list");
    for &(copy, at, len) in copies {
        copy.refresh(to, at, len, crate::askwhy::Ask::sized(crate::askwhy::Who::TableUav, len));
    }
    submit(queue, &next);
}

/// Waits for `there`; whether it came.
fn comes(there: impl Fn() -> bool) -> bool {
    let until = Instant::now() + TIMEOUT;
    while !there() && Instant::now() < until {
        sleep(Duration::from_millis(1));
    }
    there()
}

/// The words `copy` holds at `at`.
fn held<const N: usize>(copy: &crate::shadow::Shadow, at: [u64; N]) -> [u32; N] {
    at.map(|at| u32::from_ne_bytes(copy.held_for_test(at, 4).try_into().unwrap()))
}

/// Four pages of title memory with two copies: one of a buffer over the first three, which shaders
/// write, and one of a buffer over all, which they read. Both hold the memory as it is now, and
/// nothing counts as written since: the title wrote it before, so that reading it for the first
/// time brings in no page the kernel would report.
fn two_copies(queue: &GuestObject) -> (u64, [std::sync::Arc<crate::shadow::Shadow>; 2]) {
    let at = watched_memory(4 * PAGE);
    // SAFETY: the test's own memory.
    unsafe { std::ptr::write_bytes(at as *mut u8, 0, 4 * PAGE as usize) };
    crate::shadow::register(at as usize + 1, at, 3 * PAGE);
    let copies = [3, 4].map(|pages| crate::shadow::find(at, pages * PAGE).expect("a copy of the buffer"));
    let [written, read] = &copies;
    assert!(!std::sync::Arc::ptr_eq(written, read), "two copies of the memory");
    assert!(!written.carded() && !read.carded(), "copies the processor maps");
    card_reads(queue, &[(written, at, 3 * PAGE), (read, at, 4 * PAGE)]);
    (at, copies)
}

/// A flight writes two pages through one copy of title memory, and the title a word in the first of
/// them. The next submission reads both through another copy, which its plan has the card fill from
/// the first copy. The flight lands before (0) or after (1) the plan is looked through again
/// (`crate::host::AROUND_RECHECK`). What the reader holds then: the title's word, and the card's in
/// both pages; `again` is what the timed line says of second askings.
fn read_through_another_copy(name: &str, moment: usize, again: &str) {
    crate::host::alone_in_process::alone(module_path!(), name, &[("LARP_CARD_TIMES", "1")], || {
        let Some(host) = host() else {
            eprintln!("skipped: no host GPU here");
            return;
        };
        println!("D3D12 adapter: {}", adapter_name(host));
        assert!(late(), "test requires deferred submissions");
        assert!(host.card_ready(), "test requires the card's own copies between buffers");
        let queue = queue(DIRECT);
        let (at, [written, read]) = two_copies(&queue);
        let words = [at, at + 1024, at + PAGE + 1024];
        let flight = card_writes(host, &queue, &written, (at, 2 * PAGE), &words[1..]);
        title_writes(at);
        let landed = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = landed.clone();
        crate::host::AROUND_RECHECK.with(|h| {
            h[moment].set(Some(Box::new(move || {
                drop(flight);
                seen.set(comes(|| !crate::host::in_the_air(at as usize, 2 * PAGE as usize)));
            })));
        });
        card_reads(&queue, &[(&read, at, 2 * PAGE)]);
        assert!(landed.get(), "the flight did not land where this test needs it");
        assert!(comes(|| written.pending_ranges() + read.pending_ranges() == 0));
        let line = crate::submitzones::by_stage(1.0);
        println!("{line}");
        assert_eq!(held(&read, words), [TITLE, CARD, CARD]);
        assert!(line.contains(again), "{line}");
    });
}

/// The flight lands after the title's word took the card's copy off the plan: nothing blocks the
/// submission any more, and the reader's refresh is told of the page only the card wrote.
#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers"]
fn a_flight_that_lands_under_a_dropped_plan_is_read_whole() {
    let name = "a_flight_that_lands_under_a_dropped_plan_is_read_whole";
    read_through_another_copy(name, 1, "taken off the card's plan 1 times");
}

/// The flight lands before the plan is looked through again: the card's copy stays on the plan, and
/// the copy it reads has the title's word by then.
#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers"]
fn a_flight_that_lands_under_the_plan_leaves_no_title_bytes_behind() {
    let name = "a_flight_that_lands_under_the_plan_leaves_no_title_bytes_behind";
    read_through_another_copy(name, 0, "taken off the card's plan 0 times");
}

/// Flights write two ranges of a copy, and the next submission reads both and what lies between them
/// through another copy: the two on the card. The title's bytes between them go into the copy that is
/// read, and not into the written one, which no list reads there; it has them once one does.
#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers"]
fn a_copy_the_card_reads_in_the_air_is_not_refreshed_between_the_ranges() {
    let name = "a_copy_the_card_reads_in_the_air_is_not_refreshed_between_the_ranges";
    crate::host::alone_in_process::alone(module_path!(), name, &[("LARP_CARD_TIMES", "1")], || {
        let Some(host) = host() else {
            eprintln!("skipped: no host GPU here");
            return;
        };
        println!("D3D12 adapter: {}", adapter_name(host));
        assert!(late(), "test requires deferred submissions");
        assert!(host.card_ready(), "test requires the card's own copies between buffers");
        let queue = queue(DIRECT);
        let (at, [written, read]) = two_copies(&queue);
        let (between, last) = (at + PAGE, at + 2 * PAGE);
        let flights = [at, last].map(|at| card_writes(host, &queue, &written, (at, PAGE), &[at + 1024]));
        title_writes(between);
        card_reads(&queue, &[(&read, at, 3 * PAGE)]);
        assert!(flights.iter().all(QueueGate::is_closed), "the submission waited for the flights");
        let line = crate::submitzones::by_stage(1.0);
        assert!(line.contains("taken off the card's plan 0 times"), "{line}");
        assert_eq!(held(&read, [between]), [TITLE]);
        assert_eq!(held(&written, [between]), [0], "title bytes that no list reads there");
        drop(flights);
        assert!(comes(|| written.pending_ranges() + read.pending_ranges() == 0));
        assert_eq!(held(&read, [at + 1024, between, last + 1024]), [CARD, TITLE, CARD]);
        card_reads(&queue, &[(&written, between, PAGE)]);
        assert_eq!(held(&written, [at + 1024, between, last + 1024]), [CARD, TITLE, CARD]);
    });
}

/// A flight lands while the next submission puts the title's bytes in beside what it writes, and
/// takes the copy's snapshot with it. The submission goes on: it does not wait for the flight
/// behind it, which has nothing to do with the range, and both the card's bytes and the title's
/// are in the copy and in title memory.
#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers"]
fn a_flight_that_lands_under_the_merge_makes_no_submission_wait() {
    let name = "a_flight_that_lands_under_the_merge_makes_no_submission_wait";
    crate::host::alone_in_process::alone(module_path!(), name, &[], || {
        let Some(host) = host() else {
            eprintln!("skipped: no host GPU here");
            return;
        };
        println!("D3D12 adapter: {}", adapter_name(host));
        assert!(late(), "test requires deferred submissions");
        let queue = queue(DIRECT);
        let [at, elsewhere] = [(); 2].map(|()| watched_memory(4 * PAGE));
        let [copy, other] = [at, elsewhere].map(|at| crate::shadow::find(at, 4096).expect("a copy of the buffer"));
        assert!(!copy.carded(), "a copy with a snapshot");
        let first = card_writes(host, &queue, &copy, (at, 4096), &[at + 1024]);
        let behind = card_writes(host, &queue, &other, (elsewhere, 4096), &[elsewhere + 1024]);
        assert_eq!(copy.pending_ranges(), 1);
        title_writes(at);
        let gone = std::rc::Rc::new(std::cell::Cell::new(false));
        crate::shadow::BETWEEN_LOOKS.set(Some(Box::new({
            let (gone, copy) = (gone.clone(), copy.clone());
            move || {
                drop(first);
                gone.set(comes(|| copy.pending_ranges() == 0));
            }
        })));
        card_reads(&queue, &[(&copy, at, 4096)]);
        assert!(gone.get(), "the flight did not land between the merge's looks");
        assert!(behind.is_closed(), "the submission waited for a flight that writes elsewhere");
        let settles = crate::shadow::MERGE_SETTLES.each_ref().map(|n| n.load(Ordering::Relaxed));
        assert_eq!(settles, [0; 4]);
        assert_eq!(held(&copy, [at, at + 1024]), [TITLE, CARD]);
        // SAFETY: the test's own memory.
        assert_eq!([at, at + 1024].map(|at| unsafe { (at as *const u32).read_volatile() }), [TITLE, CARD]);
        drop(behind);
    });
}

/// Two flights write one copy: the first two pages, and a third. The title writes a word in the
/// first page and one in the third. The next submission reads the first two through another copy,
/// from the card by its plan, and the third through the written copy. The first flight lands after
/// the title's word took that step off the plan, the second while the title's bytes go in beside
/// it. The reading copy holds the page only the card wrote all the same, with nothing waited for.
#[test]
#[ignore = "requires a D3D12 adapter with enhanced barriers"]
fn a_landing_under_the_merge_is_read_through_another_copy() {
    let name = "a_landing_under_the_merge_is_read_through_another_copy";
    crate::host::alone_in_process::alone(module_path!(), name, &[("LARP_CARD_TIMES", "1")], || {
        let Some(host) = host() else {
            eprintln!("skipped: no host GPU here");
            return;
        };
        println!("D3D12 adapter: {}", adapter_name(host));
        assert!(late(), "test requires deferred submissions");
        assert!(host.card_ready(), "test requires the card's own copies between buffers");
        let queue = queue(DIRECT);
        let (at, [written, read]) = two_copies(&queue);
        let third = at + 2 * PAGE;
        let words = [at, at + 1024, at + PAGE + 1024];
        let first = card_writes(host, &queue, &written, (at, 2 * PAGE), &words[1..]);
        let second = card_writes(host, &queue, &written, (third, PAGE), &[third + 1024]);
        title_writes(at);
        title_writes(third);
        let landed = std::rc::Rc::new(std::cell::Cell::new([false; 2]));
        let seen = landed.clone();
        crate::host::AROUND_RECHECK.with(|h| {
            h[1].set(Some(Box::new(move || {
                drop(first);
                let there = comes(|| !crate::host::in_the_air(at as usize, 2 * PAGE as usize));
                seen.set([there, seen.get()[1]]);
            })));
        });
        crate::shadow::BETWEEN_LOOKS.set(Some(Box::new({
            let (seen, copy) = (landed.clone(), written.clone());
            move || {
                drop(second);
                seen.set([seen.get()[0], comes(|| copy.pending_ranges() == 0)]);
            }
        })));
        card_reads(&queue, &[(&read, at, 2 * PAGE), (&written, third, PAGE)]);
        assert_eq!(landed.get(), [true; 2], "the flights did not land where this test needs them");
        assert!(comes(|| written.pending_ranges() + read.pending_ranges() == 0));
        let line = crate::submitzones::by_stage(1.0);
        println!("{line}");
        assert_eq!(held(&read, words), [TITLE, CARD, CARD]);
        assert_eq!(held(&written, [third, third + 1024]), [TITLE, CARD]);
        assert!(line.contains("no snapshot 0 times"), "{line}");
        assert!(line.contains("going in 1 times"), "{line}");
    });
}
