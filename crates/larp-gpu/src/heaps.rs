//! Host buffers cut from heaps of ours, for the buffers a frame makes and
//! lets go.
//!
//! A committed buffer is an allocation of the graphics kernel's on
//! Microsoft's runtime (`crate::made`): made and freed every frame by the
//! hundred, they keep the card at paging work. A placed buffer is a piece of
//! a heap that stays: making one maps nothing, and letting it go gives its
//! piece back for the next. vkd3d-proton cuts its buffers so by itself.
//!
//! A piece is whole multiples of 64 KiB, the alignment D3D12 places a
//! buffer on; it is given back when the host destroys the buffer, by a
//! private-data object of the buffer's that the host releases then (as
//! `crate::host`'s `Gone`). The layer lets a buffer go only once the
//! submissions that name it have finished (`crate::host::retire`, a list's
//! reset), so a piece is never taken again while the card may use it.
//!
//! What a piece holds when it is taken again is what the buffer before it
//! held: a committed buffer starts zeroed, a placed one does not. So only
//! buffers whose taker writes every byte it reads later are cut here: upload
//! memory the CPU fills, read-back buffers a copy fills, ray tracing's
//! structures, scratch, decoded inputs, instance arrays and compacted sizes
//! (zeroed by their maker), and a list's indirect arguments. Host copies of
//! title memory, which are read where nothing was written, stay committed
//! (the fed graphics heap's is placed over a heap of its own, new and
//! zeroed: `Host::uav_buffer_in_heap`).
//!
//! A piece may also be taken with no buffer in it ([`Tiles`]): the memory
//! that tiles of a reserved buffer are mapped to, ray tracing's structure
//! memory and positions' pool (`crate::sparse`), whose takers write every
//! byte before it is read too.
//!
//! **Heaps go back.** A piece is taken from the fullest heap that has room
//! for it, so that pieces gather in few heaps and the others empty. A heap
//! with every piece free is released, but for one spare of each kind kept
//! empty for the next buffers: made and let go every frame, they would
//! otherwise make and release a heap at the boundary, also while the card's
//! use is past the layer's target, where it stays on a small card. So
//! memory the reserved buffers give back is the card's again, but for one
//! heap. A heap's number stays its own while it lives (pieces name it); a released
//! one's number is taken by the next heap made. Releasing is safe once every
//! piece is free: a buffer's piece is given back when the host destroys the
//! buffer, and a [`Tiles`] only once no tile is mapped to it and no
//! submission may use it.
//!
//! **The lock.** `POOLS` protects the table of heaps and their free pieces.
//! The driver call that makes a heap is made with no lock held; the heap is
//! installed under the lock afterwards, its number looked for again there
//! ([`take`]). A heap is released after the lock is let go ([`put_back`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// A heap's size, and the largest buffer cut from one (larger ones are
/// committed, as before).
const HEAP: u64 = 128 << 20;
const MOST: u64 = 32 << 20;

/// The piece a buffer of `size` bytes takes (whole 64 KiB steps); `None`
/// where it is larger than [`MOST`] (the caller commits it).
fn piece_len(size: u64) -> Option<u64> {
    let len = size.max(1).next_multiple_of(STEP);
    (len <= MOST).then_some(len)
}
/// What a buffer is placed on (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT`).
const STEP: u64 = 64 << 10;

/// Where a buffer's memory is and how it is reached.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    /// The card's memory; shaders may write it.
    Card = 0,
    /// Upload memory, mapped for writing.
    Upload = 1,
    /// Read-back memory.
    ReadBack = 2,
    /// System memory the CPU maps (write-back) and shaders read and write
    /// (`Host::shared_buffer`'s).
    Shared = 3,
}

impl Kind {
    /// Where its heaps lie, for `crate::hostmem`.
    fn place(self) -> crate::hostmem::Place {
        if self == Kind::Card { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc }
    }
}

struct Heap {
    heap: ID3D12Heap,
    free: Free,
}

impl Heap {
    fn empty(&self) -> bool {
        self.free.empty(HEAP)
    }
}

/// A heap's free pieces, apart from the heap (no device needed to test them).
struct Free {
    /// Offset to length, none touching another.
    pieces: BTreeMap<u64, u64>,
    /// Their bytes.
    bytes: u64,
}

impl Free {
    /// A new heap of `size` bytes whose first piece, `len` bytes at 0, is taken.
    fn first_taken(size: u64, len: u64) -> Free {
        let mut pieces = BTreeMap::new();
        if size > len {
            pieces.insert(len, size - len);
        }
        Free {
            pieces,
            bytes: size - len,
        }
    }

