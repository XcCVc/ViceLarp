//! Mesh draws on a card without mesh shaders (`larp_shader::emit::mesh_emulated`,
//! `crate::pipeline::host::meshemu`): a dispatch of the mesh program as a compute program into
//! [`Arena`], then an indexed draw that reads what it stored.
//!
//! # Order
//!
//! A **run** is the mesh draws of a title list with nothing but other draws and the state they
//! are drawn with between them ([`HostList::breaks_mesh_run`]). The title orders nothing within
//! it: whatever a draw of it writes, no mesh program of it may read. So its dispatches may run
//! before all its draws, each with a place of its own in the arena, and its draws of every kind
//! keep their order. A run costs, beside the title's barriers:
//!
//! - a wait for everything ahead of its first dispatch ([`crate::barriers::sync_wait`]). The
//!   title's barriers name the stage its mesh programs run in, which is not the compute stage
//!   here; and the arena is written again from its start, which draws of the run before, in this
//!   list or another, may still read.
//! - a wait between its first dispatch and the first draw ([`crate::barriers::Wait::WindowCull`]:
//!   compute shaders' writes, for any access), and one more for all the others: at the second
//!   mesh draw `crate::list` cuts the title's list, and the part before the cut takes the run's
//!   dispatches from there on (`crate::list`'s `mesh_draw`). They are bound in a draw state of
//!   their own there ([`State::mesh_side`]), so that the title's stays as the draws need it.
//! - for an indirect draw one more, for the arguments [`prepare`] writes, and it goes into no
//!   part before the cut: its dispatches and waits are recorded where it is.
//!
//! The arena is the direct queue's alone (no other queue draws), whose lists run in the order
//! of their submission: since each run waits for everything before it, lists recorded side by
//! side can all use it from its start.
//!
//! # What does not fit
//!
//! A direct draw larger than the arena is made in pieces, each a run of its own. The groups of
//! an indirect one are not known when it is recorded: those past its place are dropped, counted
//! by the card, and said once ([`say_dropped`]).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT;
use windows::core::s;

use super::{Arg, InputKey, Root, SlotTable, State, UploadBlock, emit_topology, group_base, host_signature, set};
use crate::barriers::{Wait, sync_wait, wait};
use crate::host::{HostList, host};
use crate::hostmem::Pool;
use crate::pipeline::host::HostPipeline;
use crate::pipeline::host::meshemu::Emulated;

/// The bytes of the arena: records and indices of the dispatches of one run. A group of 64
/// vertices with eight outputs and 126 triangles takes 10 KiB.
const ARENA: u64 = if cfg!(test) { 4 << 20 } else { 128 << 20 };
/// The most of it one indirect draw's place takes.
const INDIRECT_MOST: u64 = ARENA / 2;
/// The most records of one indirect execution that are drawn.
const RECORDS_MOST: u32 = 64;
/// Places in the arena begin on this many bytes.
const ALIGNMENT: u64 = 256;
/// The most groups of a mesh dispatch (D3D12's limit).
const GROUPS_MOST: u32 = 65_535;

/// Dispatches, waits and draws recorded for mesh draws, the arena bytes they were given, and the
/// host lists more than without the runs' parts of their own.
pub(crate) static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const DISPATCHES: usize = 0;
const WAITS: usize = 1;
const DRAWS: usize = 2;
const BYTES: usize = 3;
const LISTS: usize = 4;

fn count(what: usize, n: u64) {
    COUNTS[what].fetch_add(n, Ordering::Relaxed);
}

/// The card memory the dispatches write and the draws read, for the life of the process.
struct Arena {
    _buffer: ID3D12Resource,
    gpu: u64,
}

fn arena() -> Option<&'static Arena> {
    static MADE: OnceLock<Option<Arena>> = OnceLock::new();
    MADE.get_or_init(|| {
        let host = host()?;
        let made = crate::heaps::buffer(
            &host.device,
            crate::heaps::Kind::Card,
            Pool::Bind,
            ARENA,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        )
        .or_else(|| host.uav_buffer(Pool::Bind, ARENA));
        let Some(buffer) = made else {
            tracing::error!(bytes = ARENA, "mesh draws: no memory for what their dispatches write, none is drawn");
            return None;
        };
        crate::host::name(&buffer, || "mesh programs' output".to_owned());
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        Some(Arena { _buffer: buffer, gpu })
    })
    .as_ref()
}

/// Byte offsets in the arena of a dispatch's records and of its index list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    records: u64,
    indices: u64,
}

/// The place of `groups` groups of `e` that begins `at` bytes into the arena, and its end.
fn place(e: &Emulated, groups: u32, at: u64) -> (Place, u64) {
    let indices = (at + e.shape.record_bytes_of(groups)).next_multiple_of(ALIGNMENT);
    let end = (indices + e.shape.indices_of(groups) * 4).next_multiple_of(ALIGNMENT);
    (Place { records: at, indices }, end)
}

