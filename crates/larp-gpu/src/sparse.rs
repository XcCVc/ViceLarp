//! Buffers whose card memory follows their use: ray tracing's structure memory and positions'
//! pool (`crate::rt`) and the buffers of streamed geometry's pieces (`crate::pieces`), named by
//! addresses that must not change but used in a part of their size.
//!
//! A [`Sparse`] is a D3D12 reserved buffer (`CreateReservedResource`): its address range is its
//! whole size, and card memory is mapped into it chunk by chunk, a chunk a whole number of
//! 64 KiB tiles (`ID3D12CommandQueue::UpdateTileMappings`, whose ranges count "in tiles (not
//! bytes)"; a reserved resource may "have tiles from multiple heaps"). The memory of a chunk is
//! a piece of a heap of `crate::heaps` (kind `Card`, [`crate::heaps::Tiles`]), counted in the
//! memory account (`crate::hostmem`, the pool of the buffer's [`Class`]) while the chunk holds
//! it and back in the heaps when it does not. A buffer's layout is row-major, reserved or not, so its bytes
//! are where a whole buffer's are.
//!
//! Reserved resources need tiled resources tier 1 (`D3D12_FEATURE_D3D12_OPTIONS`); below it
//! they "cannot be used, not even for buffers". There, or where the creation fails,
//! [`Sparse::new`] makes nothing and the caller makes the buffer whole.
//!
//! "Mappings start off all NULL when a resource is initially created", and on tier 1 "GPU
//! reads or writes to NULL mappings are undefined": nothing may touch a chunk that is not
//! mapped. So what uses bytes of a buffer holds a [`Span`] of them ([`Sparse::span`]): each
//! chunk it touches counts one more user, and a chunk with no memory takes its piece then, at
//! the call, so that a want of heap memory is known where the work can still be refused. The
//! span's drop counts the users down. A chunk is unmapped (no memory), taken (its piece, the
//! mapping not yet on a queue) or mapped. A taken chunk whose users go to none gives its piece
//! back at once: nothing on a queue maps it. A mapped chunk with no user for [`IDLE_US`] is
//! unmapped, but for the newest of them that the card has room to keep ([`kept_idle`]): a
//! structure freed and another built in its place costs no queue operation.
//!
//! Acceleration structures (the ray-tracing specification, "Acceleration structure memory
//! restrictions"): "if a tile is ever mapped into an ASB and a non-ASB simultaneously ... this
//! is an error", so a piece is in one buffer at a time: it goes back to the heaps only after
//! its mapping to NULL has run ([`send`]), and a buffer that ends maps its chunks to NULL
//! before its pieces go. "Mapping a tile into or out of an acceleration structure invalidates
//! that tile's contents": a chunk is mapped before the first build into it, and unmapped only
//! with no user, so with no structure that lies in it.
//!
//! The queue operations ([`send`], from `Host::submit` beside the layer's other sends, ahead of
//! the submission's lists and under the submission lock): every taken chunk is mapped, on the
//! graphics queue, the send marked so that every compute submission from here on goes behind
//! it; every chunk to be unmapped is mapped to NULL there, behind every compute flight in the
//! air, and its piece goes back once the submission has finished (`crate::host::retire`). All
//! of a buffer's mappings go to the one queue, so they run in the order they were decided. A
//! span taken while a list is recorded has its chunks mapped at the start of the next
//! submission, whichever it is, ahead of that submission's lists; the list is submitted then or
//! later, behind the mapping in the graphics queue's order or by the compute queue's wait for
//! the sends.
//!
//! The pieces' buffers ([`Class::Geometry`]) are written on the graphics queue (a piece's bytes
//! going up, `Host::pieces_up`), right behind the send that maps their chunks: a copy into a
//! piece runs with the piece's chunks mapped, and no queue waits for another for it. No other
//! queue's copies write them (the copy queue carries the fed heap's, buffer objects' and taken
//! buffers' bytes, none of them in a reserved buffer), so a mapping of theirs has no copy-queue
//! write in the air beside it. An unmapping needs no wait for them either: a chunk is
//! unmapped only when no piece holds it, and one a piece takes after that is mapped anew, behind
//! the unmapping on the same queue. A copy queued for a piece released since
//! may run with its chunk unmapped, and is dropped there: such a buffer is reserved only from
//! tier 2, where "writes to NULL mappings are discarded" and reads of them give zeros (a read
//! rounded up past a piece's end may reach a chunk with no memory).
//!
//! Lock order: [`SPARSE`] is taken under any of `crate::rt`'s locks (a span dropped with a
//! structure's record, a range of the positions' pool, what a top level holds or what a heap
//! slot shows, under the lock of what held it) and under `crate::pieces`' state (a piece's
//! span taken and dropped), never before one; under it only the heaps'
//! lock is taken (a chunk's piece taken or given back), and under that the list of what was
//! made (`crate::made`, a new heap). The submission lock is held around
//! [`send`] and never taken under [`SPARSE`]; nothing is retired under it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

/// D3D12's tile.
const TILE: u64 = D3D12_TILED_RESOURCE_TILE_SIZE_IN_BYTES as u64;

/// How long a mapped chunk stands with no user before it may be unmapped, in microseconds.
const IDLE_US: u64 = 2_000_000;

/// How long until the chunks kept past [`IDLE_US`] are looked at again, in microseconds.
const KEPT_LOOK_US: u64 = 250_000;

/// The most bytes of chunks with no user kept mapped past [`IDLE_US`].
const KEPT_MOST: u64 = 128 << 20;

/// The bytes of chunks with no user kept mapped past [`IDLE_US`], newest first, by the `room` the
/// layer's use of the card leaves under its target: an eighth of it, at most [`KEPT_MOST`].
/// Structures stream in and out as you turn and drive, and each chunk unmapped and another mapped
/// is an `UpdateTileMappings` on the graphics queue that everything behind it waits for. None
/// where the room is not known or gone: there the memory is worth more.
fn kept_idle(room: Option<u64>) -> u64 {
    (room.unwrap_or(0) / 8).min(KEPT_MOST)
}