    /// A new heap of `size` bytes, every piece free (one made ahead, `make_upload_ahead`).
    fn whole(size: u64) -> Free {
        Free::first_taken(size, 0)
    }

    /// The first free piece at least `len` long: its offset and length.
    fn fit(&self, len: u64) -> Option<(u64, u64)> {
        self.pieces
            .iter()
            .find(|&(_, &n)| n >= len)
            .map(|(&at, &n)| (at, n))
    }

    /// Whether a free piece is at least `len` long (an upload arena's room, `has_room`).
    fn has(&self, len: u64) -> bool {
        self.fit(len).is_some()
    }

    /// `len` bytes taken from the front of the free piece of `n` at `at` ([`Free::fit`]'s).
    fn take(&mut self, at: u64, n: u64, len: u64) {
        self.pieces.remove(&at);
        if n > len {
            self.pieces.insert(at + len, n - len);
        }
        self.bytes -= len;
    }

    /// A piece free again: joined with the free pieces beside it.
    fn give_back(&mut self, mut at: u64, mut len: u64) {
        self.bytes += len;
        if let Some((&before, &n)) = self.pieces.range(..at).next_back()
            && before + n == at
        {
            self.pieces.remove(&before);
            at = before;
            len += n;
        }
        if let Some(&n) = self.pieces.get(&(at + len)) {
            self.pieces.remove(&(at + len));
            len += n;
        }
        self.pieces.insert(at, len);
    }

    /// Every piece of a heap of `size` bytes is free.
    fn empty(&self, size: u64) -> bool {
        self.bytes == size
    }
}

#[derive(Default)]
struct Pool {
    /// By number; `None`: released, the number free for the next heap made.
    heaps: Vec<Option<Heap>>,
    /// Said once: no more heaps of this kind can be made.
    refused: bool,
    /// Out of memory at the last try: no heap of this kind is made before
    /// then (its buffers are committed meanwhile), and the next made clears
    /// it (upstream #4620: a transient shortage no longer commits the kind
    /// for the rest of the run).
    paused_until: Option<Instant>,
}

/// Give memory pressure time to ease before another 128 MiB heap is asked
/// for.
const HEAP_RETRY_DELAY: Duration = Duration::from_secs(1);

impl Pool {
    /// No heap of this kind is to be made now: refused for good, or paused
    /// by a shortage until a moment not yet come (the clock is read only
    /// then).
    fn blocked(&self, now: impl FnOnce() -> Instant) -> bool {
        self.refused || self.paused_until.is_some_and(|until| now() < until)
    }
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

static POOLS: Mutex<[Pool; 4]> =
    Mutex::new([const { Pool { heaps: Vec::new(), refused: false, paused_until: None } }; 4]);

/// Buffers placed, buffers given back, pieces lost (a buffer that took no
/// private data), heaps released.
static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn pools() -> std::sync::MutexGuard<'static, [Pool; 4]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A heap of `kind` made: the driver call, counted and noted; `None` where the host refuses. With
/// `latch`, the kind is committed from then on ([`refuse`]); a heap made ahead does not latch: its
/// failure stops nothing but itself.
fn create(device: &ID3D12Device, kind: Kind, latch: bool) -> Option<ID3D12Heap> {
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: HEAP,
        Properties: match kind {
            Kind::Card => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Kind::Upload => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() },
            Kind::ReadBack => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    let making = std::time::Instant::now();
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    larp_core::hitches::add_since(larp_core::hitches::Counter::HeapsMade, larp_core::hitches::Counter::HeapMakeUs, making);
    let Some(heap) = made.as_ref().ok().and(heap) else {
        let out_of_memory = made.as_ref().err().is_some_and(|e| e.code().0 == crate::object::E_OUTOFMEMORY);
        refuse(&mut pools()[kind as usize], kind, latch, out_of_memory, Instant::now());
        return None;
    };
    if latch && pools()[kind as usize].paused_until.take().is_some() {
        tracing::info!(kind = kind as usize, "heaps for placed buffers are made again after a memory shortage");
    }
    crate::made::at("heap of placed buffers", HEAP);
    crate::hostmem::heap_of_pieces(kind.place(), HEAP);
    crate::residency::set_heap(
        device,
        &heap,
        if kind == Kind::Card { crate::residency::Priority::Critical } else { crate::residency::Priority::Low },
    );
    crate::host::name(&heap, || "a heap of placed buffers".into());
    Some(heap)
}

/// A heap of `kind` the host refused to make: with `latch`, the kind is committed from then on
/// (said once), or for [`HEAP_RETRY_DELAY`] where the refusal was `out_of_memory` (said once a
/// shortage); without, said once and nothing else.
fn refuse(pool: &mut Pool, kind: Kind, latch: bool, out_of_memory: bool, now: Instant) {
    if latch && out_of_memory {
        let first = pool.paused_until.is_none();
        pool.paused_until = Some(now + HEAP_RETRY_DELAY);
        if first {
            tracing::warn!(
                kind = kind as usize,
                pause = ?HEAP_RETRY_DELAY,
                "out of memory making a heap for placed buffers: buffers of this kind are committed until one \
                 can be made again"
            );
        }
    } else if latch {
        if !pool.refused {
            pool.refused = true;
            tracing::warn!(kind = kind as usize, "no heap for placed buffers: buffers of this kind are committed from now on");
        }
    } else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(kind = kind as usize, "a heap made ahead could not be made: the next is made when needed (said once)")
        });
    }
}