/// The most groups of `e` that fit a place of `bytes` bytes, at least one and at most what a
/// dispatch runs.
fn groups_in(e: &Emulated, bytes: u64) -> u32 {
    let group = e.shape.record_bytes_of(1) + e.shape.indices_of(1) * 4;
    // (Both parts of a place may be rounded up.)
    (((bytes - 2 * ALIGNMENT) / group.max(1)) as u32).clamp(1, GROUPS_MOST)
}

/// What a mesh draw asks for, set ahead of `State::prepare_for`.
#[derive(Clone)]
pub(super) enum Work {
    Groups(u32),
    /// Records of three group counts, `stride` bytes apart at a GPU address, and the address of
    /// their count if the title gives one.
    Indirect {
        arguments: u64,
        count: Option<u64>,
        stride: u32,
        records: u32,
    },
}

/// The draws that stand for a mesh draw, ready to be recorded.
#[derive(Clone)]
enum Draws {
    Direct {
        place: Place,
        indices: u32,
    },
    /// Arguments [`prepare`] wrote ([`MADE_BYTES`] a record), and where record 0 and each next
    /// one have their place.
    Indirect {
        made: (ID3D12Resource, u64),
        records: u32,
        first: Place,
        step: u64,
    },
}

/// A list's mesh draws, in its draw state. None on a card with mesh shaders.
#[derive(Default)]
pub(super) struct Recording {
    /// The run in progress: the host list its draws are recorded into and what ended runs there
    /// so far ([`HostList::mesh_breaks`]), and the bytes of the arena it has used.
    run: Option<((u64, u64), u64)>,
    work: Option<Work>,
    draws: Option<Draws>,
    /// For the program's dword (`larp_shader::emit::USER_MESH_CORNERS`).
    corners: bool,
    /// What the list's runs bind in the part ahead of their draws, kept when `follows` ends.
    side: Option<Box<State>>,
    /// `side` has the title's graphics root arguments as its compute ones, and is told each it
    /// sets.
    follows: bool,
}

impl Recording {
    pub(super) fn clear(&mut self) {
        self.run = None;
        self.work = None;
        self.draws = None;
        self.corners = false;
        if std::mem::take(&mut self.follows)
            && let Some(side) = &mut self.side
        {
            side.clear();
        }
    }
}

/// Behind the dispatches of a run in `ahead`, the part before the one its draws are in.
pub(crate) fn end_run(ahead: &HostList) {
    wait(ahead, Wait::WindowCull);
    count(WAITS, 1);
}

/// The [`InputKey`] of the arena as the index buffer of host list `list`: no title index
/// buffer's (theirs ends in 0).
fn arena_key(list: &HostList) -> InputKey {
    ((list.id(), 0), 0, 0, u32::MAX)
}

impl State {
    /// The next mesh draw prepared is `work`.
    pub(super) fn mesh_work(&mut self, work: Work) {
        self.mesh.get_or_insert_default().work = Some(work);
    }

    /// Whether the emulated mesh program bound now is to name corners, for its dword.
    pub(super) fn mesh_corners(&self) -> bool {
        self.mesh.as_ref().is_some_and(|m| m.corners)
    }

    /// The draw state of the dispatches ahead of the title's draws, while it follows this one.
    pub(super) fn mesh_side(&mut self) -> Option<&mut State> {
        self.mesh.as_mut().filter(|m| m.follows)?.side.as_deref_mut()
    }

    /// The title bound the view table at `handle` at graphics root parameter `slot`, `filled`
    /// since it was last bound: what describes it, for [`State::mesh_side`].
    pub(super) fn mesh_side_table(&mut self, slot: u32, handle: u64, filled: bool) {
        let s = slot as usize;
        let described = self.table_slots[0][s].described;
        let Some(side) = self.mesh_side() else { return };
        let slots = &mut side.table_slots[1];
        if slots.len() <= s {
            slots.resize_with(s + 1, SlotTable::default);
        }
        let at = &mut slots[s];
        if filled {
            at.built.prior = at.built.made;
        }
        if filled || at.table != handle || at.described != described {
            (at.table, at.described, at.built.made) = (handle, described, false);
        }
        set(&mut side.compute, slot, Root::Table(handle));
    }

    /// Whether the run in progress in `list` takes a direct mesh draw of `groups` groups with the
    /// pipeline set now: nothing ended it, and its output fits behind the others'.
    pub(crate) fn mesh_run_takes(&self, list: &HostList, groups: u32) -> bool {
        #[cfg(test)]
        if RUNS.get() == Runs::Single {
            return false;
        }
        let Some((at, used)) = self.mesh.as_ref().and_then(|m| m.run) else {
            return false;
        };
        let pipeline = self.pipeline as crate::object::This;
        if at != (list.id(), list.mesh_breaks()) || crate::pipeline::is_skipped(pipeline) {
            return false;
        }
        let Some(e) = crate::pipeline::host_pipeline(pipeline).and_then(|p| p.emulated.as_ref()) else {
            return false;
        };
        used + place(e, groups.min(GROUPS_MOST), 0).1 <= ARENA
    }