/// The most chunks one look unmaps: where the room goes at once, what was kept goes over the next
/// looks ([`KEPT_LOOK_US`]) and not in one submission, 128 MB of tiles of 64 KB in two seconds.
const UNMAPS_A_LOOK: usize = 256;

/// What the layer's use of the card leaves under its target, as last looked at: read with no lock,
/// so that a look under way on another thread is not taken for a card without room.
fn room() -> Option<u64> {
    crate::cardmem::room().1
}

/// What a buffer is for, for the counts.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// The positions' pool.
    Positions = 0,
    /// The title's structure memory.
    Structures = 1,
    /// The buffers of streamed geometry's pieces.
    Geometry = 2,
}

/// How many [`Class`]es there are.
const CLASSES: usize = 3;

impl Class {
    /// The pool of the memory account its chunks' memory is counted in.
    fn pool(self) -> crate::hostmem::Pool {
        match self {
            Class::Positions | Class::Structures => crate::hostmem::Pool::RayTracing,
            Class::Geometry => crate::hostmem::Pool::Geometry,
        }
    }

    /// The least tiled resources tier a buffer of it is reserved at: where nothing touches a
    /// chunk that is not mapped, the first; where a read or a late write may (module comment,
    /// the pieces' buffers), the second.
    fn tier(self) -> i32 {
        match self {
            Class::Positions | Class::Structures => D3D12_TILED_RESOURCES_TIER_1.0,
            Class::Geometry => D3D12_TILED_RESOURCES_TIER_2.0,
        }
    }
}

/// A reserved buffer, mapped where it is used. Its memory is let go when the last holder drops
/// it: the owner and every [`Span`] of it.
pub(crate) struct Sparse {
    id: u64,
    resource: ID3D12Resource,
    width: u64,
    /// A chunk's bytes: whole tiles.
    chunk: u64,
    class: Class,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Sparse {}
// SAFETY: as above.
unsafe impl Sync for Sparse {}

/// Chunks `first` to `last` of a [`Sparse`] in use: mapped from the next submission on, and not
/// unmapped while the span is held.
pub(crate) struct Span {
    sparse: Arc<Sparse>,
    first: u32,
    last: u32,
}

/// A chunk with memory: its users, its piece, whether its mapping was sent, and since when it
/// has had no user (the time its last user went, in [`crate::host::now_us`]'s microseconds).
struct Chunk {
    users: u32,
    tiles: crate::heaps::Tiles,
    mapped: bool,
    idle_at: Option<u64>,
}

/// A buffer alive, by its id: its chunks with memory, by index. `dead`: its owner and spans are
/// gone; its mapped chunks are mapped to NULL at the next [`send`], then it goes.
struct Entry {
    resource: ID3D12Resource,
    chunk: u64,
    width: u64,
    class: Class,
    chunks: BTreeMap<u32, Chunk>,
    dead: bool,
}

/// The buffers alive and the work for the next [`send`]: chunks taken (to be mapped), mapped
/// chunks with no user, and buffers ended with chunks mapped.
struct Registry {
    buffers: BTreeMap<u64, Entry>,
    next: u64,
    to_map: BTreeSet<(u64, u32)>,
    idle: Idle,
    dead: Vec<u64>,
}

/// The mapped chunks with no user: by the time their last user went, oldest first (one used
/// again since is passed over), and the bytes of those that still have none.
struct Idle {
    /// The time, the buffer's id, the chunk.
    queue: VecDeque<(u64, u64, u32)>,
    bytes: u64,
}

impl Idle {
    /// Chunk `c` of buffer `id`, `bytes` long, has no user from `now` on.
    fn rests(&mut self, now: u64, id: u64, c: u32, bytes: u64) {
        self.queue.push_back((now, id, c));
        self.bytes += bytes;
    }

    /// A chunk of `bytes` that rested has a user again, or is gone.
    fn left(&mut self, bytes: u64) {
        self.bytes = self.bytes.saturating_sub(bytes);
    }

    /// The oldest chunk to unmap at `now` where `keep` bytes of them may stand: idle for
    /// [`IDLE_US`], and more bytes idle than that. `rests_still` says a chunk's bytes if it has
    /// had no user since the time given.
    fn due(&mut self, now: u64, keep: u64, rests_still: impl Fn(u64, u64, u32) -> Option<u64>) -> Option<(u64, u32)> {
        // Chunks used again leave their places behind one that is kept: these go once they are
        // most of the queue (a chunk is a tile or more).
        if self.queue.len() as u64 > 1024 + 2 * (self.bytes / TILE) {
            self.queue.retain(|&(at, id, c)| rests_still(at, id, c).is_some());
        }
        while let Some(&(at, id, c)) = self.queue.front() {
            let bytes = rests_still(at, id, c);
            if bytes.is_some() && (at + IDLE_US > now || self.bytes <= keep) {
                return None;
            }
            self.queue.pop_front();
            if let Some(bytes) = bytes {
                self.left(bytes);
                return Some((id, c));
            }
        }
        None
    }

    /// [`Self::due`], in a look that found `taken` of them so far: none past [`UNMAPS_A_LOOK`].
    fn next_due(
        &mut self,
        taken: usize,
        now: u64,
        keep: u64,
        rests_still: impl Fn(u64, u64, u32) -> Option<u64>,
    ) -> Option<(u64, u32)> {
        if taken < UNMAPS_A_LOOK { self.due(now, keep, rests_still) } else { None }
    }

