//! The barriers of a host device with no enhanced barriers, as legacy
//! `ResourceBarrier` calls.
//!
//! On only where the device reports none
//! (`D3D12_OPTIONS12.EnhancedBarriersSupported`) and `LARP_ALLOW_NO_RT`
//! lets such a card run ([`turn_on`], once, before the first list is made).
//! Everywhere else nothing here runs: [`super::record`] reads one bool.
//!
//! Every barrier of the layer's on a title texture and every wait of its own
//! comes through [`super::record`] as the enhanced barriers it would be. Here
//! they become transitions, unordered access barriers, aliasing barriers and
//! discards ([`plan`]).
//!
//! # The state of a layout
//!
//! A legacy transition names the state a subresource is in, and D3D12 has no
//! way to ask. The title's entries name the layout before, and each layout is
//! given one state that depends on nothing but the texture itself ([`state`]):
//! not on the entry's access, which differs between the entry that enters a
//! layout and the one that leaves it. So the state before one entry is the
//! state after the entry before it, with nothing kept, in whatever order the
//! lists were recorded. A read layout becomes every read state it holds
//! together: none of them is a write, so none is mixed with one.
//!
//! - **The common layout** is the common state. The layer's own copies and
//!   reads of a texture in it are given barriers here ([`holds`]), where
//!   enhanced barriers need none: a texture that a copy promotes to COPY_DEST
//!   does not decay to the common state at the end of an
//!   `ExecuteCommandLists` call, and in one call nothing decays.
//! - **The undefined layout** has no legacy counterpart. It is given the state
//!   in which D3D12 takes a discard or a clear of the texture ([`rest`]). An
//!   entry into it is a transition to that state, made while the texture still
//!   has its memory. An entry out of it is an aliasing barrier for a texture
//!   that shares memory (`crate::poolheap`), a discard of a target whose
//!   contents the title gives up, and a transition from that state. A texture
//!   the title creates in no layout is made in it.
//! - **An entry may leave UNDEFINED whatever the layout before**, which no
//!   legacy barrier may. Where the title does so with a texture it did not put
//!   back first, the missing transition is recorded ahead of the entry
//!   ([`super::Read::leave_undefined`]) or, if an earlier list has the texture
//!   in that layout, ahead of the list at its submission
//!   (`crate::host::HostList::undefined_at_submission`).
//!
//! # The order in one call
//!
//! The entries of one `Barrier` call stand for one point in time; legacy
//! barriers run in the order given. Those that give memory up go first, then
//! the aliasing barriers, the discards, and the entries that take memory into
//! use ([`plan`]). A subresource named twice in one `ResourceBarrier` call is an
//! error of its own, so the second starts another call.
//!
//! # Buffers
//!
//! The title's buffer entries are global barriers by now, with no resource
//! ([`super`]). Two legacy barriers name none:
//!
//! - The unordered access barrier of no resource orders shaders' unordered
//!   access and nothing else (DirectX-Specs `D3D12EnhancedBarriers.md`, "UAV
//!   Barriers": unordered access on both sides). It is what a wait of shader
//!   writes for shader writes becomes.
//! - The aliasing barrier between no resource and none ([`Op::Stall`]) is what
//!   every other wait with a write becomes, a shader's resource read behind a
//!   shader's write as well. The same document guarantees "a full GPU
//!   execution stall" for it and says that an aliasing barrier "typically"
//!   waits until "writes are flushed".
//!
//! **Neither says that the caches a later read goes through are emptied**, and
//! constants, indices, indirect arguments and resource reads have caches of
//! their own. So around the stall small buffers of the layer's ([`Flush`]) go
//! from their resting read states to the state of the write and back: the
//! barrier the title's entry would be on its own buffer, on another. A driver
//! that empties a cache for such a barrier does so for the named buffer at
//! least; that it is for all memory is an assumption, and no card has run it
//! here. It adds to the stall and nothing depends on it alone.
//!
//! The stall is dear. A call makes one at most, however many waits it holds
//! ([`Counts`] has how many there were, and how many a shader's resource read
//! alone asked for).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{
    ACCESS_COMMON, ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, ACCESS_DEPTH_STENCIL_WRITE, ACCESS_NO_ACCESS,
    ACCESS_RENDER_TARGET, ACCESS_RTAS_READ, ACCESS_RTAS_WRITE, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS,
    ALL_SUBRESOURCES, Global, LAYOUT_UNDEFINED, SYNC_NONE, Texture,
};