    /// The title's list was cut within a run: `ahead`, the part before the cut, takes the run's
    /// dispatches from here on.
    pub(crate) fn mesh_run_cut(&mut self, ahead: &HostList) {
        let mut mesh = self.mesh.take().unwrap_or_default();
        let mut side = mesh.side.take().unwrap_or_default();
        side.mark_used();
        if !mesh.follows {
            mesh.follows = true;
            side.pipeline = self.pipeline;
            side.heaps = self.heaps;
            side.compute.clone_from(&self.graphics);
            let from = &self.table_slots[0];
            let slots = &mut side.table_slots[1];
            if slots.len() < from.len() {
                slots.resize_with(from.len(), SlotTable::default);
            }
            for (to, from) in slots.iter_mut().zip(from) {
                (to.table, to.described, to.built.made) = (from.table, from.described, false);
            }
            side.upload_blocks.extend(self.upload_blocks.iter().map(|b| UploadBlock { copy: None, ..*b }));
        }
        // As after a cut ([`State::replay`]): nothing it bound in another host list is there.
        side.part += 1;
        for block in &mut side.upload_blocks {
            block.copy = None;
        }
        side.set_again(ahead);
        mesh.side = Some(side);
        self.mesh = Some(mesh);
        count(LISTS, 1);
    }

    /// The run cut by [`State::mesh_run_cut`] has its draws in `list` from here on, which nothing
    /// but the title's state was recorded into.
    pub(crate) fn mesh_run_goes_on_in(&mut self, list: &HostList) {
        if let Some((at, _)) = self.mesh.as_mut().and_then(|m| m.run.as_mut()) {
            *at = (list.id(), list.mesh_breaks());
        }
    }

    /// `bytes` of the arena for dispatches into `list`, which every earlier use of them has
    /// ended ahead of: the byte offset. Begins a run where none is in progress or the arena is
    /// used up.
    fn mesh_place(&mut self, list: &HostList, bytes: u64) -> u64 {
        let run = &mut self.mesh.get_or_insert_default().run;
        let at = match *run {
            Some((list_at, used)) if list_at == (list.id(), list.mesh_breaks()) && used + bytes <= ARENA => used,
            _ => {
                sync_wait(list);
                count(WAITS, 1);
                0
            }
        };
        *run = Some(((list.id(), list.mesh_breaks()), at + bytes));
        count(BYTES, bytes);
        at
    }

    /// A wait of the run's own in `list`: the run goes on behind it.
    fn mesh_wait(&mut self, list: &HostList, what: Wait) {
        wait(list, what);
        count(WAITS, 1);
        if let Some((at, _)) = self.mesh.as_mut().and_then(|m| m.run.as_mut()) {
            *at = (list.id(), list.mesh_breaks());
        }
    }

    /// Records the dispatches of the mesh draw asked for ([`State::mesh_work`]) with pipeline `p`
    /// and what orders them, into `ahead` if a direct draw is given that ([`State::mesh_run_takes`]),
    /// ahead of the bind of `p` itself; the draws are left for [`State::mesh_draws`]. False if the
    /// draw must be dropped.
    pub(super) fn mesh_dispatches(
        &mut self,
        list: &HostList,
        ahead: Option<&HostList>,
        p: &HostPipeline,
        e: &Emulated,
    ) -> bool {
        let Some(work) = self.mesh.as_mut().and_then(|m| m.work.take()) else {
            return false;
        };
        let Some(arena) = arena() else { return false };
        let draws = match work {
            Work::Groups(groups) => match ahead {
                Some(ahead) if groups != 0 => self.mesh_groups_ahead(list, ahead, e, arena, groups),
                _ => self.mesh_groups(list, p, e, arena, groups),
            },
            Work::Indirect { arguments, count, stride, records } => {
                self.mesh_indirect(list, e, arena, (arguments, count), (stride, records))
            }
        };
        let Some(m) = self.mesh.as_mut() else { return false };
        m.draws = draws;
        m.draws.is_some()
    }

    /// The dispatch of a draw in `list`, in the part before it.
    fn mesh_groups_ahead(
        &mut self,
        list: &HostList,
        ahead: &HostList,
        e: &Emulated,
        arena: &Arena,
        groups: u32,
    ) -> Option<Draws> {
        let (_, bytes) = place(e, groups, 0);
        let (place, _) = place(e, groups, self.mesh_place(list, bytes));
        let side = self.mesh_side()?;
        side.mesh.get_or_insert_default().corners = e.corners;
        if !side.bind(ahead, &e.compute, true) {
            return None;
        }
        side.mesh_outputs(ahead, e, arena, place);
        // SAFETY: an open list with everything set.
        unsafe { ahead.list.Dispatch(groups, 1, 1) };
        count(DISPATCHES, 1);
        Some(Draws::Direct { place, indices: e.shape.indices_of(groups) as u32 })
    }