    /// When to look for one due again, from `now` ([`Self::next_due`] just said none is).
    fn look_at(&self, now: u64) -> u64 {
        self.queue.front().map_or(u64::MAX, |&(at, ..)| (at + IDLE_US).max(now + KEPT_LOOK_US))
    }
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Registry {}

static SPARSE: Mutex<Registry> =
    Mutex::new(Registry {
        buffers: BTreeMap::new(),
        next: 0,
        to_map: BTreeSet::new(),
        idle: Idle { queue: VecDeque::new(), bytes: 0 },
        dead: Vec::new(),
    });

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    SPARSE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether [`send`] has chunks to map or an ended buffer's to unmap: set under [`SPARSE`]'s
/// lock, read without it.
static PENDING: AtomicBool = AtomicBool::new(false);

/// When [`send`] looks for idle chunks to unmap next ([`crate::host::now_us`]'s microseconds;
/// `u64::MAX`: none is idle): set under [`SPARSE`]'s lock, read without it. Relaxed: it says when
/// to take the lock, and what the look then reads is under it.
static LOOK_AT: AtomicU64 = AtomicU64::new(u64::MAX);

/// The device's tiled resources tier, asked once (-1: not yet).
static TIER: AtomicI32 = AtomicI32::new(-1);

/// Per [`Class`]: reserved buffers alive, their bytes, bytes of chunks with memory, chunks
/// mapped; buffers made whole in place of reserved ones and spans refused for want of heap
/// memory, since the start; chunks mapped and unmapped since the last report.
static BUFFERS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static RESERVED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static HELD: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static MAPPED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static WHOLE: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static REFUSED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static MAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static UNMAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

/// Whether `LARP_WINE_NO_SPARSE`'s value `value` asks for no reserved
/// buffers: any value other than `0` (the only off word this variable
/// documents) once its surrounding whitespace is gone -- which cmd keeps,
/// so `set LARP_WINE_NO_SPARSE=0 && ...` stores `"0 "` and must still undo
/// the workaround. `None` -- unset, or not text, which `env::var` reports
/// as `Err` too and the caller folds into `None` -- is the caller's
/// `default` (on Wine, except on an AMD card), as before: trimming touches
/// only the readable value.
fn wine_no_sparse(value: Option<&str>, default: bool) -> bool {
    match value {
        Some(v) => v.trim() != "0",
        None => default,
    }
}

/// The device's tiled resources tier (0 where it is not known).
fn tier(device: &ID3D12Device) -> i32 {
    let known = TIER.load(Ordering::Relaxed);
    if known >= 0 {
        return known;
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    let mut tier = if asked.is_ok() { options.TiledResourcesTier.0 } else { 0 };
    // `LARP_RT_WHOLE`: the buffers are made whole whatever the device has, for a frame
    // capture: a replay builds the structures again in buffers it maps itself, and one of a
    // capture with reserved buffers stopped the card in a structure build (NVIDIA Nsight
    // Graphics 2026.4 under Proton; whether the mappings are why is not shown).
    // `LARP_WINE_NO_SPARSE` (on by default under Wine; `=0` turns it off): no reserved
    // buffers. A session on an RTX 5070 Ti (driver 620.73, Proton + vkd3d) ended with the
    // whole PC down, the kernel saying `intermapRegisterDmaMapping: Failed to insert new
    // mapping node` and `gpu_vaspace.c:1846/4155` asserts: the GPU virtual address space
    // map/unmap paths that vkd3d's sparse binding (UpdateTileMappings -> vkQueueBindSparse)
    // drives at every chunk map/unmap. Whole buffers take no such path.
    let no_sparse = wine_no_sparse(
        std::env::var("LARP_WINE_NO_SPARSE").ok().as_deref(),
        crate::host::on_wine() && !crate::host::host().is_some_and(|h| h.is_amd()),
    );
    // Read `LARP_RT_WHOLE` before either early return below: behind them
    // it was never read (and never warned on an unknown word) when the
    // tier was below 1.0 or `no_sparse` already made the buffers whole.
    let rt_whole = larp_core::switch::on("LARP_RT_WHOLE");
    if tier >= D3D12_TILED_RESOURCES_TIER_1.0 && no_sparse {
        tracing::warn!(
            tier,
            "LARP_WINE_NO_SPARSE: no reserved buffers (NVIDIA GPU VA mapping crash under Wine); ray tracing's \
             structure memory, positions' pool and streamed geometry's buffers are made whole (LARP_WINE_NO_SPARSE=0 to undo)"
        );
        tier = 0;
        TIER.store(tier, Ordering::Relaxed);
        return tier;
    }
    if tier >= D3D12_TILED_RESOURCES_TIER_1.0 && rt_whole {
        tracing::info!(
            tier,
            "LARP_RT_WHOLE: ray tracing's structure memory and positions' pool are made whole although the host \
             device has tiled resources"
        );
        tier = 0;
        TIER.store(tier, Ordering::Relaxed);
        return tier;
    }
    TIER.store(tier, Ordering::Relaxed);
    if tier < D3D12_TILED_RESOURCES_TIER_1.0 {
        tracing::warn!(
            tier,
            "no tiled resources on the host device: ray tracing's structure memory and positions' pool and the buffers of \
             streamed geometry are made whole"
        );
    } else {
        tracing::info!(
            tier,
            "tiled resources on the host device: ray tracing's structure memory and positions' pool are reserved buffers, \
             mapped where they are used; the buffers of streamed geometry too from tier 2"
        );
    }
    tier
}

/// A buffer of `class` was made whole where a reserved one was asked for (counted).
pub(crate) fn whole(class: Class) {
    WHOLE[class as usize].fetch_add(1, Ordering::Relaxed);
}

/// Round a non-empty byte width up to whole chunks without overflowing.
fn round_up_to_chunk(size: u64, chunk: u64) -> Option<u64> {
    if chunk == 0 {
        return None;
    }
    let size = size.max(1);
    let remainder = size % chunk;
    if remainder == 0 {
        Some(size)
    } else {
        size.checked_add(chunk - remainder)
    }
}

/// The inclusive chunk range touched by a byte span, clamped to the buffer.
fn span_chunks(width: u64, chunk: u64, at: u64, len: u64) -> Option<(u32, u32)> {
    if chunk == 0 || at >= width {
        return None;
    }
    // A zero-length use still holds the byte at `at`. Saturation makes an
    // oversized range cover the remaining buffer instead of wrapping back
    // to an earlier chunk.
    let end = at.saturating_add(len.max(1)).min(width);
    Some(((at / chunk) as u32, ((end - 1) / chunk) as u32))
}

/// Dedicated VRAM threshold for committing streamed geometry buffers whole:
/// 14 GiB.
///
/// Using 14 GiB instead of an exact `16 << 30` includes 16 GB GPUs whose
/// driver/OS reserves a few dozen MiB (for example, cards reporting ~16,064 to
/// 16,338 MiB instead of 16,384 MiB), while keeping 8–12 GB GPUs on sparse
/// tile-mapped buffers.
const GEOMETRY_WHOLE_VRAM: u64 = 14 << 30;

/// Physical system RAM threshold for committing streamed geometry buffers
/// whole: 20 GiB.
///
/// Under WDDM a committed `D3D12_HEAP_TYPE_DEFAULT` buffer is charged 1:1 to
/// Windows commit (so it can be paged out on eviction), even while it is
/// resident in VRAM: `Evict` does not lower the charge, only releasing the
/// resource does. A whole buffer therefore charges every byte of its width,
/// where a tile-mapped one charges only the chunks that hold live pieces.
/// 20 GiB includes 24 GB and larger systems (firmware and integrated GPU
/// reserve keep the reported size below 24 GiB, as `GEOMETRY_WHOLE_VRAM` sits
/// below 16 GiB) and keeps 16 GB systems, and an unknown size (0), on
/// tile-mapped buffers.
const GEOMETRY_WHOLE_RAM: u64 = 20 << 30;

/// Whether a host with `dedicated_vram` bytes of dedicated VRAM and
/// `physical_ram` bytes of physical system RAM commits streamed geometry
/// buffers whole instead of tile-mapping them.
#[inline]
fn geometry_whole_fits(dedicated_vram: u64, physical_ram: u64) -> bool {
    dedicated_vram >= GEOMETRY_WHOLE_VRAM && physical_ram >= GEOMETRY_WHOLE_RAM
}

impl Sparse {
    /// A reserved buffer of `size` bytes (on `chunk`, whole tiles) starting in `state`, with
    /// unordered access, nothing mapped. `None` below the tiled resources tier its class needs
    /// ([`Class::tier`]), for streamed geometry on hosts with at least 14 GiB dedicated VRAM and
    /// 20 GiB physical RAM, or where it cannot be made (said once): the caller makes the buffer
    /// whole.
    pub(crate) fn new(size: u64, chunk: u64, state: D3D12_RESOURCE_STATES, class: Class) -> Option<Arc<Sparse>> {
        let host = crate::host::host()?;
        // Streamed geometry on a host with >= 14 GiB dedicated VRAM and >= 20 GiB
        // physical RAM: commit whole instead of tile-mapping, with no
        // `UpdateTileMappings` on the graphics queue ahead of the pieces' bytes.
        // `pieces` commits a DEFAULT buffer whole when `None` is returned, and WDDM
        // charges all of it to Windows commit although it lies in VRAM
        // (`GEOMETRY_WHOLE_RAM`), so with less RAM the buffers stay tile-mapped and
        // charge only their mapped chunks.
        let (vram, ram) = if class == Class::Geometry {
            (host.adapter_memory(), crate::hwinfo::ram_bytes())
        } else {
            (0, 0)
        };
        if class == Class::Geometry && geometry_whole_fits(vram, ram) {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!(
                    vram_mb = vram >> 20,
                    ram_mb = ram >> 20,
                    "streamed geometry: buffers committed whole, not tile-mapped \
                     (dedicated VRAM >= 14 GiB and physical RAM >= 20 GiB)"
                );
            });
            return None;
        }
        if tier(&host.device) < class.tier() || chunk == 0 || !chunk.is_multiple_of(TILE) {
            return None;
        }
        let width = round_up_to_chunk(size, chunk)?;
        if width / chunk > u64::from(u32::MAX) {
            return None;
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: width,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        let r = unsafe { host.device.CreateReservedResource(&desc, state, None, &mut made) };
        let Some(resource) = r.as_ref().ok().and(made) else {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(error = ?r.err(), size, "a reserved buffer could not be made: made whole instead (said once)");
            });
            return None;
        };
        // Said only once a reserved buffer exists, so it never contradicts a
        // whole buffer made for another reason (tier, `LARP_WINE_NO_SPARSE`,
        // `LARP_RT_WHOLE`, a failed creation).
        if class == Class::Geometry && vram >= GEOMETRY_WHOLE_VRAM {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!(
                    vram_mb = vram >> 20,
                    ram_mb = ram >> 20,
                    "streamed geometry: buffers tile-mapped, not committed whole \
                     (dedicated VRAM >= 14 GiB but physical RAM < 20 GiB)"
                );
            });
        }
        let id = {
            let mut r = registry();
            let id = r.next;
            r.next += 1;
            r.buffers.insert(
                id,
                Entry { resource: resource.clone(), chunk, width, class, chunks: BTreeMap::new(), dead: false },
            );
            id
        };
        BUFFERS[class as usize].fetch_add(1, Ordering::Relaxed);
        RESERVED[class as usize].fetch_add(width, Ordering::Relaxed);
        Some(Arc::new(Sparse { id, resource, width, chunk, class }))
    }

    /// The buffer (its width the size asked for, on its chunk).
    pub(crate) fn resource(&self) -> &ID3D12Resource {
        &self.resource
    }

    /// A span of the `len` bytes at `at` (from its start): every chunk they touch counts a user
    /// more, and one with no memory takes a piece of a heap now. `None` (counted, said once)
    /// where a piece cannot be had: nothing is taken. `None` too for bytes past its end (not
    /// reached: its users' ranges lie in it).
    pub(crate) fn span(self: &Arc<Self>, at: u64, len: u64) -> Option<Span> {
        let (first, last) = span_chunks(self.width, self.chunk, at, len)?;
        let host = crate::host::host()?;
        let mut r = registry();
        let Registry { buffers, to_map, idle, .. } = &mut *r;
        let entry = buffers.get_mut(&self.id)?;
        for c in first..=last {
            if let Some(k) = entry.chunks.get_mut(&c) {
                k.users += 1;
                if k.idle_at.take().is_some() {
                    idle.left(entry.chunk);
                }
                continue;
            }
            match crate::heaps::tiles(&host.device, crate::heaps::Kind::Card, self.class.pool(), self.chunk) {
                Some(tiles) => {
                    entry.chunks.insert(c, Chunk { users: 1, tiles, mapped: false, idle_at: None });
                    to_map.insert((self.id, c));
                    HELD[self.class as usize].fetch_add(self.chunk, Ordering::Relaxed);
                }
                None => {
                    if c > first {
                        release(&mut r, self.id, first, c - 1);
                    }
                    REFUSED[self.class as usize].fetch_add(1, Ordering::Relaxed);
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| {
                        tracing::warn!(
                            bytes = self.chunk,
                            "no heap memory for a chunk of a reserved buffer: what would use it is refused (said once, \
                             counted)"
                        );
                    });
                    return None;
                }
            }
        }
        if !r.to_map.is_empty() {
            PENDING.store(true, Ordering::Release);
        }
        Some(Span { sparse: self.clone(), first, last })
    }
}

