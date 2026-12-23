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
//! - with indirect draws two more ([`State::mesh_indirect`]), in the first of them and for all the
//!   others: a pass of the layer's ([`prepare`]) makes a draw's arguments, and its dispatch runs
//!   by them. So the run takes a third part between the two: the first ([`Ahead::made`]) takes the
//!   passes from there on, the second ([`Ahead::written`]) the dispatches of all draws.
//!
//! The arena is the direct queue's alone (no other queue draws), whose lists run in the order
//! of their submission: since each run waits for everything before it, lists recorded side by
//! side can all use it from its start.
//!
//! # Places
//!
//! A direct draw's place is given when it is recorded, from the arena's start up. An indirect
//! draw's groups are known to the card alone, so the card gives the places: the pass that makes
//! its arguments counts its groups, takes that much of the arena by an atomic add
//! ([`TAKEN`]) and leaves where in a header the program reads
//! (`larp_shader::emit::USER_MESH_OUTPUT`). Direct draws of such a run have the first quarter
//! ([`SHARE`]), the indirect ones share the rest.
//!
//! # What does not fit
//!
//! A direct draw larger than the arena is made in pieces, each a run of its own. An indirect draw
//! joins a run if what all of them may ask for (`crate::mesh_counts`, from what they and their
//! programs did before) fits; one of a program that nothing is known of has a run and the arena for
//! itself. Groups that find no place are not drawn, and counted.
//!
//! # Without enhanced barriers
//!
//! Such a card (`crate::barriers::legacy`) has one state for a whole buffer. The first use in an
//! `ExecuteCommandLists` call gives it one, and a use in another asks for a transition that names
//! both. So the waits behind the run's first are the transitions of its two buffers there
//! ([`transitions`]), and [`At::Start`] has them beside its own:
//!
//! | behind | the arena | the arguments |
//! |---|---|---|
//! | [`At::Start`] | UNORDERED_ACCESS | UNORDERED_ACCESS |
//! | [`At::Made`], [`At::AllMade`] | UNORDERED_ACCESS | INDIRECT_ARGUMENT |
//! | [`At::Written`], [`At::AllWritten`] | [`READ`] | INDIRECT_ARGUMENT |
//!
//! The last line holds between runs, so at both ends of every title list whatever was recorded in
//! it, and lists may be recorded and run in any order. At the start of a call both buffers are in
//! the common state, out of which a transition may name any state a use would promote it to.
//!
//! - No dispatch of a run may follow a draw of it, whose state it would have to leave again. So
//!   the first draw is behind a cut as well ([`State::mesh_run_begins_ahead`]), and one recorded
//!   where it is ends its run. That is a wait less for a run of direct draws and one or two for
//!   one with indirect ones; a run of one draw costs a host list more, of an indirect one two. So
//!   an indirect draw that is not known itself, by which nothing tells what stands around it,
//!   begins one only right behind another mesh draw ([`State::mesh_run_may_begin_ahead`]).
//! - The arguments are in a buffer of the process's, not in the list's own
//!   ([`HostList::indirect_slot`]), which the clamp of the title's indirect dispatches writes
//!   and reads in its own time (`crate::indirect`).

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT;
use windows::core::s;

use super::{
    Arg, InputKey, Root, SlotTable, State, UploadBlock, emit_topology, group_base, host_dword, host_signature, set,
};
use crate::barriers::{Wait, legacy, sync_wait, wait};
use crate::host::{HostList, host};
use crate::hostmem::Pool;
use crate::mesh_counts::{self, What};
use crate::pipeline::host::HostPipeline;
use crate::pipeline::host::meshemu::Emulated;

/// Notes for [`order`] what was just recorded into a host list. Nothing outside tests.
#[cfg(test)]
macro_rules! noted {
    ($list:expr, $event:expr) => {
        order::note($list, $event)
    };
}
#[cfg(not(test))]
macro_rules! noted {
    ($list:expr, $event:expr) => {};
}

/// The bytes of the arena: records and indices of the dispatches of one run. A group of 64
/// vertices with eight outputs and 126 triangles takes 10 KiB.
const ARENA: u64 = if cfg!(test) { 4 << 20 } else { 128 << 20 };
/// Bytes at the arena's end for what the card itself notes of a run's indirect draws: a dword of
/// how much of the arena they took ([`TAKEN`]), one unused, and [`HEADER`] dwords for each of
/// [`RUN_RECORDS`] records.
const TAIL: u64 = 64 << 10;
/// What is left for the draws of a run that has indirect ones, and of it the direct ones' share.
const ROOM: u64 = ARENA - TAIL;
const SHARE: u64 = ROOM / 4 / UNIT * UNIT;
/// The card gives places in units of this many bytes.
const UNIT: u64 = 256;
/// The dwords of the arena where [`TAIL`] and the headers in it begin.
const TAKEN: u32 = (ROOM / 4) as u32;
const HEADERS: u32 = TAKEN + 2;
/// The first record's number, the first index's (`larp_shader::emit::USER_MESH_OUTPUT`).
const HEADER: u32 = 2;
/// The most records of one indirect execution that are drawn, and of all in a run.
const RECORDS_MOST: u32 = 64;
const RUN_RECORDS: u32 = 4096;
const _: () = assert!(4 * (HEADERS - TAKEN + HEADER * RUN_RECORDS) as u64 <= TAIL);
/// Places in the arena begin on this many bytes.
const ALIGNMENT: u64 = 256;
/// The most groups of a mesh dispatch (D3D12's limit).
const GROUPS_MOST: u32 = 65_535;

/// The waits of a run, by where they stand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum At {
    /// Ahead of the run's first pass or dispatch: for everything.
    Start,
    /// Behind the pass that makes a draw's arguments, where its dispatch follows in the list.
    Made,
    /// Between the run's first such pass and the next, both ahead of the draws.
    FirstMade,
    /// Behind a dispatch whose draw follows in the list.
    Written,
    /// At the end of the part that makes arguments.
    AllMade,
    /// At the end of the part before the draws.
    AllWritten,
}