    fn mesh_groups(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
        e: &Emulated,
        arena: &Arena,
        groups: u32,
    ) -> Option<Draws> {
        if groups == 0 {
            return Some(Draws::Direct { place: Place { records: 0, indices: 0 }, indices: 0 });
        }
        let most = groups_in(e, ARENA);
        let mut first = 0;
        loop {
            let n = (groups - first).min(most);
            let (_, bytes) = place(e, n, 0);
            let (place, _) = place(e, n, self.mesh_place(list, bytes));
            if !self.mesh_bind(list, e) {
                return None;
            }
            self.mesh_outputs(list, e, arena, place);
            let base = group_base(&e.compute).filter(|_| first != 0);
            // SAFETY: an open list with everything set; the parameter is the pipeline's.
            unsafe {
                if let Some((param, dword)) = base {
                    list.list.SetComputeRoot32BitConstant(param, first, dword);
                }
                list.list.Dispatch(n, 1, 1);
            }
            count(DISPATCHES, 1);
            if let Some((param, _)) = base {
                self.sent.forget(true, param);
            }
            self.mesh_wait(list, Wait::WindowCull);
            first += n;
            // (At most 65,535 groups of 256 primitives: below 2^26.)
            let draws = Draws::Direct { place, indices: e.shape.indices_of(n) as u32 };
            if first >= groups {
                return Some(draws);
            }
            if !self.bind(list, p, false) {
                return None;
            }
            self.mesh_record(list, e, arena, &draws);
        }
    }

    fn mesh_indirect(
        &mut self,
        list: &HostList,
        e: &Emulated,
        arena: &Arena,
        (arguments, counter): (u64, Option<u64>),
        (stride, asked): (u32, u32),
    ) -> Option<Draws> {
        let records = asked.min(RECORDS_MOST);
        if records < asked {
            once!(asked, "mesh draws: an indirect one of more than 64 records, the rest are dropped");
        }
        let prepare = prepare()?;
        let signature = host_signature(2, 12)?;
        let most = groups_in(e, INDIRECT_MOST.min(ARENA / u64::from(records.max(1))));
        let (_, step) = place(e, most, 0);
        let at = self.mesh_place(list, step * u64::from(records));
        let (first, _) = place(e, most, at);
        let made = list.indirect_slot(MADE_BYTES * u64::from(records))?;
        // SAFETY: a live buffer.
        let made_gpu = unsafe { made.0.GetGPUVirtualAddress() } + made.1;
        say_dropped(prepare);
        let constants = [
            stride / 4,
            records,
            u32::from(counter.is_some()),
            most,
            e.shape.indices_of(1) as u32,
            (first.indices / 4) as u32,
            (step / 4) as u32,
        ];
        // SAFETY: an open list; our root signature and pipeline; the addresses are of live
        // buffers the list or the process holds.
        unsafe {
            let l = &list.list;
            l.SetComputeRootSignature(&prepare.root);
            l.SetPipelineState(&prepare.pso);
            l.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            l.SetComputeRootShaderResourceView(1, arguments);
            l.SetComputeRootShaderResourceView(2, counter.unwrap_or(arguments));
            l.SetComputeRootUnorderedAccessView(3, made_gpu);
            l.SetComputeRootUnorderedAccessView(4, prepare.notes_gpu);
            l.Dispatch(1, 1, 1);
        }
        count(DISPATCHES, 1);
        self.host_compute_lost();
        self.mesh_wait(list, Wait::ClampAfter);
        if !self.mesh_bind(list, e) {
            return None;
        }
        for i in 0..u64::from(records) {
            let at = i * step;
            self.mesh_outputs(list, e, arena, Place { records: first.records + at, indices: first.indices + at });
            // SAFETY: an open list with everything set; the list holds the arguments.
            unsafe { list.list.ExecuteIndirect(&signature, 1, &made.0, made.1 + i * MADE_BYTES, None, 0) };
            count(DISPATCHES, 1);
        }
        self.mesh_wait(list, Wait::WindowCull);
        Some(Draws::Indirect { made, records, first, step })
    }

    /// Binds the mesh program as compute, with the title's graphics root arguments.
    fn mesh_bind(&mut self, list: &HostList, e: &Emulated) -> bool {
        let swap = |s: &mut State| {
            std::mem::swap(&mut s.graphics, &mut s.compute);
            s.table_slots.swap(0, 1);
        };
        self.mesh.get_or_insert_default().corners = e.corners;
        swap(self);
        let bound = self.bind(list, &e.compute, true);
        swap(self);
        bound
    }

    /// The program's two outputs, at `place`.
    fn mesh_outputs(&mut self, list: &HostList, e: &Emulated, arena: &Arena, place: Place) {
        // SAFETY: an open list with the compute root signature of `e` set; the arena lives as
        // long as the process.
        unsafe {
            self.sent.set(list, true, e.write_records, Arg::Uav, arena.gpu + place.records);
            self.sent.set(list, true, e.write_indices, Arg::Uav, arena.gpu + place.indices);
        }
    }