static ON: AtomicBool = AtomicBool::new(false);

/// Whether the host device's barriers are legacy ones (the module's notes).
#[inline]
pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

/// The host device in the making has no enhanced barriers and may run
/// without: every barrier from here on is a legacy one. Before the device's
/// first list and texture, for the run.
pub(crate) fn turn_on() {
    ON.store(true, Relaxed);
}

// D3D12_RESOURCE_STATES.
const COMMON: u32 = 0;
const VERTEX_AND_CONSTANT_BUFFER: u32 = 0x1;
const INDEX_BUFFER: u32 = 0x2;
const RENDER_TARGET: u32 = 0x4;
const UNORDERED_ACCESS: u32 = 0x8;
const DEPTH_WRITE: u32 = 0x10;
const DEPTH_READ: u32 = 0x20;
/// NON_PIXEL_SHADER_RESOURCE and PIXEL_SHADER_RESOURCE.
const SHADER_RESOURCE: u32 = 0x40 | 0x80;
const INDIRECT_ARGUMENT: u32 = 0x200;
const COPY_DEST: u32 = 0x400;
const COPY_SOURCE: u32 = 0x800;
const RESOLVE_DEST: u32 = 0x1000;
const RESOLVE_SOURCE: u32 = 0x2000;

/// What the states of a texture depend on besides its layout.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Kind {
    /// Its resource flags (`D3D12_RESOURCE_FLAGS`).
    pub(super) flags: u32,
    /// Mips, array slices (one for a volume) and planes.
    pub(super) shape: [u32; 3],
    pub(super) samples: u32,
}

impl Kind {
    fn of(texture: &ID3D12Resource) -> Kind {
        // SAFETY: a plain query on a live resource.
        let desc = unsafe { texture.GetDesc() };
        let slices = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(desc.DepthOrArraySize) };
        Kind {
            flags: desc.Flags.0 as u32,
            shape: [u32::from(desc.MipLevels).max(1), slices.max(1), planes(desc.Format.0 as u32)],
            samples: desc.SampleDesc.Count,
        }
    }

    fn target(&self) -> bool {
        self.flags & D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0 as u32 != 0
    }

    fn depth(&self) -> bool {
        self.flags & D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0 as u32 != 0
    }
}

/// The planes of a texture of `format` (`D3D12_FEATURE_FORMAT_INFO`'s): two
/// for the formats of a depth and a stencil plane, two or three for video's.
fn planes(format: u32) -> u32 {
    match format {
        19..=22 | 44..=47 => 2,
        103..=106 | 110 | 130 => 2,
        131 | 132 => 3,
        _ => 1,
    }
}

/// The state that stands for the undefined layout: where D3D12 takes a
/// discard or clear of a target (DiscardResource), else the common state.
fn rest(kind: &Kind) -> u32 {
    if kind.depth() {
        DEPTH_WRITE
    } else if kind.target() {
        RENDER_TARGET
    } else {
        COMMON
    }
}

/// The one state a subresource of a texture of `kind` is in while the
/// layer has it in host layout `layout` (the module's notes).
pub(super) fn state(layout: u32, kind: &Kind) -> u32 {
    // Every read a layout holds: a depth texture's test against itself, a
    // resolve out of a texture of several samples.
    let reads = SHADER_RESOURCE
        | COPY_SOURCE
        | if kind.depth() { DEPTH_READ } else { 0 }
        | if kind.samples > 1 { RESOLVE_SOURCE } else { 0 };
    let state = match layout {
        LAYOUT_UNDEFINED => rest(kind),
        1 | 19 | 25 => reads,
        2 => RENDER_TARGET,
        3 | 20 | 26 => UNORDERED_ACCESS,
        4 => DEPTH_WRITE,
        5 => DEPTH_READ,
        // (11: read as a shading rate image, which such a card has not.)
        6 | 11 | 21 | 27 => SHADER_RESOURCE,
        7 | 22 | 28 => COPY_SOURCE,
        8 | 23 | 29 => COPY_DEST,
        9 => RESOLVE_SOURCE,
        10 => RESOLVE_DEST,
        // COMMON, the queues' own, and the title's 31 (never seen here:
        // `super::side` makes it COMMON).
        _ => COMMON,
    };
    crate::host::legal_for(kind.flags, state)
}