impl Drop for Sparse {
    /// Its chunks that are not mapped give their pieces back now; those mapped are mapped to
    /// NULL at the next [`send`], and the buffer goes then. (No span of it is left: each holds
    /// it.)
    fn drop(&mut self) {
        let ended = {
            let mut r = registry();
            let Some(entry) = r.buffers.get_mut(&self.id) else { return };
            let before = entry.chunks.len() as u64;
            entry.chunks.retain(|_, k| k.mapped);
            let freed = before - entry.chunks.len() as u64;
            HELD[self.class as usize].fetch_sub(freed * self.chunk, Ordering::Relaxed);
            if entry.chunks.is_empty() {
                RESERVED[self.class as usize].fetch_sub(self.width, Ordering::Relaxed);
                BUFFERS[self.class as usize].fetch_sub(1, Ordering::Relaxed);
                r.buffers.remove(&self.id).map(|e| e.resource)
            } else {
                entry.dead = true;
                r.dead.push(self.id);
                PENDING.store(true, Ordering::Release);
                None
            }
        };
        // (a submission running now may have used it)
        if let Some(resource) = ended {
            crate::host::retire(resource);
        }
    }
}

impl Span {
    /// Its chunks: the buffer's id, the first and the last.
    pub(crate) fn chunks(&self) -> (u64, u32, u32) {
        (self.sparse.id, self.first, self.last)
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        release(&mut registry(), self.sparse.id, self.first, self.last);
    }
}