/// A piece of `len` bytes of a heap of `kind`: the heap, its number and the
/// offset. Taken from the fullest heap with a free piece that long (module
/// comment, "Heaps go back"), first fit within it; a heap is made when none
/// has room, if `may_make` (else `None`).
///
/// `POOLS` protects the table only: the heap is made with no lock held, so
/// that a creation (a driver call of 128 MiB) never holds up the buffers the
/// host gives back ([`put_back`]) or another take that finds room. The made
/// heap is then installed under the lock, in a free number looked for again
/// (one may have been released meanwhile), with its first piece cut from it.
/// A heap is in `POOLS` only once installed, so nothing cuts from it or
/// releases it before. Two takes short of room at once make a heap each; one
/// that empties goes by the rule for empty heaps, as any other.
#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64, may_make: bool) -> Option<(ID3D12Heap, usize, u64)> {
    {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        let fullest = pool
            .heaps
            .iter()
            .enumerate()
            .filter_map(|(i, h)| {
                let h = h.as_ref()?;
                let (at, n) = h.free.fit(len)?;
                Some((h.free.bytes, i, at, n))
            })
            .min_by_key(|&(free, ..)| free);
        if let Some((_, i, at, n)) = fullest
            && let Some(h) = pool.heaps[i].as_mut()
        {
            h.free.take(at, n, len);
            let found = (h.heap.clone(), i, at);
            reserve_ahead(kind, pool);
            return Some(found);
        }
        if !may_make || pool.blocked(Instant::now) {
            return None;
        }
    }
    let heap = create(device, kind, true)?;
    if kind == Kind::Upload {
        crate::ahead::count(crate::ahead::counter::UPLOAD_HEAP_INLINE);
    }
    let made = Heap {
        heap: heap.clone(),
        free: Free::first_taken(HEAP, len),
    };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    let number = match pool.heaps.iter().position(Option::is_none) {
        Some(i) => {
            pool.heaps[i] = Some(made);
            i
        }
        None => {
            pool.heaps.push(Some(made));
            pool.heaps.len() - 1
        }
    };
    reserve_ahead(kind, pool);
    Some((heap, number, 0))
}

/// Puts a made, empty heap of upload memory in the pool, in the first free number.
fn put_in(pool: &mut Pool, made: Heap) {
    match pool.heaps.iter().position(Option::is_none) {
        Some(i) => pool.heaps[i] = Some(made),
        None => pool.heaps.push(Some(made)),
    }
}

/// At most this many heaps of upload memory (2 GiB of the PC's memory) are made ahead.
const AHEAD_MOST: usize = 16;

/// Whether a heap of `pool` has a free piece of `MOST` bytes (an upload arena's).
fn has_room(pool: &Pool) -> bool {
    pool.heaps.iter().flatten().any(|h| h.free.has(MOST))
}

/// `LARP_UPLOAD_AHEAD`: where no heap of upload memory has a piece of `MOST` bytes free, the
/// thread of memory made ahead is asked for one ([`make_upload_ahead`]), so that the next buffer
/// finds it (`take` would make it, 16 to 74 ms, in the title's or a storage thread). The caller
/// holds `POOLS`; asking takes no lock.
fn reserve_ahead(kind: Kind, pool: &Pool) {
    if kind != Kind::Upload || !crate::perf_flags::upload_ahead() || pool.blocked(Instant::now) || has_room(pool) {
        return;
    }
    if pool.heaps.iter().flatten().count() < AHEAD_MOST {
        crate::ahead::want(crate::ahead::Job::UploadHeap);
    }
}

/// The upload heap job ([`reserve_ahead`]): what it finds, under the lock.
enum UploadNeed {
    /// A heap has an arena's room already (one was given back meanwhile).
    Room,
    /// At [`AHEAD_MOST`], or the kind refused: none is made ahead.
    None,
    /// One is to be made.
    Make,
}