/// The state a texture of resource flags `flags` and `samples` is made in
/// for host layout `layout`.
pub(crate) fn made_in(layout: u32, flags: u32, samples: u32) -> D3D12_RESOURCE_STATES {
    D3D12_RESOURCE_STATES(state(layout, &Kind { flags, shape: [1, 1, 1], samples }) as i32)
}

/// [`super::holds`] here: the layouts whose state has the access's in it.
/// Not the common layout, which D3D12 would promote (the module's notes).
pub(super) fn holds(layout: u32, access: u32) -> bool {
    match access {
        ACCESS_SHADER_RESOURCE => matches!(layout, 1 | 6 | 19 | 21),
        ACCESS_COPY_SOURCE => matches!(layout, 1 | 7 | 19 | 22),
        ACCESS_COPY_DEST => matches!(layout, 8 | 23),
        _ => false,
    }
}

/// One thing a list does for a `Barrier` call. Resources are borrowed
/// pointers, as [`Texture`]'s.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Op {
    /// `subresource` by index, or [`ALL_SUBRESOURCES`].
    Transition { resource: usize, subresource: u32, before: u32, after: u32 },
    /// Unordered access of `resource`, or of any resource for 0.
    Unordered { resource: usize },
    /// `after` takes over memory that another resource had.
    Alias { after: usize },
    /// The aliasing barrier that names no resource: all work before it ends,
    /// and its writes reach memory, before any after it starts (the module's
    /// notes, "Buffers").
    Stall,
    /// The contents of `count` subresources from `first` are given up; all
    /// of them for a `first` of [`ALL_SUBRESOURCES`]. Not part of a
    /// `ResourceBarrier` call: what stands before it ends one.
    Discard { resource: usize, first: u32, count: u32 },
    /// What follows goes into another `ResourceBarrier` call.
    Cut,
}

/// The layer's own buffers that stand for the title's in a global barrier
/// (the module's notes, "Buffers"): one that shaders write and one that
/// copies write, each without and with the indirect arguments' read in its
/// resting state (that read makes the card's front end wait as well).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Flush {
    pub(super) unordered: [usize; 2],
    pub(super) copied: [usize; 2],
}

/// The state a [`Flush`] buffer rests in, by whether indirect arguments are
/// read behind it. A buffer decays to the common state after each
/// `ExecuteCommandLists` call; a transition out of the common state may name
/// any state D3D12 promotes a buffer to as the one before, so this one is
/// right in a call's first list and in its later ones.
pub(super) const RESTS: [u32; 2] = {
    let reads = VERTEX_AND_CONSTANT_BUFFER | INDEX_BUFFER | SHADER_RESOURCE | COPY_SOURCE;
    [reads, reads | INDIRECT_ARGUMENT]
};

/// What the global barriers of one call come to.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Waits {
    /// Unordered access behind or ahead of unordered access.
    unordered: bool,
    /// Anything else behind or ahead of a write.
    stall: bool,
    /// And not for shaders' resource reads behind shaders' writes alone.
    wide: bool,
    /// Shader writes, then copies' writes, with reads or other writes on the
    /// other side: without and with indirect arguments read after.
    shaders: [bool; 2],
    copies: [bool; 2],
}

fn waits(globals: &[Global]) -> Waits {
    const WRITES: u32 = ACCESS_UNORDERED_ACCESS
        | ACCESS_COPY_DEST
        | ACCESS_RENDER_TARGET
        | ACCESS_DEPTH_STENCIL_WRITE
        | 0x100
        | 0x1000
        | ACCESS_RTAS_WRITE;
    let mut waits = Waits::default();
    for g in globals {
        let sides = g.access;
        if sides.contains(&ACCESS_NO_ACCESS) {
            continue;
        }
        let names = |bits: u32| sides.iter().any(|&a| a == ACCESS_COMMON || a & bits != 0);
        let only = |bits: u32| sides.iter().all(|&a| a != ACCESS_COMMON && a & !bits == 0);
        // Reads behind reads wait for nothing. Copies behind copies do by
        // themselves: a legacy list runs each to its end before the next.
        // Ray-tracing structures: such a card has none.
        if !names(WRITES) || only(ACCESS_COPY_DEST | ACCESS_COPY_SOURCE) || only(ACCESS_RTAS_READ | ACCESS_RTAS_WRITE) {
            continue;
        }
        waits.unordered |= names(ACCESS_UNORDERED_ACCESS);
        if only(ACCESS_UNORDERED_ACCESS) {
            continue;
        }
        waits.stall = true;
        waits.wide |= g.access != [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE];
        let indirect = usize::from(g.orders_indirect());
        waits.shaders[indirect] |= names(ACCESS_UNORDERED_ACCESS);
        waits.copies[indirect] |= names(ACCESS_COPY_DEST);
    }
    // The buffer with the longer list of reads does for the other.
    for kind in [&mut waits.shaders, &mut waits.copies] {
        kind[0] &= !kind[1];
    }
    waits
}