/// Chunks `first` to `last` of buffer `id` count a user less (under [`SPARSE`]'s lock). One
/// left with none gives its piece back if it is not mapped (nothing on a queue maps it), else
/// stands idle from now.
fn release(r: &mut Registry, id: u64, first: u32, last: u32) {
    let Registry { buffers, to_map, idle, .. } = r;
    let Some(entry) = buffers.get_mut(&id) else { return };
    let now = crate::host::now_us();
    for c in first..=last {
        let Some(k) = entry.chunks.get_mut(&c) else { continue };
        k.users = k.users.saturating_sub(1);
        if k.users > 0 {
            continue;
        }
        if k.mapped {
            k.idle_at = Some(now);
            idle.rests(now, id, c, entry.chunk);
            LOOK_AT.fetch_min(now + IDLE_US, Ordering::Relaxed);
        } else {
            entry.chunks.remove(&c);
            to_map.remove(&(id, c));
            HELD[entry.class as usize].fetch_sub(entry.chunk, Ordering::Relaxed);
        }
    }
}

/// A mapping to send: tiles of `resource` from `tile`, `tiles` of them, to a heap's tiles from
/// the second of `heap`, or to NULL.
struct Op {
    resource: ID3D12Resource,
    tile: u32,
    tiles: u32,
    heap: Option<(ID3D12Heap, u32)>,
}

/// The buffers' queue operations, ahead of the lists of the submission being prepared
/// (`Host::submit`, under the submission lock): every taken chunk mapped; every chunk idle for
/// [`IDLE_US`] over what is kept ([`kept_idle`]), and every mapped chunk of a buffer that ended,
/// mapped to NULL, its piece going back once this submission has finished (and an ended buffer
/// with it).
pub(crate) fn send(host: &crate::host::Host) {
    let look_at = LOOK_AT.load(Ordering::Relaxed);
    let now = if look_at == u64::MAX { 0 } else { crate::host::now_us() };
    if !PENDING.load(Ordering::Acquire) && (look_at == u64::MAX || now < look_at) {
        return;
    }
    // (asked before the registry's lock: it takes one of its own)
    let keep = if now < look_at { u64::MAX } else { kept_idle(room()) };
    let (mut maps, mut unmaps) = (Vec::new(), Vec::new());
    let mut back: Vec<crate::heaps::Tiles> = Vec::new();
    let mut ended: Vec<ID3D12Resource> = Vec::new();
    {
        let mut r = registry();
        let Registry { buffers, to_map, idle, dead, .. } = &mut *r;
        for (id, c) in std::mem::take(to_map) {
            let Some(e) = buffers.get_mut(&id) else { continue };
            let Some(k) = e.chunks.get_mut(&c) else { continue };
            if k.mapped {
                continue;
            }
            k.mapped = true;
            let tiles = (e.chunk / TILE) as u32;
            maps.push(Op {
                resource: e.resource.clone(),
                tile: c * tiles,
                tiles,
                heap: Some((k.tiles.heap().clone(), (k.tiles.at() / TILE) as u32)),
            });
            MAPPED[e.class as usize].fetch_add(1, Ordering::Relaxed);
            MAPS[e.class as usize].fetch_add(1, Ordering::Relaxed);
        }
        while look_at <= now {
            let rests_still = |at: u64, id: u64, c: u32| {
                let e = buffers.get(&id).filter(|e| !e.dead)?;
                let k = e.chunks.get(&c)?;
                (k.mapped && k.users == 0 && k.idle_at == Some(at)).then_some(e.chunk)
            };
            let Some((id, c)) = idle.next_due(unmaps.len(), now, keep, rests_still) else { break };
            let Some(e) = buffers.get_mut(&id) else { continue };
            let Some(k) = e.chunks.remove(&c) else { continue };
            let tiles = (e.chunk / TILE) as u32;
            unmaps.push(Op { resource: e.resource.clone(), tile: c * tiles, tiles, heap: None });
            back.push(k.tiles);
            let class = e.class as usize;
            MAPPED[class].fetch_sub(1, Ordering::Relaxed);
            UNMAPS[class].fetch_add(1, Ordering::Relaxed);
            HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
        }
        for id in std::mem::take(dead) {
            let Some(e) = buffers.remove(&id) else { continue };
            let (tiles, class) = ((e.chunk / TILE) as u32, e.class as usize);
            for (c, k) in e.chunks {
                if k.idle_at.is_some() {
                    idle.left(e.chunk);
                }
                unmaps.push(Op { resource: e.resource.clone(), tile: c * tiles, tiles, heap: None });
                back.push(k.tiles);
                MAPPED[class].fetch_sub(1, Ordering::Relaxed);
                UNMAPS[class].fetch_add(1, Ordering::Relaxed);
                HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
            }
            RESERVED[class].fetch_sub(e.width, Ordering::Relaxed);
            BUFFERS[class].fetch_sub(1, Ordering::Relaxed);
            ended.push(e.resource);
        }
        PENDING.store(!to_map.is_empty() || !dead.is_empty(), Ordering::Release);
        if look_at <= now {
            LOOK_AT.store(idle.look_at(now), Ordering::Relaxed);
        }
    }
    if !unmaps.is_empty() {
        host.tiles_send(true, |queue| update(queue, &mut unmaps));
    }
    if !maps.is_empty() {
        host.tiles_send(false, |queue| update(queue, &mut maps));
    }
    // The buffers before their pieces: no buffer left maps a piece given back.
    if !back.is_empty() || !ended.is_empty() {
        crate::host::retire((ended, back));
    }
}