/// `crate::ahead`'s job: a heap of upload memory made ahead and installed empty, if still needed.
/// An arena waiting for room (`crate::texevents`) is asked for again once there is room, and let
/// go where none will be made; under the host's RAM floor it waits, and the next sample that
/// finds RAM again asks again. A failed make backs off, with no latch on the kind.
pub(crate) fn make_upload_ahead() -> crate::ahead::Step {
    use crate::ahead::Step;
    let need = {
        let pools = pools();
        let pool = &pools[Kind::Upload as usize];
        if has_room(pool) {
            UploadNeed::Room
        } else if pool.blocked(Instant::now) || pool.heaps.iter().flatten().count() >= AHEAD_MOST {
            UploadNeed::None
        } else {
            UploadNeed::Make
        }
    };
    match need {
        UploadNeed::Room => {
            crate::texevents::upload_room();
            return Step::Done;
        }
        UploadNeed::None => {
            crate::texevents::upload_room_dropped();
            return Step::Done;
        }
        UploadNeed::Make => {}
    }
    if !crate::ahead::ram_ok() {
        return Step::Done;
    }
    // A make that fails lets a waiting arena go (the job's retries are capped): the next
    // three-quarters cut then asks for the arena itself again, not this job, as it does while one
    // waits.
    let made = crate::host::host().and_then(|host| create(&host.device, Kind::Upload, false));
    let Some(heap) = made else {
        crate::texevents::upload_room_dropped();
        return Step::Failed;
    };
    let surplus = {
        let mut pools = pools();
        let pool = &mut pools[Kind::Upload as usize];
        if pool.heaps.iter().flatten().count() >= AHEAD_MOST {
            // The takes reached the cap meanwhile: whether one left an arena's room decides what
            // a waiting arena does.
            Some((heap, has_room(pool)))
        } else {
            put_in(pool, Heap { heap, free: Free::whole(HEAP) });
            None
        }
    };
    match surplus {
        // After the lock: `create` counted it, so its release is counted as any other.
        Some((heap, room)) => {
            release(heap, Kind::Upload as usize);
            crate::ahead::count(crate::ahead::counter::UPLOAD_RELEASED_AHEAD);
            if room {
                crate::texevents::upload_room();
            } else {
                crate::texevents::upload_room_dropped();
            }
        }
        None => {
            crate::ahead::count(crate::ahead::counter::UPLOAD_HEAP_AHEAD);
            crate::texevents::upload_room();
        }
    }
    Step::Done
}

/// Upload heaps kept, empty, with `LARP_UPLOAD_AHEAD`: the uploads that wait for a submission
/// (`texevents`' `BOUND`, 256 MiB) fill two; the arenas in use, waiting and retiring, and the
/// upload buffers of their own one more; the other users of upload memory and slack three. That is
/// 768 MiB of the PC's memory at most.
const UPLOAD_KEEP: usize = 6;

/// Upload heaps kept, empty ones included: [`UPLOAD_KEEP`], or as many as are made ahead where the
/// PC has memory to spare (`crate::ahead::ram_plenty`). A burst of streaming fills 12 to 14; past
/// six they were released as they emptied and made again at the next burst, each 16 to 74 ms of the
/// driver's lock, where a take finds no room on the thread that uploads.
fn upload_keep(plenty: bool) -> usize {
    if plenty { AHEAD_MOST } else { UPLOAD_KEEP }
}

/// Whether an emptied heap of `kind` stays, with `heaps` heaps of the kind (it included), with
/// `ahead` (`LARP_UPLOAD_AHEAD` and its thread), the host's RAM above its floor, and at most
/// `keep` heaps ([`upload_keep`]).
fn keeps_empty(kind: usize, ahead: bool, heaps: usize, ram_ok: bool, keep: usize) -> bool {
    kind == Kind::Upload as usize && ahead && ram_ok && heaps <= keep
}

/// The empty upload heaps that stay when memory is looked at again, of `heaps` in all: one under
/// the RAM floor; else as many as [`upload_keep`] leaves beside those in use, the kind's one spare
/// at least.
fn empties_kept(heaps: usize, empty: usize, ram_ok: bool, keep: usize) -> usize {
    if !ram_ok { 1 } else { keep.saturating_sub(heaps - empty).max(1) }
}

/// A heap of ours let go (out of `POOLS`, every piece free): dropped here, then counted.
fn release(heap: ID3D12Heap, kind: usize) {
    drop(heap);
    let place = if kind == Kind::Card as usize { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc };
    crate::hostmem::heap_of_pieces_gone(place, HEAP);
    COUNT[3].fetch_add(1, Ordering::Relaxed);
    if kind == Kind::Upload as usize {
        crate::ahead::count(crate::ahead::counter::UPLOAD_RELEASED);
    }
}