/// What a list records for one `Barrier` call of the global barriers
/// `globals` and the texture barriers `textures`, into `out` (emptied
/// first). `kind` describes a texture; `pooled` says whether it shares its
/// memory with others; `flush`: the layer's buffers, if there are any. Says
/// what the global barriers came to.
pub(super) fn plan(
    globals: &[Global],
    textures: &[Texture],
    kind: impl Fn(usize) -> Kind,
    pooled: impl Fn(usize) -> bool,
    flush: Option<&Flush>,
    out: &mut Vec<Op>,
) -> Waits {
    out.clear();
    let waits = waits(globals);
    let used = |f: &Flush| {
        let of = |asked: [bool; 2], buffers: [usize; 2], written: u32| {
            (0..2).filter(move |&i| asked[i]).map(move |i| (buffers[i], RESTS[i], written))
        };
        of(waits.shaders, f.unordered, UNORDERED_ACCESS).chain(of(waits.copies, f.copied, COPY_DEST))
    };
    if let Some(f) = flush {
        for (resource, rest, written) in used(f) {
            out.push(Op::Transition { resource, subresource: ALL_SUBRESOURCES, before: rest, after: written });
        }
    }
    if waits.stall {
        out.push(Op::Stall);
        cut(out);
    }
    if let Some(f) = flush {
        for (resource, rest, written) in used(f) {
            out.push(Op::Transition { resource, subresource: ALL_SUBRESOURCES, before: written, after: rest });
        }
    }
    if waits.unordered {
        out.push(Op::Unordered { resource: 0 });
    }
    let leaves = |t: &Texture| t.layout[0] == LAYOUT_UNDEFINED && t.layout[1] != LAYOUT_UNDEFINED;
    let Some(first) = textures.iter().position(leaves) else {
        for t in textures {
            entry(t, &kind(t.resource as usize), out);
        }
        return waits;
    };
    // Whether entry `i`'s texture was taken into use by it or one before
    // it in this call.
    let taken =
        |i: usize| i >= first && textures[first..=i].iter().any(|t| t.resource == textures[i].resource && leaves(t));
    // What gives memory up, and what has nothing to do with memory.
    for (i, t) in textures.iter().enumerate() {
        if !taken(i) {
            entry(t, &kind(t.resource as usize), out);
        }
    }
    // Then the memory changes hands,
    cut(out);
    for t in textures.iter().filter(|t| leaves(t)) {
        let alias = Op::Alias { after: t.resource as usize };
        if pooled(t.resource as usize) && !out.contains(&alias) {
            out.push(alias);
        }
    }
    cut(out);
    // the old contents of targets are given up: D3D12 asks a clear, copy or
    // discard of a target before anything else once memory was shared, flag
    // or not, for what the card keeps beside its texels;
    for t in textures.iter().filter(|t| leaves(t)) {
        let resource = t.resource as usize;
        let kind = kind(resource);
        if (kind.target() || kind.depth()) && (t.flags & 1 != 0 || pooled(resource)) {
            discard(resource, t.sub, &kind, out);
        }
    }
    // and what takes it into use.
    for (i, t) in textures.iter().enumerate() {
        if taken(i) {
            entry(t, &kind(t.resource as usize), out);
        }
    }
    waits
}

/// Ends the `ResourceBarrier` call in the making, if there is one.
fn cut(out: &mut Vec<Op>) {
    if !matches!(out.last(), None | Some(Op::Cut | Op::Discard { .. })) {
        out.push(Op::Cut);
    }
}