/// `ops` on `queue`: one `UpdateTileMappings` a buffer and heap (to NULL: a buffer).
fn update(queue: &ID3D12CommandQueue, ops: &mut [Op]) {
    let key = |o: &Op| (o.resource.as_raw() as usize, o.heap.as_ref().map_or(0, |h| h.0.as_raw() as usize));
    ops.sort_by_key(key);
    for group in ops.chunk_by(|a, b| key(a) == key(b)) {
        let coords: Vec<D3D12_TILED_RESOURCE_COORDINATE> =
            group.iter().map(|o| D3D12_TILED_RESOURCE_COORDINATE { X: o.tile, Y: 0, Z: 0, Subresource: 0 }).collect();
        let sizes: Vec<D3D12_TILE_REGION_SIZE> =
            group.iter().map(|o| D3D12_TILE_REGION_SIZE { NumTiles: o.tiles, UseBox: false.into(), ..Default::default() }).collect();
        let flags: Vec<D3D12_TILE_RANGE_FLAGS> = group
            .iter()
            .map(|o| if o.heap.is_some() { D3D12_TILE_RANGE_FLAG_NONE } else { D3D12_TILE_RANGE_FLAG_NULL })
            .collect();
        let offsets: Vec<u32> = group.iter().map(|o| o.heap.as_ref().map_or(0, |h| h.1)).collect();
        let counts: Vec<u32> = group.iter().map(|o| o.tiles).collect();
        let n = group.len() as u32;
        let began = std::time::Instant::now();
        // SAFETY: our queue, a live reserved buffer and heap; arrays of `n` each; the regions lie
        // in the buffer and the heap ranges in the heap (pieces of it).
        unsafe {
            queue.UpdateTileMappings(
                &group[0].resource,
                n,
                Some(coords.as_ptr()),
                Some(sizes.as_ptr()),
                group[0].heap.as_ref().map(|h| &h.0),
                n,
                Some(flags.as_ptr()),
                Some(offsets.as_ptr()),
                Some(counts.as_ptr()),
                D3D12_TILE_MAPPING_FLAG_NONE,
            );
        }
        larp_core::hitches::add_since(larp_core::hitches::Counter::TileMaps, larp_core::hitches::Counter::TileMapUs, began);
    }
}

/// A class's counts for the ray-tracing report.
#[cfg(feature = "diagnostics")]
pub(crate) struct Counts {
    /// The device's tiled resources tier (0: none, or not asked yet).
    pub(crate) tier: i32,
    /// Reserved buffers alive, their bytes, bytes with memory (chunks taken or mapped), chunks
    /// mapped.
    pub(crate) buffers: u64,
    pub(crate) reserved: u64,
    pub(crate) held: u64,
    pub(crate) mapped: u64,
    /// Since the start: buffers made whole in place of reserved ones, spans refused for want
    /// of heap memory.
    pub(crate) whole: u64,
    pub(crate) refused: u64,
    /// Since the last report: chunks mapped, unmapped.
    pub(crate) maps: u64,
    pub(crate) unmaps: u64,
}

/// [`Counts`] of `class` (the report takes those since the last).
#[cfg(feature = "diagnostics")]
pub(crate) fn counts(class: Class) -> Counts {
    let i = class as usize;
    let get = |a: &[AtomicU64; CLASSES]| a[i].load(Ordering::Relaxed);
    Counts {
        tier: TIER.load(Ordering::Relaxed).max(0),
        buffers: get(&BUFFERS),
        reserved: get(&RESERVED),
        held: get(&HELD),
        mapped: get(&MAPPED),
        whole: get(&WHOLE),
        refused: get(&REFUSED),
        maps: MAPS[i].swap(0, Ordering::Relaxed),
        unmaps: UNMAPS[i].swap(0, Ordering::Relaxed),
    }
}

#[cfg(test)]
mod span_tests {
    use super::*;

    /// Ample system RAM, so only the VRAM side decides.
    const RAM_32GB: u64 = 32 << 30;

    #[test]
    fn geometry_whole_threshold_includes_16gb_cards_with_os_reserve_and_excludes_12gb() {
        // Unknown (0), 8 GB, and 12 GB cards stay sparse/tiled.
        assert!(!geometry_whole_fits(0, RAM_32GB));
        assert!(!geometry_whole_fits(8 << 30, RAM_32GB));
        assert!(!geometry_whole_fits(12 << 30, RAM_32GB));
        assert!(!geometry_whole_fits((14 << 30) - 1, RAM_32GB));
        // 14 GiB boundary and 16 GB cards with slightly < 16,384 MiB reported VRAM.
        assert!(geometry_whole_fits(14 << 30, RAM_32GB));
        assert!(geometry_whole_fits(16_064 << 20, RAM_32GB));
        assert!(geometry_whole_fits(16_338 << 20, RAM_32GB));
        assert!(geometry_whole_fits(24 << 30, RAM_32GB));
    }