/// Upload heaps handed to the thread of memory made ahead for their release, and those it is
/// releasing now. A leaf lock.
struct Handed {
    queue: Vec<ID3D12Heap>,
    releasing: usize,
}

static HANDED: Mutex<Handed> = Mutex::new(Handed { queue: Vec::new(), releasing: 0 });

/// At most this many upload heaps wait for their release or are being released (512 MiB).
const HANDED_MOST: usize = 4;

fn handed() -> std::sync::MutexGuard<'static, Handed> {
    HANDED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether one more heap may be handed over.
fn has_slot(h: &Handed) -> bool {
    h.queue.len() + h.releasing < HANDED_MOST
}

/// An emptied upload heap, out of `POOLS` (the caller let the lock go): to the thread of memory
/// made ahead if it runs and has a slot, released here otherwise (as before).
fn hand_or_release(heap: ID3D12Heap) {
    let left = if crate::perf_flags::upload_ahead() && crate::ahead::running() {
        let mut h = handed();
        if has_slot(&h) {
            h.queue.push(heap);
            None
        } else {
            Some(heap)
        }
    } else {
        Some(heap)
    };
    match left {
        None => {
            crate::ahead::want(crate::ahead::Job::Release);
        }
        Some(heap) => release(heap, Kind::Upload as usize),
    }
}

/// Gives a heap's slot back when its release is over (an unwind included).
struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        handed().releasing -= 1;
    }
}

/// `crate::ahead`'s job: one upload heap handed over is released; more to do while others wait.
pub(crate) fn release_one() -> crate::ahead::Step {
    let heap = {
        let mut h = handed();
        let Some(heap) = h.queue.pop() else { return crate::ahead::Step::Done };
        h.releasing += 1;
        heap
    };
    let _slot = Slot;
    release(heap, Kind::Upload as usize);
    crate::ahead::count(crate::ahead::counter::UPLOAD_RELEASED_AHEAD);
    if handed().queue.is_empty() { crate::ahead::Step::Done } else { crate::ahead::Step::More }
}

/// The bytes of upload heaps waiting for their release or being released.
pub(crate) fn handed_bytes() -> u64 {
    let h = handed();
    (h.queue.len() + h.releasing) as u64 * HEAP
}

/// One empty upload heap beyond those that stay ([`empties_kept`]) is taken out and released
/// (handed over): under the host's RAM floor, or once the PC has no memory to spare any more.
/// `true` if one was, so the caller goes on next pass.
pub(crate) fn trim_one(ram_ok: bool, plenty: bool) -> bool {
    let taken = {
        let mut pools = pools();
        let pool = &mut pools[Kind::Upload as usize];
        let empty: Vec<usize> =
            pool.heaps.iter().enumerate().filter(|(_, h)| h.as_ref().is_some_and(Heap::empty)).map(|(i, _)| i).collect();
        let kept = empties_kept(pool.heaps.iter().flatten().count(), empty.len(), ram_ok, upload_keep(plenty));
        if empty.len() > kept { pool.heaps[empty[0]].take() } else { None }
    };
    let Some(h) = taken else { return false };
    crate::ahead::count(crate::ahead::counter::UPLOAD_TRIMMED);
    hand_or_release(h.heap);
    true
}

/// Gives a placed buffer's piece back ([`put_back`]), counted.
fn give(kind: usize, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

/// A piece free again: joined with the free pieces beside it. A heap it
/// leaves empty is released unless it is its kind's spare (module comment,
/// "Heaps go back").
fn put_back(kind: usize, heap: usize, at: u64, len: u64) {
    let released = {
        let mut pools = pools();
        let pool = &mut pools[kind];
        let Some(Some(h)) = pool.heaps.get_mut(heap) else { return };
        h.free.give_back(at, len);
        let other_empty = || pool.heaps.iter().enumerate().any(|(i, h)| i != heap && h.as_ref().is_some_and(Heap::empty));
        if pool.heaps[heap].as_ref().is_some_and(Heap::empty) && other_empty() {
            // `LARP_UPLOAD_AHEAD`: an upload heap stays while the kind has few (the count, on this
            // rare branch only; the RAM state as last sampled, no system call under the lock).
            let ahead = crate::perf_flags::upload_ahead() && crate::ahead::running();
            let keep = upload_keep(crate::ahead::ram_plenty());
            if keeps_empty(kind, ahead, pool.heaps.iter().flatten().count(), crate::ahead::ram_ok(), keep) {
                crate::ahead::count(crate::ahead::counter::UPLOAD_KEPT);
                None
            } else {
                pool.heaps[heap].take()
            }
        } else {
            None
        }
    };
    // Released outside the lock (the host's release of the heap waits in the driver): an upload
    // heap by the thread of memory made ahead where it runs.
    if let Some(h) = released {
        if kind == Kind::Upload as usize {
            hand_or_release(h.heap);
        } else {
            release(h.heap, kind);
        }
    }
}

/// The piece a placed buffer lies in, given back when the host destroys the
/// buffer: private data of the buffer, a minimal COM object (its first
/// field the table of `IUnknown`'s three methods). Its bytes are counted in
/// `pool` (`crate::hostmem`) while it is taken.
#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::hostmem::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods { query: Piece::query, add_ref: Piece::add_ref, release: Piece::release };

/// The key of a [`Piece`] in a buffer's private data.
const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

impl Piece {
    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: the caller's pointers; `this` is a live `Piece`.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        unsafe { &*this.cast::<Piece>() }.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        let left = unsafe { &*this.cast::<Piece>() }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            // SAFETY: the last reference: made by `Box::into_raw` in `buffer`.
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::hostmem::piece_back(piece.pool, piece.kind.place(), piece.len);
            give(piece.kind as usize, piece.heap, piece.at, piece.len);
        }
        left
    }
}