/// The wait of a run that stands `at`. `made`: one behind its passes, if it had any, stands before.
fn waits(list: &HostList, at: At, made: bool) {
    #[cfg(test)]
    if order::SKIPPED.get() == Some(at) {
        return;
    }
    match at {
        At::Start => sync_wait(list),
        _ if legacy::on() => {}
        _ => wait(list, Wait::WindowCull),
    }
    list.mesh_counts.count(What::Waits, 1);
    noted!(list, order::Event::Wait { all: at == At::Start });
    if legacy::on() {
        transitions(list, at, made);
    }
}

/// The state draws read the arena in: by the vertex stage, and as their index buffer.
const READ: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0 | D3D12_RESOURCE_STATE_INDEX_BUFFER.0);

/// [`waits`] without enhanced barriers: what the run's buffers are used as from here on (the
/// module's notes), in one call.
fn transitions(list: &HostList, at: At, made: bool) {
    const WRITTEN: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    const FETCHED: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
    let Some(Arena { buffer, arguments: Some(arguments), .. }) = arena() else { return };
    let unordered = || D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: a borrowed pointer; the barrier never releases it.
                pResource: unsafe { std::mem::transmute_copy(buffer) },
            }),
        },
    };
    let change = crate::host::transition;
    let made_back = || change(arguments, WRITTEN, FETCHED);
    list.noted_barrier();
    let barriers: &[D3D12_RESOURCE_BARRIER] = match at {
        At::Start => &[change(buffer, READ, WRITTEN), change(arguments, FETCHED, WRITTEN)],
        // (What was taken of the arena, which the next pass adds to.)
        At::FirstMade => &[unordered()],
        // (The headers, which the programs read as they do what they write.)
        At::Made | At::AllMade => &[made_back(), unordered()],
        At::Written | At::AllWritten if made => &[change(buffer, WRITTEN, READ)],
        At::Written | At::AllWritten => &[change(buffer, WRITTEN, READ), made_back()],
    };
    // SAFETY: an open list; the buffers live as long as the process.
    unsafe { list.list.ResourceBarrier(barriers) };
    #[cfg(test)]
    order::transitions(list, barriers);
}

/// The card memory the dispatches write and the draws read, for the life of the process.
struct Arena {
    buffer: ID3D12Resource,
    gpu: u64,
    /// The arguments of a run's indirect draws, [`MADE_BYTES`] for each of [`RUN_RECORDS`]
    /// records. Only without enhanced barriers.
    arguments: Option<ID3D12Resource>,
}

/// The names of the two buffers in what the debug layer says (`crate::host::name`).
pub(crate) const OUTPUT_NAME: &str = "mesh programs' output";
pub(crate) const ARGUMENTS_NAME: &str = "mesh programs' arguments";