    #[test]
    fn geometry_whole_needs_20gib_ram_so_16gb_systems_stay_tiled() {
        // A whole DEFAULT buffer is charged to Windows commit in full, so a
        // 16 GB system keeps tile-mapped buffers whatever its card has.
        for vram in [16_338u64 << 20, 24 << 30] {
            // Unknown (0), 16 GB as installed, 16 GB as Windows reports it, and the boundary.
            assert!(!geometry_whole_fits(vram, 0), "vram {vram}: unknown RAM");
            assert!(
                !geometry_whole_fits(vram, 15_900 << 20),
                "vram {vram}: 16 GB reported"
            );
            assert!(!geometry_whole_fits(vram, 16 << 30), "vram {vram}: 16 GiB");
            assert!(
                !geometry_whole_fits(vram, (20 << 30) - 1),
                "vram {vram}: 20 GiB - 1"
            );
            // The boundary, 24 GB as Windows reports it, and 32 GB.
            assert!(geometry_whole_fits(vram, 20 << 30), "vram {vram}: 20 GiB");
            assert!(
                geometry_whole_fits(vram, 23_800 << 20),
                "vram {vram}: 24 GB reported"
            );
            assert!(geometry_whole_fits(vram, 32 << 30), "vram {vram}: 32 GiB");
        }
        // The failing configuration: a 16 GB card in a 16 GB PC stays tiled;
        // the same card with 24 or 32 GB of RAM commits whole.
        assert!(!geometry_whole_fits(16_338 << 20, 15_900 << 20));
        assert!(!geometry_whole_fits(16_338 << 20, 16 << 30));
        assert!(geometry_whole_fits(16_338 << 20, 24 << 30));
        assert!(geometry_whole_fits(16_338 << 20, 32 << 30));
        // Ample RAM does not lift a 12 GB card (control for the VRAM side).
        assert!(!geometry_whole_fits(12 << 30, 32 << 30));
    }

    #[test]
    fn a_16gb_card_in_a_32gb_pc_commits_geometry_whole() {
        // Both sides as Windows reports them, not as installed: DXGI's
        // DedicatedVideoMemory of a 16 GB card (an RX 9070's included) is a
        // little under 16,384 MiB, GlobalMemoryStatusEx's total of a 32 GB
        // PC a little under 32 GiB (firmware keeps some back, more with an
        // integrated GPU's carve-out).
        for vram in [15_800u64 << 20, 16_304 << 20, 16_368 << 20] {
            for ram in [30_000u64 << 20, 31_900 << 20, 32 << 30] {
                assert!(
                    geometry_whole_fits(vram, ram),
                    "vram {} MiB, ram {} MiB",
                    vram >> 20,
                    ram >> 20
                );
            }
        }
    }

    #[test]
    fn rounds_nonempty_width_without_overflow() {
        assert_eq!(round_up_to_chunk(0, 4), Some(4));
        assert_eq!(round_up_to_chunk(4, 4), Some(4));
        assert_eq!(round_up_to_chunk(5, 4), Some(8));
        assert_eq!(round_up_to_chunk(u64::MAX, 4), None);
        assert_eq!(round_up_to_chunk(1, 0), None);
    }

    #[test]
    fn span_uses_one_byte_for_zero_length_and_clamps_to_width() {
        assert_eq!(span_chunks(16, 4, 3, 0), Some((0, 0)));
        assert_eq!(span_chunks(16, 4, 3, 2), Some((0, 1)));
        assert_eq!(span_chunks(16, 4, 12, 100), Some((3, 3)));
        assert_eq!(span_chunks(16, 4, 16, 1), None);
    }

    #[test]
    fn overflowing_span_end_saturates_at_buffer_end() {
        assert_eq!(span_chunks(16, 4, 15, u64::MAX), Some((3, 3)));
        assert_eq!(span_chunks(16, 4, 8, u64::MAX), Some((2, 3)));
    }

    #[test]
    fn wine_no_sparse_is_off_only_for_trimmed_zero() {
        // Unset (or not text: `env::var` errors there too, folded into
        // `None` by the caller) keeps the Wine default, whatever it is.
        assert!(wine_no_sparse(None, true), "unset on Wine");
        assert!(!wine_no_sparse(None, false), "unset off Wine");
        // The literal `0` -- with the trailing space cmd keeps
        // (`set LARP_WINE_NO_SPARSE=0 && ...` stores `"0 "`) gone --
        // undoes the workaround on either default.
        for value in ["0", "0 ", " 0", " 0\r"] {
            assert!(!wine_no_sparse(Some(value), true), "{value:?} on Wine");
            assert!(!wine_no_sparse(Some(value), false), "{value:?} off Wine");
        }
        // `0` is the only off word here (see the variable's docs): any
        // other set value asks for no reserved buffers, `off` included --
        // the switch words are not widened to this variable.
        for value in ["1", "", "00", "off"] {
            assert!(wine_no_sparse(Some(value), false), "{value:?}");
        }
    }

    #[test]
    fn kept_idle_follows_the_cards_room() {
        assert_eq!(kept_idle(None), 0, "the room is not known");
        assert_eq!(kept_idle(Some(0)), 0, "over the target: as if nothing were kept");
        assert_eq!(kept_idle(Some(256 << 20)), 32 << 20);
        assert_eq!(kept_idle(Some(8 << 30)), KEPT_MOST);
    }