/// A buffer of `size` bytes of `kind` for `pool`, placed in a heap of ours,
/// starting in `state` with `flags`; `None` where it is too large for one
/// or no heap can be made (the caller makes a committed one, as before).
/// Its bytes are not zeroed.
#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    match place(device, kind, pool, size, state, flags, true) {
        Existing::Placed(buffer) => Some(buffer),
        Existing::NoRoom | Existing::Failed => None,
    }
}

/// What [`buffer_existing`] found.
pub(crate) enum Existing<T> {
    /// Placed in a heap there was.
    Placed(T),
    /// No heap had the piece (or it is too large for one); none is made.
    NoRoom,
    /// The host refused the placement (its piece is given back).
    Failed,
}

/// [`buffer`], in the heaps there are only: no heap is made for it, and the caller commits
/// nothing (memory made ahead, `crate::texevents`).
#[track_caller]
pub(crate) fn buffer_existing(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Existing<ID3D12Resource> {
    place(device, kind, pool, size, state, flags, false)
}

#[track_caller]
fn place(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
    may_make: bool,
) -> Existing<ID3D12Resource> {
    let Some(len) = piece_len(size) else { return Existing::NoRoom };
    let Some((heap, number, at)) = take(device, kind, len, may_make) else { return Existing::NoRoom };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a heap of ours and a piece of it nothing else lies in.
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        give(kind as usize, number, at, len);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = ?placed.err(),
                size,
                kind = kind as usize,
                "a buffer could not be placed in a heap of ours: committed instead (said once)"
            );
        });
        return Existing::Failed;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
    }));
    // SAFETY: a COM object of ours, its first field its method table; the
    // `IUnknown` made here owns the reference it was made with.
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    // SAFETY: a plain call on a live buffer; the host takes a reference of
    // its own, and releases it when it destroys the buffer.
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        // The piece is given back when `unknown` goes, right here: keep it
        // out of the heap instead, so that nothing else is placed in it
        // while this buffer lives.
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }
    // Counted while taken; a lost piece stays counted, as it stays taken.
    crate::hostmem::piece(pool, kind.place(), len);
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Existing::Placed(buffer)
}

/// A piece of a heap of ours with no buffer placed in it: memory that tiles of a reserved
/// resource are mapped to (`crate::sparse`). Counted in its pool (`crate::hostmem`) while it is
/// held, and given back when it is dropped: its holder drops it only once no tile is mapped to
/// it and no submission that may use it is running, so a piece is never another buffer's while
/// the card may reach it through a mapping.
/// A piece that was one buffer's is another's only in a later submission: D3D12 needs no
/// aliasing barrier there ("the synchronization definition of ExecuteCommandLists is equivalent
/// to an aliasing barrier", `CreatePlacedResource`), and a buffer needs no initialization.
pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::hostmem::Pool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Tiles {}
// SAFETY: as above.
unsafe impl Sync for Tiles {}

impl Tiles {
    /// The heap it lies in.
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    /// Its offset in the heap, in bytes (on 64 KiB, a tile's size).
    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        crate::hostmem::piece_back(self.pool, self.kind.place(), self.len);
        put_back(self.kind as usize, self.number, self.at, self.len);
    }
}