    /// Records the draws [`State::mesh_dispatches`] left, the graphics pipeline bound.
    pub(super) fn mesh_draws(&mut self, list: &HostList) {
        let pipeline = crate::pipeline::host_pipeline(self.pipeline as crate::object::This);
        let Some(p) = pipeline.map(|p| self.quad_pipeline(p)) else { return };
        let (Some(e), Some(arena)) = (&p.emulated, arena()) else { return };
        if let Some(draws) = self.mesh.as_mut().and_then(|m| m.draws.take()) {
            self.mesh_record(list, e, arena, &draws);
        }
    }

    fn mesh_record(&mut self, list: &HostList, e: &Emulated, arena: &Arena, draws: &Draws) {
        const TRIANGLES: u32 = D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST.0 as u32;
        let l = &list.list;
        let key = arena_key(list);
        if self.input_index != Some(key) {
            // The whole arena once a list: each draw begins at its own first index.
            let view = D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: arena.gpu,
                SizeInBytes: ARENA as u32,
                Format: DXGI_FORMAT_R32_UINT,
            };
            // SAFETY: an open list; the arena lives as long as the process.
            unsafe { l.IASetIndexBuffer(Some(&view)) };
            self.input_index = Some(key);
        }
        let other = !self.topology_set || self.topology != TRIANGLES;
        if other {
            emit_topology(list, TRIANGLES);
        }
        match draws {
            Draws::Direct { indices: 0, .. } => {}
            Draws::Direct { place, indices } => {
                // SAFETY: an open list with the graphics pipeline of `e` and all it reads set.
                unsafe {
                    self.sent.set(list, false, e.read_records, Arg::Srv, arena.gpu + place.records);
                    l.DrawIndexedInstanced(*indices, 1, (place.indices / 4) as u32, 0, 0);
                }
                count(DRAWS, 1);
            }
            Draws::Indirect { made, records, first, step } => {
                let Some(signature) = host_signature(1, 20) else { return };
                for i in 0..u64::from(*records) {
                    // SAFETY: as above; the list holds the arguments, the cache the signature.
                    unsafe {
                        self.sent.set(list, false, e.read_records, Arg::Srv, arena.gpu + first.records + i * step);
                        l.ExecuteIndirect(&signature, 1, &made.0, made.1 + i * MADE_BYTES + 12, None, 0);
                    }
                    count(DRAWS, 1);
                }
            }
        }
        // The title's own is set once, when the title sets it: back for its next draw.
        if other && self.topology_set {
            emit_topology(list, self.topology);
        }
    }
}

/// The arguments [`SOURCE`] writes for a record: a dispatch's three words, then an indexed
/// draw's five.
const MADE_BYTES: u64 = 32;

/// Makes the title's mesh records into the arguments of the dispatches and draws that stand for
/// them. Written for both compilers `D3DCompile` may be (`crate::indirect`).
const SOURCE: &str = r#"
cbuffer Asked : register(b0) {
    uint stride;       // dwords
    uint records;
    uint counted;
    uint most;         // groups a record's place holds
    uint indices;      // of a group
    uint first_index;  // of record 0
    uint next_index;   // from a record's place to the next
};
StructuredBuffer<uint> given : register(t0);
StructuredBuffer<uint> counter : register(t1);
RWStructuredBuffer<uint> made : register(u0);
RWStructuredBuffer<uint> notes : register(u1);
[numthreads(1, 1, 1)]
void main() {
    uint live = records;
    if (counted != 0) {
        live = min(live, counter[0]);
    }
    for (uint i = 0; i < records; i++) {
        uint groups = 0;
        if (i < live) {
            uint at = i * stride;
            groups = given[at];
            // A slot the title has not filled holds ones (`crate::indirect`).
            if (given[at + 1] == 0 || given[at + 2] == 0 || groups > 65535) {
                groups = 0;
            }
        }
        if (groups > most) {
            uint was;
            InterlockedMax(notes[0], groups, was);
            groups = most;
        }
        uint to = i * 8;
        made[to] = groups;
        made[to + 1] = 1;
        made[to + 2] = 1;
        made[to + 3] = groups * indices;
        made[to + 4] = 1;
        made[to + 5] = first_index + i * next_index;
        made[to + 6] = 0;
        made[to + 7] = 0;
    }
}
"#;

struct Prepare {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    /// One word the CPU maps: the most groups a record asked for that did not all fit.
    _notes: ID3D12Resource,
    notes_gpu: u64,
    noted: *const u32,
}
// SAFETY: D3D12 objects are free-threaded, and the mapped word is only read, as a volatile.
unsafe impl Send for Prepare {}
// SAFETY: as above.
unsafe impl Sync for Prepare {}

fn prepare() -> Option<&'static Prepare> {
    static MADE: OnceLock<Option<Prepare>> = OnceLock::new();
    MADE.get_or_init(|| match make_prepare() {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::error!(error = %e, "mesh draws: no pass for the arguments of indirect ones, those are dropped");
            None
        }
    })
    .as_ref()
}