fn arena() -> Option<&'static Arena> {
    static MADE: OnceLock<Option<Arena>> = OnceLock::new();
    MADE.get_or_init(|| {
        let host = host()?;
        let make = |bytes| {
            crate::heaps::buffer(
                &host.device,
                crate::heaps::Kind::Card,
                Pool::Bind,
                bytes,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )
            .or_else(|| host.uav_buffer(Pool::Bind, bytes))
        };
        let arguments = legacy::on().then(|| make(MADE_BYTES * u64::from(RUN_RECORDS)));
        let (Some(buffer), None | Some(Some(_))) = (make(ARENA), &arguments) else {
            tracing::error!(bytes = ARENA, "mesh draws: no memory for what their dispatches write, none is drawn");
            return None;
        };
        crate::host::name(&buffer, || OUTPUT_NAME.to_owned());
        let arguments = arguments.flatten();
        if let Some(arguments) = &arguments {
            crate::host::name(arguments, || ARGUMENTS_NAME.to_owned());
        }
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        Some(Arena { buffer, gpu, arguments })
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

/// The parts of the title's list ahead of the one a mesh draw is recorded into, still open: the
/// one that takes the passes that make arguments, and the one that takes the dispatches. One
/// part is both while the run has direct draws only.
#[derive(Clone, Copy)]
pub(crate) struct Ahead<'a> {
    pub(crate) made: &'a HostList,
    pub(crate) written: &'a HostList,
}

/// A mesh draw the title is about to record, for [`State::mesh_run_takes`]: its groups, or the
/// title address of its arguments and how many records they are.
#[derive(Clone, Copy)]
pub(crate) enum Asked {
    Groups(u32),
    Indirect { arguments: u64, records: u32 },
}

/// What a mesh draw asks for, set ahead of `State::prepare_for`.
#[derive(Clone)]
pub(super) enum Work {
    Groups(u32),
    Indirect(Indirect),
}

/// Records of three group counts, `stride` bytes apart at a GPU address, and the address of
/// their count if the title gives one.
#[derive(Clone)]
pub(super) struct Indirect {
    /// The title's address of the records.
    pub(super) title: u64,
    pub(super) arguments: u64,
    pub(super) count: Option<u64>,
    pub(super) stride: u32,
    pub(super) records: u32,
}

/// The draws that stand for a mesh draw, ready to be recorded.
#[derive(Clone)]
enum Draws {
    Direct {
        place: Place,
        indices: u32,
    },
    /// Arguments [`prepare`] wrote, [`MADE_BYTES`] a record.
    Indirect {
        made: (ID3D12Resource, u64),
        records: u32,
        /// For [`order`]: where the memory begins that it shares, with which run, and its number.
        #[cfg(test)]
        shares: (u64, (u32, u32)),
    },
}

/// The run in progress.
#[derive(Clone, Copy)]
struct Run {
    /// The host list its draws are recorded into, and what ended runs there so far
    /// ([`HostList::mesh_breaks`]).
    at: (u64, u64),
    /// The bytes of the arena its direct draws were given.
    used: u64,
    /// What its indirect draws share, once it has one.
    shared: Option<Shared>,
    draws: u64,
    /// The arguments of the draw recorded in its place are waited for.
    made: bool,
    /// It takes no more draws ([`State::mesh_drawn_in_place`]).
    over: bool,
}

#[derive(Clone, Copy)]
struct Shared {
    /// The run's number (`mesh_counts::run`).
    run: u32,
    records: u32,
    /// The bytes they may ask for.
    expected: u64,
    /// The one draw has the whole arena.
    alone: bool,
    /// Nothing waits yet for the first draw's pass, which begins [`TAKEN`] anew.
    fresh: bool,
}

impl Run {
    /// One whose draws are recorded into `list`.
    fn new(list: &HostList) -> Run {
        Run { at: (list.id(), list.mesh_breaks()), used: 0, shared: None, draws: 0, made: false, over: false }
    }

    /// Whether a direct draw that writes `bytes` bytes fits.
    fn takes(&self, bytes: u64) -> bool {
        let room = match self.shared {
            None => ARENA,
            Some(shared) if shared.alone => 0,
            Some(_) => SHARE,
        };
        !self.over && self.used + bytes <= room
    }

    /// Whether an indirect draw of `records` records that may write `expected` bytes fits.
    fn shares(&self, expected: Option<u64>, records: u32) -> bool {
        let Some(bytes) = expected.filter(|_| !self.over) else { return false };
        match self.shared {
            None => self.used <= SHARE && bytes <= ROOM - SHARE,
            Some(s) => {
                !s.alone && s.records + records <= RUN_RECORDS && s.expected.saturating_add(bytes) <= ROOM - SHARE
            }
        }
    }
}

/// The bytes a group of `e` writes.
fn group_bytes(e: &Emulated) -> u64 {
    e.shape.record_bytes_of(1) + e.shape.indices_of(1) * 4
}

/// The bytes `draw`, an indirect one of `e`, may write (`mesh_counts::expected`), its place's
/// alignment included, and whether it is known itself. None where nothing is known of `e` either.
fn expected(e: &Emulated, draw: mesh_counts::Draw) -> (Option<u64>, bool) {
    #[cfg(test)]
    if RUNS.get() == Runs::Single {
        return (None, false);
    }
    // For a program that never asked for a group: a sixteenth of what a run's indirect draws share.
    let least = ((ROOM - SHARE) / 16 / group_bytes(e)) as u32;
    let (groups, known) = mesh_counts::expected(draw, least);
    let bytes = groups.map(|n| u64::from(n) * group_bytes(e) + u64::from(e.shape.record_bytes) + UNIT);
    (bytes, known)
}

/// A list's mesh draws, in its draw state. None on a card with mesh shaders.
#[derive(Default)]
pub(super) struct Recording {
    run: Option<Run>,
    work: Option<Work>,
    draws: Option<Draws>,
    /// The bytes the indirect draw about to be recorded may write, where it was found to fit the
    /// run ([`State::mesh_run_takes`]).
    joins: Option<u64>,
    /// That draw is known itself, not its program alone (`crate::mesh_counts`).
    known: bool,
    /// The program's dword (`larp_shader::emit::USER_MESH_OUTPUT`).
    output: u32,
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
        self.joins = None;
        self.output = 0;
        if std::mem::take(&mut self.follows)
            && let Some(side) = &mut self.side
        {
            side.clear();
        }
    }

    /// Begins a run whose draws are recorded into `list`.
    fn begin(&mut self, list: &HostList) -> &mut Run {
        waits(list, At::Start, false);
        self.run.insert(Run::new(list))
    }

    /// A draw of the title's is in the run, recorded into `list`.
    fn drew(&mut self, list: &HostList) {
        let Some(run) = &mut self.run else { return };
        run.draws += 1;
        match run.draws {
            1 => list.mesh_counts.count(What::First, 1),
            2 => list.mesh_counts.count(What::Second, 1),
            3 => list.mesh_counts.count(What::Third, 1),
            10 => list.mesh_counts.count(What::Tenth, 1),
            _ => {}
        }
    }
}