/// A piece of `len` bytes (whole 64 KiB tiles, at most the largest piece a buffer is cut from)
/// of a heap of `kind` for `pool`, with no buffer in it; `None` where it is larger or no heap
/// has room and none can be made.
pub(crate) fn tiles(device: &ID3D12Device, kind: Kind, pool: crate::hostmem::Pool, len: u64) -> Option<Tiles> {
    if len == 0 || !len.is_multiple_of(STEP) || len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len, true)?;
    crate::hostmem::piece(pool, kind.place(), len);
    Some(Tiles { heap, number, at, len, kind, pool })
}

/// For the line of `crate::made`: buffers placed and given back since the
/// start, pieces lost, heaps held, heaps released since the start.
pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools().iter().map(|p| p.heaps.iter().flatten().count() as u64).sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_whole_steps_up_to_the_largest() {
        assert_eq!(piece_len(0), Some(STEP));
        assert_eq!(piece_len(STEP + 1), Some(2 * STEP));
        assert_eq!(piece_len(MOST - 1), Some(MOST));
        assert_eq!(piece_len(MOST), Some(MOST));
        // Larger buffers are committed, not placed.
        assert_eq!(piece_len(MOST + 1), None);
    }

    /// A heap as large as its largest piece: that piece fills it and
    /// leaves no free piece behind.
    #[test]
    fn a_heap_filled_by_one_piece_is_empty_once_it_is_back() {
        let mut free = Free::first_taken(MOST, MOST);
        assert!(free.pieces.is_empty());
        assert!(!free.empty(MOST));
        assert_eq!(free.fit(STEP), None);
        free.give_back(0, MOST);
        assert!(free.empty(MOST));
        assert_eq!(free.pieces.iter().collect::<Vec<_>>(), [(&0, &MOST)]);
    }

    #[test]
    fn a_heap_is_empty_only_after_its_last_piece_is_back() {
        let mut free = Free::first_taken(HEAP, STEP);
        let mut taken = vec![(0, STEP)];
        for len in [3 * STEP, 8 * STEP, 100 * STEP] {
            let (at, n) = free.fit(len).expect("room");
            free.take(at, n, len);
            taken.push((at, len));
        }
        // The rest of the heap, so that no byte is free.
        let (at, n) = free.fit(STEP).expect("room");
        free.take(at, n, n);
        taken.push((at, n));
        assert_eq!(free.bytes, 0);
        // Back out of order, the last one between two free pieces.
        for &i in &[0, 2, 4, 1] {
            let (at, len) = taken[i];
            free.give_back(at, len);
            assert!(!free.empty(HEAP));
        }
        let (at, len) = taken[3];
        free.give_back(at, len);
        assert!(free.empty(HEAP));
        assert_eq!(free.pieces.iter().collect::<Vec<_>>(), [(&0, &HEAP)]);
    }

    /// An upload heap made ahead goes in whole: empty (so it is kept or released as any emptied
    /// heap) with an arena's room, which a waiting arena is told of; a heap whose free pieces are
    /// each short of an arena has none, so the thread is asked for another.
    #[test]
    fn a_heap_made_ahead_is_whole_and_has_an_arenas_room() {
        let free = Free::whole(HEAP);
        assert!(free.empty(HEAP));
        assert!(free.has(MOST));
        assert_eq!(free.fit(MOST), Some((0, HEAP)));
        // Four arenas fill a heap; one given back is room again, a piece short of one is not.
        let mut free = Free::first_taken(HEAP, MOST);
        for _ in 1..HEAP / MOST {
            let (at, n) = free.fit(MOST).expect("room");
            free.take(at, n, MOST);
        }
        assert!(!free.has(MOST));
        free.give_back(MOST, MOST - STEP);
        assert!(!free.has(MOST));
        assert!(free.has(MOST - STEP));
        free.give_back(2 * MOST - STEP, STEP);
        assert!(free.has(MOST));
    }

    /// Upload heaps only, with the switch and its thread, above the RAM floor, up to the cap.
    #[test]
    fn empty_upload_heaps_are_kept_up_to_the_cap() {
        let up = Kind::Upload as usize;
        for (plenty, keep) in [(false, UPLOAD_KEEP), (true, AHEAD_MOST)] {
            assert_eq!(upload_keep(plenty), keep);
            assert!(keeps_empty(up, true, keep, true, keep));
            assert!(!keeps_empty(up, true, keep + 1, true, keep));
            assert!(!keeps_empty(up, false, 1, true, keep));
            assert!(!keeps_empty(up, true, 1, false, keep));
            for kind in [Kind::Card, Kind::ReadBack, Kind::Shared] {
                assert!(!keeps_empty(kind as usize, true, 1, true, keep));
            }
        }
    }

    /// Memory to spare gone, the empty heaps past the usual few go; under the RAM floor all but one.
    #[test]
    fn kept_upload_heaps_give_way_when_memory_gets_short() {
        // Fourteen after a burst, two in use.
        assert_eq!(empties_kept(14, 12, true, upload_keep(true)), 14);
        assert_eq!(empties_kept(14, 12, true, upload_keep(false)), 4);
        assert_eq!(empties_kept(14, 12, false, upload_keep(true)), 1);
        // More in use than are kept: the one spare.
        assert_eq!(empties_kept(10, 2, true, upload_keep(false)), 1);
    }

    /// Bursts of 14 heaps of uploads (what one of streaming was seen to fill), let go and come
    /// again, with the usual few kept and with memory to spare: the time of a burst's takes on the
    /// thread that uploads, the longest take, and the heaps made in all.
    ///
    /// `cargo test --release -p larp-gpu --lib -- --ignored --nocapture heaps::tests::time_upload_bursts`
    #[test]
    #[ignore = "a measurement; requires D3D12"]
    fn time_upload_bursts() {
        let Some(host) = crate::host::host() else {
            eprintln!("skipped: no D3D12 device");
            return;
        };
        crate::ahead::start_once();
        let settle = || std::thread::sleep(Duration::from_millis(400));
        settle();
        let heaps_made = || {
            let [.., held, released] = counts();
            held + released
        };
        for plenty in [false, true, false, true] {
            // What the arm before kept goes first.
            crate::ahead::set_ram_plenty(false);
            while trim_one(false, false) {
                settle();
            }
            let (mut took, mut longest, mut made) = (Vec::new(), Vec::new(), 0);
            for burst in 0..9 {
                crate::ahead::set_ram_plenty(plenty);
                let before = heaps_made();
                let mut held = Vec::new();
                let (mut whole, mut most) = (Duration::ZERO, Duration::ZERO);
                for _ in 0..14 * (HEAP / MOST) {
                    let at = Instant::now();
                    let piece = tiles(&host.device, Kind::Upload, crate::hostmem::Pool::Geometry, MOST);
                    let t = at.elapsed();
                    (whole, most) = (whole + t, most.max(t));
                    held.push(piece.expect("upload memory"));
                    std::thread::sleep(Duration::from_micros(500));
                }
                drop(held);
                settle();
                if burst > 0 {
                    took.push(whole.as_micros() as u64);
                    longest.push(most.as_micros() as u64);
                    made += heaps_made() - before;
                }
            }
            took.sort_unstable();
            longest.sort_unstable();
            eprintln!(
                "BURSTS plenty {plenty} | a burst's takes median {} us most {} us | longest take median {} us most {} us | heaps made in 8 bursts {made}",
                took[4], took[7], longest[4], longest[7]
            );
        }
    }

    /// A heap made ahead that fails does not stop placed buffers of its kind; a take's does.
    #[test]
    fn only_a_latching_refusal_commits_the_kind() {
        let now = Instant::now();
        let mut pool = Pool::default();
        refuse(&mut pool, Kind::Upload, false, false, now);
        refuse(&mut pool, Kind::Upload, false, true, now);
        assert!(!pool.refused && !pool.blocked(|| now));
        refuse(&mut pool, Kind::Upload, true, false, now);
        assert!(pool.refused && pool.blocked(|| now + HEAP_RETRY_DELAY * 10));
    }

    /// Out of memory pauses the kind for a while, not for the run.
    #[test]
    fn a_shortage_pauses_the_kind_then_lets_it_try_again() {
        let now = Instant::now();
        let mut pool = Pool::default();
        refuse(&mut pool, Kind::Card, true, true, now);
        assert!(!pool.refused);
        assert!(pool.blocked(|| now));
        assert!(pool.blocked(|| now + HEAP_RETRY_DELAY - Duration::from_millis(1)));
        assert!(!pool.blocked(|| now + HEAP_RETRY_DELAY));
        // A second shortage at the retry moves the pause on.
        let retry = now + HEAP_RETRY_DELAY;
        refuse(&mut pool, Kind::Card, true, true, retry);
        assert!(pool.blocked(|| retry + HEAP_RETRY_DELAY - Duration::from_millis(1)));
        // Another refusal commits the kind for good.
        refuse(&mut pool, Kind::Card, true, false, retry);
        assert!(pool.refused && pool.blocked(|| retry + HEAP_RETRY_DELAY * 10));
    }

    /// The slots count the heaps being released as well as those waiting.
    #[test]
    fn handed_heaps_are_bounded_with_those_being_released() {
        let mut h = Handed { queue: Vec::new(), releasing: HANDED_MOST - 1 };
        assert!(has_slot(&h));
        h.releasing = HANDED_MOST;
        assert!(!has_slot(&h));
    }
}