/// One texture barrier, as transitions or an unordered access barrier.
fn entry(t: &Texture, kind: &Kind, out: &mut Vec<Op>) {
    let resource = t.resource as usize;
    let after = state(t.layout[1], kind);
    let before = match state(t.layout[0], kind) {
        // What only copies wrote in the common state is in COPY_DEST, and
        // stays there (the module's notes). Right as well where a barrier of
        // the layer's brought it back: the common state may be left as any
        // state D3D12 promotes to.
        COMMON if t.layout[0] != LAYOUT_UNDEFINED && t.access[0] == ACCESS_COPY_DEST => COPY_DEST,
        state => state,
    };
    if before == after {
        // Shader writes behind shader writes. A target's are in order by
        // themselves, and copies' (`waits`).
        let again = Op::Unordered { resource };
        if before == UNORDERED_ACCESS && t.sync[0] != SYNC_NONE && !this_call(out).contains(&again) {
            out.push(again);
        }
        return;
    }
    let mut to = |subresource: u32| {
        let named = |op: &Op| {
            matches!(op, Op::Transition { resource: r, subresource: s, .. } if *r == resource
                && (*s == subresource || *s == ALL_SUBRESOURCES || subresource == ALL_SUBRESOURCES))
        };
        if this_call(out).iter().any(named) {
            out.push(Op::Cut);
        }
        out.push(Op::Transition { resource, subresource, before, after });
    };
    if covers(kind.shape, t.sub) {
        to(ALL_SUBRESOURCES);
    } else {
        subresources(kind.shape, t.sub).for_each(&mut to);
    }
}

/// What the `ResourceBarrier` call in the making holds so far.
fn this_call(out: &[Op]) -> &[Op] {
    let from = out.iter().rposition(|op| matches!(op, Op::Cut | Op::Discard { .. })).map_or(0, |at| at + 1);
    &out[from..]
}

/// The discard of the subresources `sub` of a target, in as few runs of
/// indices as they make.
fn discard(resource: usize, sub: [u32; 6], kind: &Kind, out: &mut Vec<Op>) {
    if covers(kind.shape, sub) {
        let whole = Op::Discard { resource, first: ALL_SUBRESOURCES, count: 0 };
        if !out.contains(&whole) {
            out.push(whole);
        }
        return;
    }
    for index in subresources(kind.shape, sub) {
        match out.last_mut() {
            Some(Op::Discard { resource: r, first, count }) if *r == resource && *first + *count == index => *count += 1,
            _ => out.push(Op::Discard { resource, first: index, count: 1 }),
        }
    }
}

/// A barrier's subresource range on a texture of `shape` as mips, slices and
/// planes, `None` for one named by index ([`super::subresource_in_range`]). A
/// count may be `u32::MAX`, all that remain; a slice or plane count of zero
/// is taken as one, as `super::clear_ranges` does.
fn spans([mips, slices, planes]: [u32; 3], sub: [u32; 6]) -> Option<[std::ops::Range<u32>; 3]> {
    let span = |first: u32, count: u32, all: u32| first.min(all)..first.saturating_add(count.max(1)).min(all);
    (sub[1] != 0).then(|| [span(sub[0], sub[1], mips), span(sub[2], sub[3], slices), span(sub[4], sub[5], planes)])
}

/// Whether range `sub` names every subresource of a texture of `shape`.
fn covers(shape: [u32; 3], sub: [u32; 6]) -> bool {
    match spans(shape, sub) {
        Some(spans) => spans.iter().zip(shape).all(|(span, all)| *span == (0..all)),
        None => sub[0] == ALL_SUBRESOURCES || (sub[0] == 0 && shape == [1, 1, 1]),
    }
}

/// The indices of the subresources that range `sub` names, rising: mip, then
/// slice, then plane.
fn subresources(shape: [u32; 3], sub: [u32; 6]) -> impl Iterator<Item = u32> {
    let [mips, slices, planes] = shape;
    let total = mips * slices * planes;
    let [mip, slice, plane] = spans(shape, sub).unwrap_or_else(|| match sub[0] {
        // (One index: a span of the first dimension, over the end of a row.)
        index if index < total => [index..index + 1, 0..1, 0..1],
        _ => [0..0, 0..0, 0..0],
    });
    plane.flat_map(move |p| {
        let mip = mip.clone();
        slice.clone().flat_map(move |s| mip.clone().map(move |m| m + s * mips + p * mips * slices))
    })
}