/// Ends `part`, number `i` of the `parts` ahead of a run's draws: the last has its dispatches.
pub(crate) fn end_run(part: &HostList, i: usize, parts: usize) {
    waits(part, if i + 1 == parts { At::AllWritten } else { At::AllMade }, i > 0);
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

    /// The dword of the emulated mesh program bound now.
    pub(super) fn mesh_output(&self) -> u32 {
        self.mesh.as_ref().map_or(0, |m| m.output)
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

    /// Whether the run in progress in `list` takes the mesh draw `asked` with the pipeline set now:
    /// nothing ended it, and what the draw writes fits beside the others'.
    pub(crate) fn mesh_run_takes(&mut self, list: &HostList, asked: Asked) -> bool {
        let Some(m) = &mut self.mesh else { return false };
        m.joins = None;
        self.mesh_last_run(list).is_some_and(|run| self.mesh_fits(&run, asked))
    }

    /// Whether `run` has room for the mesh draw `asked` with the pipeline set now.
    fn mesh_fits(&mut self, run: &Run, asked: Asked) -> bool {
        #[cfg(test)]
        if RUNS.get() == Runs::Single {
            return false;
        }
        let pipeline = self.pipeline as crate::object::This;
        if crate::pipeline::is_skipped(pipeline) {
            return false;
        }
        let Some(e) = crate::pipeline::host_pipeline(pipeline).and_then(|p| p.emulated.as_ref()) else {
            return false;
        };
        match asked {
            Asked::Groups(groups) => run.takes(place(e, groups.min(GROUPS_MOST), 0).1),
            Asked::Indirect { arguments, records } => {
                let (expected, known) = expected(e, mesh_counts::Draw { program: e.program, arguments });
                if !run.shares(expected, records.min(RECORDS_MOST)) {
                    return false;
                }
                let m = self.mesh.get_or_insert_default();
                (m.joins, m.known) = (expected, known);
                true
            }
        }
    }

    /// Without enhanced barriers, where no run takes the mesh draw `asked`: whether one is to begin
    /// whose dispatches, this draw's too, all go ahead of its draws (the module's notes). Not for a
    /// draw that has to have a run for itself, nor for an indirect one that is not known itself
    /// where something of the title's stands between it and the mesh draw before: more such may
    /// stand behind it, and two host lists a draw would cost more than they save.
    pub(crate) fn mesh_run_may_begin_ahead(&mut self, list: &HostList, asked: Asked) -> bool {
        if !legacy::on() || !self.mesh_fits(&Run::new(list), asked) {
            return false;
        }
        let known = self.mesh.as_ref().is_none_or(|m| m.known) || matches!(asked, Asked::Groups(_));
        known || self.mesh_last_run(list).is_some()
    }

    /// The run of the mesh draw recorded last, if that is in `list` and nothing of the title's that
    /// ends a run stands behind it.
    fn mesh_last_run(&self, list: &HostList) -> Option<Run> {
        self.mesh.as_ref()?.run.filter(|run| run.at == (list.id(), list.mesh_breaks()))
    }

    /// No run takes the mesh draw about to be recorded into `list`: counts it if only room was
    /// wanting.
    pub(crate) fn mesh_run_ended(&self, list: &HostList) {
        if self.mesh_last_run(list).is_some_and(|run| !run.over) {
            list.mesh_counts.count(What::NoRoom, 1);
        }
    }

    /// Begins it in `list`, the part that is to be ahead of its draws.
    pub(crate) fn mesh_run_begins(&mut self, list: &HostList) {
        self.mesh.get_or_insert_default().begin(list);
    }

    /// The run in progress takes no more draws.
    pub(crate) fn mesh_run_ends(&mut self) {
        if let Some(run) = self.mesh.as_mut().and_then(|m| m.run.as_mut()) {
            run.over = true;
        }
    }

    /// `ahead`, a part of the title's list before the one the run's draws are in, takes the run's
    /// dispatches from here on.
    pub(crate) fn mesh_run_writes_in(&mut self, ahead: &HostList) {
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
    }

    /// The run in progress goes on in `list`, behind a wait of its own or as the part the title's
    /// list was cut before, into which nothing but the title's state was recorded.
    pub(crate) fn mesh_run_goes_on_in(&mut self, list: &HostList) {
        if let Some(run) = self.mesh.as_mut().and_then(|m| m.run.as_mut()) {
            run.at = (list.id(), list.mesh_breaks());
        }
    }

    /// A mesh draw's dispatches stand in `list` itself, behind them the wait for its draw. The run
    /// goes on, but not without enhanced barriers (the module's notes).
    fn mesh_drawn_in_place(&mut self, list: &HostList) {
        self.mesh_run_goes_on_in(list);
        if legacy::on() {
            self.mesh_run_ends();
        }
    }

    /// The dispatches of a mesh draw begun in `list` itself could not be recorded: a run begun for
    /// it leaves its buffers, without enhanced barriers, as one that has its draw does.
    fn mesh_left_in_place(&mut self, list: &HostList) {
        let run = self.mesh.as_ref().and_then(|m| m.run).filter(|run| run.at.0 == list.id() && !run.over);
        if let Some(run) = run.filter(|_| legacy::on()) {
            waits(list, At::Written, run.made);
            self.mesh_run_ends();
        }
    }

    /// `bytes` of the arena for dispatches into `list`, which every earlier use of them has
    /// ended ahead of: the byte offset. Begins a run where none is in progress or the arena is
    /// used up.
    fn mesh_place(&mut self, list: &HostList, bytes: u64) -> u64 {
        let m = self.mesh.get_or_insert_default();
        let run = match &mut m.run {
            Some(run) if run.at == (list.id(), list.mesh_breaks()) && run.takes(bytes) => run,
            _ => m.begin(list),
        };
        let at = run.used;
        run.used += bytes;
        list.mesh_counts.count(What::Bytes, bytes);
        at
    }

    /// Records the dispatches of the mesh draw asked for ([`State::mesh_work`]) with pipeline `p`
    /// and what orders them, into the parts `ahead` if it is given those
    /// ([`State::mesh_run_takes`]), ahead of the bind of `p` itself; the draws are left for
    /// [`State::mesh_draws`]. False if the draw must be dropped.
    pub(super) fn mesh_dispatches(
        &mut self,
        list: &HostList,
        ahead: Option<Ahead>,
        p: &HostPipeline,
        e: &Emulated,
    ) -> bool {
        let Some(work) = self.mesh.as_mut().and_then(|m| m.work.take()) else {
            return false;
        };
        let Some(arena) = arena() else { return false };
        let draws = match work {
            Work::Groups(0) => Some(Draws::Direct { place: Place { records: 0, indices: 0 }, indices: 0 }),
            Work::Groups(groups) => {
                list.mesh_counts.count(What::Direct, 1);
                list.mesh_counts.count(What::DirectGroups, u64::from(groups));
                match ahead {
                    Some(ahead) => self.mesh_groups_ahead(list, ahead.written, e, arena, groups),
                    None => self.mesh_groups(list, p, e, arena, groups),
                }
            }
            Work::Indirect(asked) => {
                list.mesh_counts.count(What::Indirect, 1);
                list.mesh_counts.count(What::Records, u64::from(asked.records));
                self.mesh_indirect(list, ahead, e, arena, &asked)
            }
        };
        if draws.is_none() && ahead.is_none() {
            self.mesh_left_in_place(list);
        }
        let Some(m) = self.mesh.as_mut() else { return false };
        if draws.as_ref().is_some_and(|draws| !matches!(draws, Draws::Direct { indices: 0, .. })) {
            m.drew(list);
        }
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
        if !side.mesh_bind_as_compute(ahead, e, u32::from(e.corners)) {
            return None;
        }
        side.mesh_outputs(ahead, e, arena, place);
        // SAFETY: an open list with everything set.
        unsafe { ahead.list.Dispatch(groups, 1, 1) };
        ahead.mesh_counts.count(What::Dispatches, 1);
        noted!(ahead, order::Event::write(arena.gpu + place.records, bytes));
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
        let most = groups_in(e, ARENA);
        let mut first = 0;
        loop {
            let n = (groups - first).min(most);
            let (_, bytes) = place(e, n, 0);
            let (place, _) = place(e, n, self.mesh_place(list, bytes));
            if !self.mesh_bind(list, e, u32::from(e.corners)) {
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
            list.mesh_counts.count(What::Dispatches, 1);
            noted!(list, order::Event::write(arena.gpu + place.records, bytes));
            if let Some((param, _)) = base {
                self.sent.forget(true, param);
            }
            waits(list, At::Written, false);
            self.mesh_drawn_in_place(list);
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

    /// The passes and dispatches of an indirect draw in `list`: a pass that takes its place in the
    /// arena and makes its arguments, a wait, and a dispatch a record. In `list` itself the draw
    /// waits for each; ahead of it, the ends of the parts do for all of the run's.
    fn mesh_indirect(
        &mut self,
        list: &HostList,
        ahead: Option<Ahead>,
        e: &Emulated,
        arena: &Arena,
        asked: &Indirect,
    ) -> Option<Draws> {
        let prepare = prepare()?;
        let signature = host_signature(2, 12)?;
        let records = asked.records.min(RECORDS_MOST);
        if records < asked.records {
            once!(asked.records, "mesh draws: an indirect one of more than 64 records, the rest are dropped");
        }
        let draw = mesh_counts::Draw { program: e.program, arguments: asked.title };
        let m = self.mesh.get_or_insert_default();
        let expected = m.joins.take().or_else(|| expected(e, draw).0);
        let joins = m.run.is_some_and(|r| r.at == (list.id(), list.mesh_breaks()) && r.shares(expected, records));
        if !joins && ahead.is_some() {
            // (Not reached: the parts are given to a draw found to fit, and nothing is recorded
            // into `list` since. A run begun here would write under the parts ahead of it.)
            return None;
        }
        let run = if joins { m.run.as_mut()? } else { m.begin(list) };
        let begins = run.shared.is_none();
        let shared = run.shared.get_or_insert_with(|| Shared {
            run: mesh_counts::run(),
            records: 0,
            expected: 0,
            alone: !joins && expected.is_none_or(|bytes| bytes > ROOM - SHARE),
            fresh: false,
        });
        let made = match &arena.arguments {
            Some(arguments) => (arguments.clone(), MADE_BYTES * u64::from(shared.records)),
            None => list.indirect_slot(MADE_BYTES * u64::from(records))?,
        };
        // SAFETY: a live buffer.
        let made_gpu = unsafe { made.0.GetGPUVirtualAddress() } + made.1;
        let header = HEADERS + HEADER * shared.records;
        shared.records += records;
        shared.expected = shared.expected.saturating_add(expected.unwrap_or(0));
        let from = if shared.alone { 0 } else { SHARE };
        let (number, note) = mesh_counts::record(draw, shared.run, group_bytes(e) as u32)?;
        let (makes, writes) = ahead.map_or((list, list), |a| (a.made, a.written));
        if std::mem::take(&mut shared.fresh) {
            waits(makes, At::FirstMade, false);
        }
        let apart = !std::ptr::eq(makes, writes);
        shared.fresh = begins && apart;
        #[cfg(test)]
        let shares = (from, (shared.run, number));
        let constants = [
            asked.stride / 4,
            asked.records,
            u32::from(asked.count.is_some()),
            records,
            e.shape.records,
            e.shape.record_bytes,
            e.shape.indices_of(1) as u32,
            (from / UNIT) as u32,
            (ROOM / UNIT) as u32,
            u32::from(begins),
            TAKEN,
            header,
            number,
        ];
        // SAFETY: an open list; our root signature and pipeline; the addresses are of live
        // buffers the list or the process holds.
        unsafe {
            let l = &makes.list;
            l.SetComputeRootSignature(&prepare.root);
            l.SetPipelineState(&prepare.pso);
            l.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            l.SetComputeRootShaderResourceView(1, asked.arguments);
            l.SetComputeRootShaderResourceView(2, asked.count.unwrap_or(asked.arguments));
            l.SetComputeRootUnorderedAccessView(3, made_gpu);
            l.SetComputeRootUnorderedAccessView(4, note);
            l.SetComputeRootUnorderedAccessView(5, arena.gpu);
            l.Dispatch(1, 1, 1);
        }
        makes.mesh_counts.count(What::Dispatches, 1);
        noted!(makes, order::Event::write(made_gpu, MADE_BYTES * u64::from(records)));
        noted!(makes, order::Event::write(arena.gpu + 4 * u64::from(header), 4 * u64::from(HEADER * records)));
        noted!(makes, order::Event::take(arena.gpu + 4 * u64::from(TAKEN), begins));
        if !apart {
            waits(makes, At::Made, false);
        }
        // The header of record `i`.
        let output = |i: u32| (header + HEADER * i) << 1 | u32::from(e.corners);
        let state = if ahead.is_some() {
            let side = self.mesh_side()?;
            if !apart {
                side.host_compute_lost();
            }
            if !side.mesh_bind_as_compute(writes, e, output(0)) {
                return None;
            }
            side
        } else {
            self.host_compute_lost();
            self.mesh_run_goes_on_in(list);
            if let Some(run) = self.mesh.as_mut().and_then(|m| m.run.as_mut()) {
                run.made = true;
            }
            if !self.mesh_bind(list, e, output(0)) {
                return None;
            }
            &mut *self
        };
        state.mesh_outputs(writes, e, arena, Place { records: 0, indices: 0 });
        let word = host_dword(&e.compute, larp_shader::emit::USER_MESH_OUTPUT);
        for i in 0..records {
            // SAFETY: an open list with everything set; the parameter is the pipeline's, and the
            // list the draws are in holds the arguments.
            unsafe {
                if let Some((param, dword)) = word.filter(|_| i != 0) {
                    writes.list.SetComputeRoot32BitConstant(param, output(i), dword);
                }
                writes.list.ExecuteIndirect(&signature, 1, &made.0, made.1 + u64::from(i) * MADE_BYTES, None, 0);
            }
            writes.mesh_counts.count(What::Dispatches, 1);
            noted!(writes, order::Event::read(made_gpu + u64::from(i) * MADE_BYTES, 12));
            noted!(writes, order::Event::read(arena.gpu + 4 * u64::from(header + HEADER * i), 4 * u64::from(HEADER)));
            noted!(writes, order::Event::write(arena.gpu + from, ROOM - from).shared(shares.1));
        }
        if let Some((param, _)) = word.filter(|_| records > 1) {
            state.sent.forget(true, param);
        }
        if ahead.is_none() {
            waits(list, At::Written, true);
            self.mesh_drawn_in_place(list);
        }
        Some(Draws::Indirect {
            made,
            records,
            #[cfg(test)]
            shares,
        })
    }

    /// Binds the mesh program with the root arguments this state has for compute, `output` its
    /// dword (`larp_shader::emit::USER_MESH_OUTPUT`).
    fn mesh_bind_as_compute(&mut self, list: &HostList, e: &Emulated, output: u32) -> bool {
        self.mesh.get_or_insert_default().output = output;
        self.bind(list, &e.compute, true)
    }

    /// [`State::mesh_bind_as_compute`] with the title's graphics root arguments.
    fn mesh_bind(&mut self, list: &HostList, e: &Emulated, output: u32) -> bool {
        let swap = |s: &mut State| {
            std::mem::swap(&mut s.graphics, &mut s.compute);
            s.table_slots.swap(0, 1);
        };
        swap(self);
        let bound = self.mesh_bind_as_compute(list, e, output);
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
                list.mesh_counts.count(What::Draws, 1);
                noted!(list, {
                    let end = place.indices + 4 * u64::from(*indices);
                    order::Event::draw(arena.gpu + place.records, end - place.records)
                });
            }
            Draws::Indirect { made, records, .. } => {
                let Some(signature) = host_signature(1, MADE_BYTES as u32) else { return };
                // SAFETY: as above; the list holds the arguments, the cache the signature.
                unsafe {
                    self.sent.set(list, false, e.read_records, Arg::Srv, arena.gpu);
                    l.ExecuteIndirect(&signature, *records, &made.0, made.1 + 12, None, 0);
                }
                list.mesh_counts.count(What::Draws, 1);
                #[cfg(test)]
                if let Draws::Indirect { shares: (from, tag), .. } = draws {
                    // SAFETY: a live buffer.
                    let gpu = unsafe { made.0.GetGPUVirtualAddress() } + made.1;
                    noted!(list, order::Event::draw(gpu, MADE_BYTES * u64::from(*records)));
                    noted!(list, order::Event::draw(arena.gpu + from, ROOM - from).shared(*tag));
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

/// Takes the place of an indirect draw's groups and makes the title's records into the arguments
/// of the dispatches and draws that stand for them. Written for both compilers `D3DCompile` may
/// be (`crate::indirect`).
const SOURCE: &str = r#"
cbuffer Asked : register(b0) {
    uint stride;         // dwords
    uint records;        // the title's
    uint counted;
    uint drawn;          // of them, at most
    uint group_records;
    uint record_bytes;
    uint group_indices;
    uint from;           // the units of 256 bytes its place may be in
    uint until;
    uint begins;         // the first draw of its run: nothing is taken yet
    uint taken;          // the dword of the arena that says up to where it is
    uint header;         // the dword of the first record's header
    uint number;
};
StructuredBuffer<uint> given : register(t0);
StructuredBuffer<uint> counter : register(t1);
RWStructuredBuffer<uint> made : register(u0);
RWStructuredBuffer<uint> note : register(u1);
RWStructuredBuffer<uint> arena : register(u2);
uint groups_of(uint i) {
    uint at = i * stride;
    uint groups = given[at];
    // A slot the title has not filled holds ones (`crate::indirect`).
    return given[at + 1] == 0 || given[at + 2] == 0 || groups > 65535 ? 0 : groups;
}
[numthreads(1, 1, 1)]
void main() {
    uint live = min(records, 4096);
    if (counted != 0) {
        live = min(live, counter[0]);
    }
    uint asked = 0;
    uint wanted = 0;
    uint i;
    for (i = 0; i < live; i++) {
        uint groups = groups_of(i);
        asked += groups;
        wanted += i < drawn ? groups : 0;
    }
    uint group_bytes = group_records * record_bytes + group_indices * 4;
    // A place begins where a record would, counted from the arena's start: up to a record later.
    wanted = min(wanted, ((until - from) * 256 - record_bytes) / group_bytes);
    uint units = wanted == 0 ? 0 : (wanted * group_bytes + record_bytes + 255) / 256;
    uint at = from;
    if (begins != 0) {
        arena[taken] = from + units;
    } else {
        InterlockedAdd(arena[taken], units, at);
    }
    uint left = at < until ? (until - at) * 256 : 0;
    uint placed = left > record_bytes ? min(wanted, (left - record_bytes) / group_bytes) : 0;
    uint first_record = (at * 256 + record_bytes - 1) / record_bytes;
    uint first_index = (first_record + placed * group_records) * record_bytes / 4;
    uint done = 0;
    for (i = 0; i < drawn; i++) {
        uint groups = i < live ? min(groups_of(i), placed - done) : 0;
        uint index = first_index + done * group_indices;
        arena[header + 2 * i] = first_record + done * group_records;
        arena[header + 2 * i + 1] = index;
        uint to = i * 8;
        made[to] = groups;
        made[to + 1] = 1;
        made[to + 2] = 1;
        made[to + 3] = groups * group_indices;
        made[to + 4] = 1;
        made[to + 5] = index;
        made[to + 6] = 0;
        made[to + 7] = 0;
        done += groups;
    }
    note[0] = asked;
    note[1] = placed;
    note[2] = at;
    note[3] = units;
    note[4] = number ^ asked ^ placed ^ at ^ units;
}
"#;

struct Prepare {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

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
            crate::host::root_param_constants(0, 13),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 2),
        ],
    )?;
    // SAFETY: the blob's own bytes live through the call; the description borrows the root
    // signature and never releases it.
    unsafe {
        let pso = host.device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.GetBufferPointer(),
                BytecodeLength: code.GetBufferSize(),
            },
            ..Default::default()
        })?;
        Ok(Prepare { root, pso })
    }
}

/// How this thread's runs of mesh draws are taken.
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Runs {
    Whole,
    /// The same, where no host list can be had for the part between the other two.
    InTwo,
    /// Each draw is recorded by itself, where it is.
    Single,
    /// Nothing the title records ends one, which is wrong.
    Endless,
}

#[cfg(test)]
thread_local! {
    pub(crate) static RUNS: std::cell::Cell<Runs> = const { std::cell::Cell::new(Runs::Whole) };
}

/// Whether waits stand where a card that runs work side by side needs them, which no picture of a
/// software device shows: what each list was given that touches the arena or the arguments, in the
/// order it was given it. Without enhanced barriers also whether each use finds the buffer in its
/// state.
#[cfg(test)]
pub(crate) mod order {
    use std::cell::{Cell, RefCell};

    use windows::Win32::Graphics::Direct3D12::*;

    use super::{ARENA, At, READ, arena, legacy};
    use crate::host::HostList;

    thread_local! {
        /// The wait that is left out, to see that it is missed.
        pub(crate) static SKIPPED: Cell<Option<At>> = const { Cell::new(None) };
        static NOTED: RefCell<Vec<(u64, Event)>> = const { RefCell::new(Vec::new()) };
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum By {
        /// A compute shader's write.
        Write,
        /// An atomic add of one: in any order with others.
        Add,
        /// A compute shader's or an indirect dispatch's read.
        Read,
        /// A draw's, which only a wait for everything waits for.
        Draw,
    }

    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Event {
        Wait {
            all: bool,
        },
        /// Of the bytes from an address to another. The card gives the draws of one run (the
        /// first number of `shared`) places that do not meet within them, and the dispatches of
        /// one draw parts of its place that do not.
        Touch {
            by: By,
            bytes: (u64, u64),
            shared: Option<(u32, u32)>,
        },
        /// A transition of the whole buffer at this address.
        State {
            at: u64,
            before: D3D12_RESOURCE_STATES,
            after: D3D12_RESOURCE_STATES,
        },
    }

    impl Event {
        fn touch(by: By, at: u64, bytes: u64) -> Event {
            Event::Touch { by, bytes: (at, at + bytes), shared: None }
        }
        pub(crate) fn write(at: u64, bytes: u64) -> Event {
            Event::touch(By::Write, at, bytes)
        }
        pub(crate) fn read(at: u64, bytes: u64) -> Event {
            Event::touch(By::Read, at, bytes)
        }
        pub(crate) fn draw(at: u64, bytes: u64) -> Event {
            Event::touch(By::Draw, at, bytes)
        }
        /// The dword at `at` that says how much of the arena is taken: `begins`, set, else added to.
        pub(crate) fn take(at: u64, begins: bool) -> Event {
            Event::touch(if begins { By::Write } else { By::Add }, at, 4)
        }
        pub(crate) fn shared(mut self, with: (u32, u32)) -> Event {
            if let Event::Touch { shared, .. } = &mut self {
                *shared = Some(with);
            }
            self
        }
    }

    pub(crate) fn note(list: &HostList, event: Event) {
        NOTED.with_borrow_mut(|noted| noted.push((list.id(), event)));
    }

    /// Notes the transitions among `barriers`.
    pub(super) fn transitions(list: &HostList, barriers: &[D3D12_RESOURCE_BARRIER]) {
        for barrier in barriers.iter().filter(|b| b.Type == D3D12_RESOURCE_BARRIER_TYPE_TRANSITION) {
            // SAFETY: the member its type names, of a live buffer.
            unsafe {
                let of = &barrier.Anonymous.Transition;
                let at = of.pResource.as_ref().map_or(0, |buffer| buffer.GetGPUVirtualAddress());
                note(list, Event::State { at, before: of.StateBefore, after: of.StateAfter });
            }
        }
    }

    /// The uses among `noted` that do not find the arena or the arguments in the state they need,
    /// and the transitions out of another state than the buffer has, by D3D12's rules for buffers
    /// in one `ExecuteCommandLists` call of `lists`: the common state at its start, which the first
    /// use leaves for its own, and no other change without a transition. And whether a buffer is
    /// left in another state than any list's first run names.
    fn wrong_states(noted: &[(u64, Event)], lists: &[u64]) -> Vec<String> {
        let mut wrong = Vec::new();
        let Some(arena) = arena().filter(|_| legacy::on()) else { return wrong };
        let made = arena.arguments.as_ref().expect("a buffer for the arguments");
        // SAFETY: a live buffer.
        let (from, bytes) = unsafe { (made.GetGPUVirtualAddress(), made.GetDesc().Width) };
        const WRITTEN: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        for (name, (from, end), read, rests) in [
            ("the arena", (arena.gpu, arena.gpu + ARENA), WRITTEN, READ),
            (
                "the arguments",
                (from, from + bytes),
                D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
                D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
            ),
        ] {
            let mut state = D3D12_RESOURCE_STATE_COMMON;
            for (list, event) in lists.iter().flat_map(|list| noted.iter().filter(move |(at, _)| at == list)) {
                let (needed, after) = match *event {
                    Event::Touch { by, bytes, .. } if (from..end).contains(&bytes.0) => {
                        let needed = match by {
                            By::Write | By::Add => WRITTEN,
                            // (The headers are read through the view that is written through.)
                            By::Read => read,
                            By::Draw => rests,
                        };
                        (needed, needed)
                    }
                    Event::State { at, before, after } if at == from => (before, after),
                    _ => continue,
                };
                if state != D3D12_RESOURCE_STATE_COMMON && state != needed {
                    wrong.push(format!("list {list}: {name} is in {:#x} at {event:x?}", state.0));
                }
                state = after;
            }
            if state != D3D12_RESOURCE_STATE_COMMON && state != rests {
                wrong.push(format!("{name} is left in {:#x}", state.0));
            }
        }
        wrong
    }

    /// What this thread noted so far, by the host list's number.
    pub(crate) fn taken() -> Vec<(u64, Event)> {
        NOTED.take()
    }

    /// What of `noted` a wait is missing for, the host lists run in the order of `lists`, and what
    /// a buffer is in the wrong state for.
    pub(crate) fn missing(noted: &[(u64, Event)], lists: &[u64]) -> Vec<String> {
        let mut wrong = wrong_states(noted, lists);
        // What nothing waited for yet.
        let mut open: Vec<Event> = Vec::new();
        for (list, event) in lists.iter().flat_map(|list| noted.iter().filter(move |(at, _)| at == list)) {
            let (by, bytes, shared) = match *event {
                Event::Touch { by, bytes, shared } => (by, bytes, shared),
                Event::Wait { all } => {
                    open.retain(|e| !all && matches!(e, Event::Touch { by: By::Draw, .. }));
                    continue;
                }
                Event::State { .. } => continue,
            };
            for earlier in &open {
                let Event::Touch { by: before, bytes: of, shared: with } = *earlier else { continue };
                let meets = of.0 < bytes.1 && bytes.0 < of.1;
                let writes = |by| matches!(by, By::Write | By::Add);
                let both = (by, before) == (By::Write, By::Write);
                let apart = matches!((shared, with), (Some(a), Some(b)) if a.0 == b.0 && (a.1 != b.1 || both));
                if meets && !apart && (writes(by) || writes(before)) && (by, before) != (By::Add, By::Add) {
                    wrong.push(format!("list {list}: {event:x?} behind {earlier:x?}"));
                }
            }
            open.push(*event);
        }
        wrong
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use larp_shader::emit::mesh_programs::{Kind, LANES, PRIMITIVES, Pixel, mesh, pixel};
    use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT;

    use crate::host::{Host, HostList};
    use crate::mesh_counts::{What, counted};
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
            self.at(at)
        }

        pub(crate) fn at(&self, at: usize) -> u64 {
            (self.start + at) as u64
        }
    }

    impl Drop for Memory {
        fn drop(&mut self) {
            crate::shadow::unregister(self.start, self.start as u64);
        }
    }

    /// The pipeline this thread made for `name` as its translations are now, else `make`'s: a
    /// title has one of a kind, by whose program its indirect draws are known again.
    pub(crate) fn once_a_thread(name: &str, make: impl FnOnce() -> Option<This>) -> This {
        thread_local! {
            static MADE: std::cell::RefCell<Vec<(String, This)>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let name = format!("{name} {}", larp_shader::emit::mesh_emulated());
        let made = MADE.with_borrow(|made| made.iter().find(|(n, _)| *n == name).map(|(_, p)| *p));
        made.unwrap_or_else(|| {
            let p = make().expect("a pipeline");
            MADE.with_borrow_mut(|made| made.push((name, p)));
            p
        })
    }

    /// Title pipelines of the test programs, made as the thread's translations are.
    pub(crate) fn pipeline(kind: Kind, ps: Pixel) -> This {
        once_a_thread(&format!("{kind:?} {ps:?}"), || {
            let ms = mesh(kind, larp_shader::emit::mesh_emulated());
            title_pipeline(vec![("mesh", ms), ("pixel", pixel(ps))], DXGI_FORMAT_R32G32B32A32_FLOAT)
        })
    }

    /// The most groups of `pipeline` that find a place when `draws` indirect draws share the
    /// arena, each with the same number; and in all, with the last draw taking what is left.
    pub(crate) fn shared_groups(pipeline: This, draws: u32) -> (u32, u32) {
        let e = crate::pipeline::host_pipeline(pipeline).and_then(|p| p.emulated.as_ref()).expect("an emulated one");
        let (group, record) = (super::group_bytes(e), u64::from(e.shape.record_bytes));
        let room = super::ROOM - super::SHARE;
        let each = (room / u64::from(draws) - record - super::UNIT) / group;
        let units = |groups: u64| (groups * group + record).div_ceil(super::UNIT) * super::UNIT;
        let left = (room - u64::from(draws - 1) * units(each) - record) / group;
        (each as u32, (u64::from(draws - 1) * each + left) as u32)
    }

    /// The units of the arena the indirect draws of a run share.
    pub(crate) const SHARED: std::ops::Range<u32> =
        (super::SHARE / super::UNIT) as u32..(super::ROOM / super::UNIT) as u32;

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

    /// Dispatches, waits, draws, bytes of output (of indirect draws once their notes are read)
    /// and host lists more, so far.
    pub(crate) fn counts() -> [u64; 5] {
        [What::Dispatches, What::Waits, What::Draws, What::Bytes, What::Lists].map(counted)
    }
}

#[cfg(test)]
pub(crate) mod tests {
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
            assert!(s.execute_indirect(list, None, (10, 12, 1), at, None) == Prepare::Ready);
        }),
        ("indirect records and their count", |list, s, m| {
            s.set_pipeline(pipeline(FACETS, Pixel::Facet));
            user(s, full(0.5));
            // (no groups; none in y; and the fourth is past the count)
            let at = m.write(256, &[0, 1, 1, 9, 9, 2, 0, 1, 9, 9, 3, 1, 1, 9, 9, 4, 1, 1, 9, 9]);
            let count = m.write(512, &[3]);
            assert!(s.execute_indirect(list, None, (10, 20, 4), at, Some(count)) == Prepare::Ready);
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
                    assert!(s.execute_indirect(list, None, (10, 12, 2), at, None) == Prepare::Ready);
                }
            }
        }),
        ("an indirect record no groups are written in", |list, s, m| {
            s.set_pipeline(pipeline(PLAIN, Pixel::Colour));
            user(s, full(0.0));
            let at = m.write(256, &[1, 1, 1, 0, 0, 0]);
            assert!(s.execute_indirect(list, None, (10, 12, 2), at, None) == Prepare::Ready);
        }),
    ];

    /// Every scene, for a debug layer that listens (`crate::barriers`' tests): says its picture's
    /// name.
    pub(crate) fn draw_scenes() {
        let host = crate::host::host().expect("a D3D12 host");
        for (scene, record) in SCENES {
            let mut memory = Memory::new();
            let drawn = emulating(true, || picture(host, |list, state| record(list, state, &mut memory)));
            eprintln!("picture of {scene}: {}", name(&drawn));
        }
    }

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
                                assert!(state.execute_indirect(list, None, (10, 12, 1), at, None) == Prepare::Ready);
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