    #[test]
    fn the_oldest_idle_chunks_go_and_the_newest_are_kept() {
        let mut idle = Idle { queue: VecDeque::new(), bytes: 0 };
        for c in 0..4u32 {
            idle.rests(u64::from(c), 7, c, TILE);
        }
        // Chunk 1 has a user again.
        idle.left(TILE);
        let rests = |_: u64, _: u64, c: u32| (c != 1).then_some(TILE);
        assert_eq!(idle.due(IDLE_US - 1, 0, rests), None, "none has rested long enough");
        assert_eq!(idle.due(IDLE_US + 3, 2 * TILE, rests), Some((7, 0)));
        assert_eq!(idle.due(IDLE_US + 3, 2 * TILE, rests), None, "two are kept");
        assert_eq!(idle.look_at(IDLE_US + 3), IDLE_US + 3 + KEPT_LOOK_US);
        // The room is gone: they go too.
        assert_eq!(idle.due(IDLE_US + 3, 0, rests), Some((7, 2)));
        assert_eq!(idle.due(IDLE_US + 3, 0, rests), Some((7, 3)));
        assert_eq!((idle.due(IDLE_US + 3, 0, rests), idle.bytes, idle.look_at(0)), (None, 0, u64::MAX));
    }

    #[test]
    fn what_was_kept_goes_over_several_looks_when_the_room_goes() {
        let mut idle = Idle { queue: VecDeque::new(), bytes: 0 };
        let chunks = (KEPT_MOST / TILE) as u32;
        for c in 0..chunks {
            idle.rests(0, 7, c, TILE);
        }
        let (mut now, mut looks, mut gone) = (IDLE_US, 0, 0);
        while idle.look_at(now) != u64::MAX {
            let mut taken = 0;
            while idle.next_due(taken, now, 0, |_, _, _| Some(TILE)).is_some() {
                taken += 1;
            }
            assert!(taken <= UNMAPS_A_LOOK, "{taken} in one look");
            (looks, gone) = (looks + 1, gone + taken);
            now = idle.look_at(now).min(now + KEPT_LOOK_US);
        }
        assert_eq!((gone, idle.bytes), (chunks as usize, 0), "all of it went");
        assert_eq!(looks, 8);
        assert!(now <= IDLE_US + 8 * KEPT_LOOK_US, "within two seconds");
    }

    #[test]
    fn chunks_used_again_do_not_fill_the_queue() {
        let mut idle = Idle { queue: VecDeque::new(), bytes: 0 };
        idle.rests(0, 1, 0, TILE);
        for at in 1..50_000u64 {
            idle.rests(at, 1, 1, TILE);
            idle.left(TILE);
            assert_eq!(idle.due(IDLE_US + at, KEPT_MOST, |_, _, c| (c == 0).then_some(TILE)), None);
        }
        assert!(idle.queue.len() < 2_000, "{} places", idle.queue.len());
    }

    /// A made-up drive: structures of 4 to 260 KB come and go in a block of memory handed out
    /// first fit, 40 a second at 60 submissions a second, each let go after 5 to 65 s. The
    /// submissions that map or unmap chunks, of `minutes` of it after two, and the most idle bytes.
    fn drive(keep: u64, minutes: u64) -> (u64, u64) {
        const BLOCK: u64 = 512 << 20;
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut free = BTreeMap::from([(0u64, BLOCK)]);
        let mut alive: BTreeSet<(u64, u64, u64)> = BTreeSet::new();
        // A chunk with memory: its users, since when it has had none.
        let mut chunks: BTreeMap<u32, (u32, Option<u64>)> = BTreeMap::new();
        let mut idle = Idle { queue: VecDeque::new(), bytes: 0 };
        let (mut sends, mut most) = (0, 0);
        for submission in 0..(minutes + 2) * 3600 {
            let now = submission * 1_000_000 / 60;
            let mut maps = 0;
            while let Some(&(until, at, len)) = alive.first().filter(|s| s.0 <= now) {
                alive.remove(&(until, at, len));
                let (mut from, mut to) = (at, at + len);
                if let Some(n) = free.remove(&to) {
                    to += n;
                }
                if let Some((&before, &n)) = free.range(..at).next_back().filter(|(b, n)| **b + **n == at) {
                    from = before;
                    debug_assert!(n > 0);
                }
                free.insert(from, to - from);
                let (first, last) = span_chunks(BLOCK, TILE, at, len).unwrap();
                for c in first..=last {
                    let k = chunks.get_mut(&c).unwrap();
                    k.0 -= 1;
                    if k.0 == 0 {
                        k.1 = Some(now);
                        idle.rests(now, 0, c, TILE);
                    }
                }
            }
            for _ in 0..if submission % 3 == 0 { 2 } else { 0 } {
                let len = (4096 + next() % (256 << 10)).next_multiple_of(256);
                let (&at, &n) = free.iter().find(|f| *f.1 >= len).expect("room in the block");
                free.remove(&at);
                if n > len {
                    free.insert(at + len, n - len);
                }
                alive.insert((now + 5_000_000 + next() % 60_000_000, at, len));
                let (first, last) = span_chunks(BLOCK, TILE, at, len).unwrap();
                for c in first..=last {
                    let k = chunks.entry(c).or_insert_with(|| {
                        maps += 1;
                        (0, None)
                    });
                    k.0 += 1;
                    if k.1.take().is_some() {
                        idle.left(TILE);
                    }
                }
            }
            let mut unmaps = 0;
            while let Some((_, c)) = idle.due(now, keep, |at, _, c| chunks.get(&c).is_some_and(|k| k.1 == Some(at)).then_some(TILE)) {
                chunks.remove(&c);
                unmaps += 1;
            }
            most = most.max(idle.bytes);
            if submission >= 2 * 3600 {
                sends += u64::from(maps > 0) + u64::from(unmaps > 0);
            }
        }
        (sends, most)
    }

    /// `--nocapture` prints the figures the comment on [`kept_idle`] goes by.
    #[test]
    fn keeping_idle_chunks_saves_most_of_a_drives_mappings() {
        let (before, _) = drive(0, 3);
        let (after, most) = drive(KEPT_MOST, 3);
        println!("tile mapping calls in 3 minutes: {before} with none kept, {after} kept; {} MB idle at most", most >> 20);
        assert!(after * 5 < before, "{after} calls against {before}");
        assert!(most < 2 * KEPT_MOST);
    }
}