/// [`super::record`] on such a device: what [`plan`] makes of the call,
/// into `list`.
pub(super) fn record(list: &ID3D12GraphicsCommandList7, globals: &[Global], textures: &[Texture]) {
    thread_local! {
        // Kept across calls: the largest a call needed is not made again.
        static SCRATCH: std::cell::RefCell<(Vec<Op>, Vec<D3D12_RESOURCE_BARRIER>)> = Default::default();
    }
    // SAFETY: the pointers are those of `textures`, whose textures the
    // caller holds.
    let live = |resource: usize| unsafe { ID3D12Resource::from_raw(resource as *mut _) };
    let kind = |resource: usize| Kind::of(&std::mem::ManuallyDrop::new(live(resource)));
    let pooled = |resource: usize| crate::poolheap::pooled(&std::mem::ManuallyDrop::new(live(resource)));
    let flush = if globals.is_empty() { None } else { flush() };
    SCRATCH.with_borrow_mut(|(ops, barriers)| {
        let _waits = plan(globals, textures, kind, pooled, flush, ops);
        #[cfg(any(test, feature = "diagnostics"))]
        COUNTS.lock().unwrap_or_else(|e| e.into_inner()).add(ops, _waits);
        barriers.clear();
        for op in ops.iter() {
            match *op {
                Op::Cut => send(list, barriers),
                Op::Discard { resource, first, count } => {
                    send(list, barriers);
                    let region = D3D12_DISCARD_REGION { FirstSubresource: first, NumSubresources: count, ..Default::default() };
                    let region = (first != ALL_SUBRESOURCES).then_some(std::ptr::from_ref(&region));
                    // SAFETY: an open direct list; a target the caller
                    // holds, in the state a discard needs (`rest`).
                    unsafe { list.DiscardResource(&*std::mem::ManuallyDrop::new(live(resource)), region) };
                }
                op => barriers.extend(native(op)),
            }
        }
        send(list, barriers);
    });
}

/// What the legacy barriers so far were: what the safe form of a wait costs.
#[cfg(any(test, feature = "diagnostics"))]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Counts {
    /// `Barrier` calls translated, and the `ResourceBarrier` calls they made.
    pub(crate) calls: u64,
    pub(crate) native: u64,
    /// Transitions of textures, and of the layer's [`Flush`] buffers.
    pub(crate) transitions: u64,
    pub(crate) stand_ins: u64,
    /// Unordered access barriers of no resource, and of a texture.
    pub(crate) unordered: u64,
    pub(crate) unordered_textures: u64,
    /// Stalls ([`Op::Stall`]), and those of them that nothing but shaders'
    /// resource reads behind shaders' writes asked for.
    pub(crate) stalls: u64,
    pub(crate) stalls_for_shader_reads: u64,
    /// Aliasing barriers of a texture, and discards.
    pub(crate) aliases: u64,
    pub(crate) discards: u64,
}

#[cfg(any(test, feature = "diagnostics"))]
static COUNTS: std::sync::Mutex<Counts> = std::sync::Mutex::new(Counts {
    calls: 0,
    native: 0,
    transitions: 0,
    stand_ins: 0,
    unordered: 0,
    unordered_textures: 0,
    stalls: 0,
    stalls_for_shader_reads: 0,
    aliases: 0,
    discards: 0,
});

#[cfg(any(test, feature = "diagnostics"))]
impl Counts {
    /// One call's `ops` ([`plan`]) and what its waits came to.
    fn add(&mut self, ops: &[Op], waits: Waits) {
        self.calls += 1;
        self.native += ops.split(|op| matches!(op, Op::Cut | Op::Discard { .. })).filter(|call| !call.is_empty()).count() as u64;
        self.stalls_for_shader_reads += u64::from(waits.stall && !waits.wide);
        // (The buffers' transitions stand before the textures', two for each.)
        let stand_ins = [waits.shaders, waits.copies].as_flattened().iter().filter(|&&asked| asked).count() as u64 * 2;
        let stand_ins = if ops.first().is_some_and(|op| matches!(op, Op::Transition { .. })) { stand_ins } else { 0 };
        self.stand_ins += stand_ins;
        for op in ops {
            match op {
                Op::Transition { .. } => self.transitions += 1,
                Op::Unordered { resource: 0 } => self.unordered += 1,
                Op::Unordered { .. } => self.unordered_textures += 1,
                Op::Stall => self.stalls += 1,
                Op::Alias { .. } => self.aliases += 1,
                Op::Discard { .. } => self.discards += 1,
                Op::Cut => {}
            }
        }
        self.transitions -= stand_ins;
    }
}