fn make_prepare() -> windows::core::Result<Prepare> {
    let host = host().ok_or_else(windows::core::Error::empty)?;
    let mut code: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; the out pointer is ours.
    unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("mesh arguments"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            None,
        )
    }?;
    let code = code.ok_or_else(windows::core::Error::empty)?;
    let root = crate::host::root_signature_from_params(
        &host.device,
        &[
            crate::host::root_param_constants(0, 7),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        ],
    )?;
    let (notes, noted) = host.shared_buffer(Pool::Bind, 256).ok_or_else(windows::core::Error::empty)?;
    // SAFETY: the blob's own bytes live through the call; the description borrows the root
    // signature and never releases it; a live buffer's address.
    unsafe {
        let pso = host.device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.GetBufferPointer(),
                BytecodeLength: code.GetBufferSize(),
            },
            ..Default::default()
        })?;
        let notes_gpu = notes.GetGPUVirtualAddress();
        Ok(Prepare { root, pso, _notes: notes, notes_gpu, noted: noted.cast() })
    }
}

/// Says once that groups of indirect mesh draws did not fit their place, as lists that have run
/// noted.
fn say_dropped(prepare: &Prepare) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if SAID.is_completed() {
        return;
    }
    // SAFETY: the mapped word lives as long as the process.
    let groups = unsafe { prepare.noted.read_volatile() };
    if groups != 0 {
        SAID.call_once(|| {
            tracing::warn!(
                groups,
                arena = ARENA,
                "mesh draws: an indirect one asked for more groups than its place in the output memory holds, the rest \
                 are dropped (said once)"
            );
        });
    }
}

/// How this thread's runs of mesh draws are taken.
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Runs {
    Whole,
    /// Each draw is recorded by itself, where it is.
    Single,
    /// Nothing the title records ends one, which is wrong.
    Endless,
}

#[cfg(test)]
thread_local! {
    pub(crate) static RUNS: std::cell::Cell<Runs> = const { std::cell::Cell::new(Runs::Whole) };
}

#[cfg(test)]
pub(crate) mod test_support {
    use larp_shader::emit::mesh_programs::{Kind, LANES, PRIMITIVES, Pixel, mesh, pixel};
    use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT;

    use super::{COUNTS, Ordering};
    use crate::host::{Host, HostList};
    use crate::object::This;
    use crate::pipeline::host::meshemu::test_support::title_pipeline;

    pub(crate) const SIZE: u32 = 64;
    pub(crate) type Picture = Vec<[u32; 4]>;

    pub(crate) const PLAIN: Kind = Kind { dynamic: false, shrink: false, per_primitive: false, shared_memory: false };
    pub(crate) const DYNAMIC: Kind = Kind { dynamic: true, shrink: true, ..PLAIN };
    pub(crate) const FACETS: Kind = Kind { dynamic: true, shrink: true, per_primitive: true, shared_memory: false };

    /// The title's memory for its indirect arguments, with a host copy.
    pub(crate) struct Memory {
        storage: Vec<u8>,
        start: usize,
    }

    impl Memory {
        const BYTES: usize = 1 << 16;

        pub(crate) fn new() -> Memory {
            let mut storage = vec![0u8; 2 * Self::BYTES];
            let start = (storage.as_mut_ptr() as usize).next_multiple_of(Self::BYTES);
            crate::shadow::register(start, start as u64, Self::BYTES as u64);
            Memory { storage, start }
        }

        pub(crate) fn write(&mut self, at: usize, words: &[u32]) -> u64 {
            let from = self.start - self.storage.as_ptr() as usize + at;
            for (i, w) in words.iter().enumerate() {
                self.storage[from + 4 * i..][..4].copy_from_slice(&w.to_le_bytes());
            }
            (self.start + at) as u64
        }
    }

    impl Drop for Memory {
        fn drop(&mut self) {
            crate::shadow::unregister(self.start, self.start as u64);
        }
    }

    /// Title pipelines of the test programs, made as the thread's translations are.
    pub(crate) fn pipeline(kind: Kind, ps: Pixel) -> This {
        let ms = mesh(kind, larp_shader::emit::mesh_emulated());
        title_pipeline(vec![("mesh", ms), ("pixel", pixel(ps))], DXGI_FORMAT_R32G32B32A32_FLOAT).expect("a pipeline")
    }

    pub(crate) fn full(tint: f32) -> [u32; 4] {
        [LANES, PRIMITIVES, 0, tint.to_bits()]
    }

    /// Records a copy of `target`, [`SIZE`] by [`SIZE`] texels in the copy source state, into
    /// `list`: what reads the copy once the list has run.
    pub(crate) fn copied(host: &Host, list: &HostList, target: &ID3D12Resource) -> impl FnOnce() -> Picture + use<> {
        let (back, _) = crate::capture::read_back(&host.device, &list.list, target).expect("a read-back copy");
        move || {
            let mut p = std::ptr::null_mut();
            // SAFETY: the read-back buffer of a whole texture of four floats a texel, whose rows
            // are 256 bytes aligned, and which nothing writes any more.
            unsafe {
                back.Map(0, None, Some(&mut p)).expect("the read-back mapping");
                let row = (SIZE * 16).next_multiple_of(256) as usize;
                (0..(SIZE * SIZE) as usize)
                    .map(|i| {
                        p.cast::<u8>().add(i / SIZE as usize * row + i % SIZE as usize * 16).cast::<[u32; 4]>().read()
                    })
                    .collect()
            }
        }
    }