/// The counts so far, from zero again.
#[cfg(any(test, feature = "diagnostics"))]
pub(crate) fn take_counts() -> Counts {
    std::mem::take(&mut *COUNTS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// One `ResourceBarrier` call of `barriers`, which it empties; none for none.
fn send(list: &ID3D12GraphicsCommandList7, barriers: &mut Vec<D3D12_RESOURCE_BARRIER>) {
    if !barriers.is_empty() {
        // SAFETY: an open list; resources the caller of `record` holds, or
        // our own buffers, which are never let go.
        unsafe { list.ResourceBarrier(barriers) };
        barriers.clear();
    }
}

/// A borrowed pointer to a resource, which the barrier never releases (null
/// for 0).
fn borrowed(resource: usize) -> std::mem::ManuallyDrop<Option<ID3D12Resource>> {
    // SAFETY: an interface pointer or null, of the same size, never dropped.
    std::mem::ManuallyDrop::new(unsafe { std::mem::transmute::<usize, Option<ID3D12Resource>>(resource) })
}

/// `op` as D3D12 takes it, if it is part of a `ResourceBarrier` call.
fn native(op: Op) -> Option<D3D12_RESOURCE_BARRIER> {
    let (kind, barrier) = match op {
        Op::Transition { resource, subresource, before, after } => (
            D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: borrowed(resource),
                    Subresource: subresource,
                    StateBefore: D3D12_RESOURCE_STATES(before as i32),
                    StateAfter: D3D12_RESOURCE_STATES(after as i32),
                }),
            },
        ),
        Op::Unordered { resource } => (
            D3D12_RESOURCE_BARRIER_TYPE_UAV,
            D3D12_RESOURCE_BARRIER_0 {
                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: borrowed(resource) }),
            },
        ),
        Op::Alias { after } => (
            D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
            D3D12_RESOURCE_BARRIER_0 {
                Aliasing: std::mem::ManuallyDrop::new(D3D12_RESOURCE_ALIASING_BARRIER {
                    pResourceBefore: borrowed(0),
                    pResourceAfter: borrowed(after),
                }),
            },
        ),
        Op::Stall => (
            D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
            D3D12_RESOURCE_BARRIER_0 { Aliasing: std::mem::ManuallyDrop::default() },
        ),
        Op::Discard { .. } | Op::Cut => return None,
    };
    Some(D3D12_RESOURCE_BARRIER { Type: kind, Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE, Anonymous: barrier })
}

/// The run's [`Flush`] buffers, made at the first global barrier. `None`,
/// said once, where the device gives none: the stall then stands alone.
fn flush() -> Option<&'static Flush> {
    static BUFFERS: std::sync::OnceLock<Option<(Flush, [ID3D12Resource; 4])>> = std::sync::OnceLock::new();
    /// Bytes of each: nothing reads or writes them.
    const SIZE: u64 = 256;
    BUFFERS
        .get_or_init(|| {
            let host = crate::host::host()?;
            let made: Option<Vec<ID3D12Resource>> =
                (0..4).map(|_| host.uav_buffer(crate::hostmem::Pool::Copies, SIZE)).collect();
            let Some(Ok(buffers)) = made.map(<[ID3D12Resource; 4]>::try_from) else {
                tracing::warn!("legacy barriers: no buffers to stand for the title's; a wait for one is the stall alone");
                return None;
            };
            for buffer in &buffers {
                crate::host::name(buffer, || "stands for the title's buffers in legacy barriers".to_owned());
            }
            let [a, b, c, d] = buffers.each_ref().map(|b| b.as_raw() as usize);
            Some((Flush { unordered: [a, b], copied: [c, d] }, buffers))
        })
        .as_ref()
        .map(|(flush, _)| flush)
}

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;