    pub(crate) fn name(picture: &Picture) -> String {
        let bytes: Vec<u8> = picture.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
        blake3::hash(&bytes).to_hex()[..16].to_owned()
    }

    pub(crate) fn counts() -> [u64; 5] {
        std::array::from_fn(|i| COUNTS[i].load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use larp_shader::emit::mesh_programs::{LANES, PRIMITIVES, Pixel, emulating};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_SAMPLE_DESC};

    use super::test_support::*;
    use super::*;
    use crate::draw::Prepare;
    use crate::host::Host;

    /// What `record` draws into a cleared target through the layer's own draw state.
    fn picture(host: &Host, record: impl FnOnce(&HostList, &mut State)) -> Picture {
        let list = host.new_list().expect("a host list");
        let mut state = Box::<State>::default();
        // SAFETY: plain D3D12 calls on live objects, which outlive the execution waited for.
        unsafe {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(SIZE),
                Height: SIZE,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let mut target: Option<ID3D12Resource> = None;
            host.device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    None,
                    &mut target,
                )
                .expect("a target");
            let target = target.expect("a target");
            let heap: ID3D12DescriptorHeap = host
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    ..Default::default()
                })
                .expect("a heap");
            let rtv = heap.GetCPUDescriptorHandleForHeapStart();
            host.device.CreateRenderTargetView(&target, None, rtv);
            list.list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.list.ClearRenderTargetView(rtv, &[0.0; 4], None);
            let size = SIZE as f32;
            state.set_viewports(
                &list,
                &[D3D12_VIEWPORT { Width: size, Height: size, MaxDepth: 1.0, ..Default::default() }],
            );
            state.set_scissors(&list, &[RECT { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 }]);
            record(&list, &mut state);
            list.list.ResourceBarrier(&[crate::host::transition(
                &target,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            let picture = copied(host, &list, &target);
            list.close();
            host.execute(&[&list]);
            host.device.GetDeviceRemovedReason().expect("the device");
            picture()
        }
    }

    /// A scene: its name, and what the title records.
    type Scene = (&'static str, fn(&HostList, &mut State, &mut Memory));

    /// The title's user data: vertices, primitives, culling, tint.
    fn user(state: &mut State, words: [u32; 4]) {
        state.set_constants(false, 0, &words, 0);
    }

    /// A barrier of the title's that names the stage of its mesh programs, not of what stands for
    /// them.
    fn title_barrier(list: &HostList) {
        list.noted_barrier();
    }

    const SCENES: [Scene; 10] = [
        ("one draw", |list, s, _| {
            s.set_pipeline(pipeline(PLAIN, Pixel::Colour));
            user(s, full(0.0));
            s.dispatch_mesh(list, None, 3);
        }),
        ("no groups", |list, s, _| {
            s.set_pipeline(pipeline(PLAIN, Pixel::Colour));
            user(s, full(0.0));
            s.dispatch_mesh(list, None, 0);
        }),
        ("several draws of several programs", |list, s, _| {
            let (a, b) = (pipeline(DYNAMIC, Pixel::Colour), pipeline(FACETS, Pixel::Facet));
            for i in 0..6u32 {
                s.set_pipeline(if i % 2 == 0 { a } else { b });
                user(s, [LANES - 8 * i, PRIMITIVES - 4 * i, (i % 3) << 31, (i as f32).to_bits()]);
                s.dispatch_mesh(list, None, 4 - i % 3);
            }
        }),
        ("a title barrier between draws", |list, s, _| {
            s.set_pipeline(pipeline(DYNAMIC, Pixel::Colour));
            for i in 0..3u32 {
                user(s, [LANES, PRIMITIVES >> i, 0, (i as f32).to_bits()]);
                s.dispatch_mesh(list, None, 4);
                title_barrier(list);
            }
        }),
        ("more groups than the arena holds", |list, s, _| {
            s.set_pipeline(pipeline(PLAIN, Pixel::Colour));
            user(s, full(1.0));
            s.dispatch_mesh(list, None, 2_500);
        }),
        ("draws past the end of the arena", |list, s, _| {
            s.set_pipeline(pipeline(PLAIN, Pixel::Colour));
            for i in 0..5u32 {
                user(s, [LANES, PRIMITIVES, (i & 1) << 31, (i as f32).to_bits()]);
                s.dispatch_mesh(list, None, 500);
            }
        }),
        ("an indirect draw", |list, s, m| {
            s.set_pipeline(pipeline(DYNAMIC, Pixel::Colour));
            user(s, full(2.0));
            let at = m.write(256, &[3, 1, 1]);
            assert!(s.execute_indirect(list, (10, 12, 1), at, None) == Prepare::Ready);
        }),
        ("indirect records and their count", |list, s, m| {
            s.set_pipeline(pipeline(FACETS, Pixel::Facet));
            user(s, full(0.5));
            // (no groups; none in y; and the fourth is past the count)
            let at = m.write(256, &[0, 1, 1, 9, 9, 2, 0, 1, 9, 9, 3, 1, 1, 9, 9, 4, 1, 1, 9, 9]);
            let count = m.write(512, &[3]);
            assert!(s.execute_indirect(list, (10, 20, 4), at, Some(count)) == Prepare::Ready);
        }),
        ("indirect draws between direct ones", |list, s, m| {
            let (a, b) = (pipeline(PLAIN, Pixel::Colour), pipeline(DYNAMIC, Pixel::Colour));
            let at = m.write(256, &[2, 1, 1, 1, 1, 1]);
            for i in 0..4u32 {
                s.set_pipeline(if i % 2 == 0 { a } else { b });
                user(s, [LANES, PRIMITIVES, 1 << 31, (i as f32).to_bits()]);
                if i % 2 == 0 {
                    s.dispatch_mesh(list, None, 4 - i);
                } else {
                    assert!(s.execute_indirect(list, (10, 12, 2), at, None) == Prepare::Ready);
                }
            }
        }),
        ("an indirect record no groups are written in", |list, s, m| {
            s.set_pipeline(pipeline(PLAIN, Pixel::Colour));
            user(s, full(0.0));
            let at = m.write(256, &[1, 1, 1, 0, 0, 0]);
            assert!(s.execute_indirect(list, (10, 12, 2), at, None) == Prepare::Ready);
        }),
    ];

    /// The layer's draws of mesh pipelines give the same picture with mesh shaders and without.
    /// Where the device has none, the pictures' names are printed beside those of a device that
    /// has.
    #[test]
    #[ignore = "requires D3D12; compares with mesh shaders where the device has them"]
    fn mesh_draws_give_the_same_picture_with_mesh_shaders_and_without() {
        let Some(host) = crate::host::host() else {
            eprintln!("skipped: no D3D12 device");
            return;
        };
        let compares = host.mesh_shaders();
        eprintln!("the device has mesh shaders, so each is compared with its own: {compares}");
        let mut wrong = Vec::new();
        for (scene, record) in SCENES {
            let mut memory = Memory::new();
            let before = counts();
            let emulated = emulating(true, || picture(host, |list, state| record(list, state, &mut memory)));
            let after = counts();
            let [dispatches, waits, draws, bytes, _] = std::array::from_fn(|i| after[i] - before[i]);
            let covered = emulated.iter().filter(|t| **t != [0; 4]).count();
            eprintln!(
                "{scene}: {covered} texels, picture {}; {dispatches} dispatches, {waits} waits, {draws} draws, {bytes} bytes",
                name(&emulated)
            );
            assert_eq!(covered == 0, scene == "no groups", "{scene}: draws something");
            if compares {
                let before = counts();
                let native = emulating(false, || picture(host, |list, state| record(list, state, &mut memory)));
                assert_eq!(before, counts(), "{scene}: nothing of the emulation runs where there are mesh shaders");
                let differ = native.iter().zip(&emulated).filter(|(a, b)| a != b).count();
                if differ > 0 {
                    wrong.push(format!("{scene}: {differ} texels differ ({} natively)", name(&native)));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What `n` mesh draws in one list cost without mesh shaders, with nothing between them:
    /// dispatches, waits (the bounding pass of indirect arguments included) and arena bytes.
    #[test]
    #[ignore = "requires D3D12; prints figures"]
    fn what_many_mesh_draws_in_a_list_cost() {
        let Some(host) = crate::host::host() else {
            eprintln!("skipped: no D3D12 device");
            return;
        };
        for indirect in [false, true] {
            for n in [1u32, 10, 200] {
                let mut memory = Memory::new();
                let at = memory.write(256, &[3, 1, 1]);
                let before = counts();
                let mut barriers = 0;
                emulating(true, || {
                    picture(host, |list, state| {
                        state.set_pipeline(pipeline(PLAIN, Pixel::Colour));
                        let first = list.mesh_breaks();
                        for i in 0..n {
                            user(state, full(i as f32));
                            if indirect {
                                assert!(state.execute_indirect(list, (10, 12, 1), at, None) == Prepare::Ready);
                            } else {
                                state.dispatch_mesh(list, None, 3);
                            }
                        }
                        barriers = list.mesh_breaks() - first;
                    })
                });
                let after = counts();
                let [dispatches, waits, draws, bytes, _] = std::array::from_fn(|i| after[i] - before[i]);
                eprintln!(
                    "{n} {} of 3 groups: {dispatches} dispatches, {waits} waits ({barriers} barriers in the list), {draws} \
                     draws, {bytes} bytes given out of an arena of {ARENA}",
                    if indirect { "indirect draws" } else { "direct draws" }
                );
            }
        }
    }
}
