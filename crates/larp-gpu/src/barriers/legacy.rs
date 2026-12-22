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
//!   shader's write as well. `CreatePlacedResource`'s documentation ("Notes on
//!   the aliasing barrier") allows it and gives it the memory coherence and
//!   the synchronization of an `ExecuteCommandLists` call's end, which is a
//!   full finish and flush of the card's work: whatever read comes after sees
//!   what was written.
//!
//! The stall is dear, and nothing documented is cheaper: a transition would
//! have to name the buffer and the state it is in, and the title's buffers
//! are ranges of host buffers they share, each read in one place while it is
//! written in another. A call makes one stall at most, however many waits it
//! holds ([`Counts`] has how many there were, and how many a shader's
//! resource read alone asked for).
//!
//! A buffer of the layer's own of which every use is known is transitioned by
//! name instead ([`buffer`]): the scratch of clamped arguments
//! (`crate::indirect`) and what mesh programs write where they are emulated
//! (`crate::draw::meshemu`).
//!
//! # The rule the title's buffers break
//!
//! An open risk, which only such a card can settle. D3D12 promotes a buffer
//! to the state of its first use in an `ExecuteCommandLists` call, and a use
//! that state does not hold needs a transition. The stall is none: a host
//! buffer whose range was read as indirect arguments and is then copied to is
//! INDIRECT_ARGUMENT by the rule where the copy asks for COPY_DEST. The debug
//! layer says so (INVALID_SUBRESOURCE_STATE, an error; seen on Windows' own
//! software device, which draws the right picture all the same). The runtime
//! does not check without that layer, and all work is finished and flushed at
//! that point, but nothing documented promises what a driver makes of a use
//! in the wrong state.
//!
//! The rule can be kept without a call of its own for each case: a second
//! buffer over the same bytes of the same heap, used for copies' writes
//! alone, is promoted by itself, and the stall already is the barrier D3D12
//! asks for between two resources of the same memory. That takes placed
//! buffers throughout and a third for shaders' writes, whose addresses would
//! then differ from those the title's views were made with. Not done.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::resource::HostTexture;

use super::{
    ACCESS_COMMON, ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, ACCESS_DEPTH_STENCIL_WRITE, ACCESS_NO_ACCESS,
    ACCESS_RENDER_TARGET, ACCESS_RTAS_READ, ACCESS_RTAS_WRITE, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS,
    ALL_SUBRESOURCES, Global, LAYOUT_COMMON, LAYOUT_UNDEFINED, SYNC_ALL, SYNC_NONE, Texture, WHOLE,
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
const RENDER_TARGET: u32 = 0x4;
const UNORDERED_ACCESS: u32 = 0x8;
const DEPTH_WRITE: u32 = 0x10;
const DEPTH_READ: u32 = 0x20;
/// NON_PIXEL_SHADER_RESOURCE and PIXEL_SHADER_RESOURCE.
const SHADER_RESOURCE: u32 = 0x40 | 0x80;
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
    /// and what it wrote is seen by all work after it (the module's notes,
    /// "Buffers").
    Stall,
    /// The contents of `count` subresources from `first` are given up; all
    /// of them for a `first` of [`ALL_SUBRESOURCES`]. Not part of a
    /// `ResourceBarrier` call: what stands before it ends one.
    Discard { resource: usize, first: u32, count: u32 },
    /// What follows goes into another `ResourceBarrier` call.
    Cut,
}

/// What the global barriers of one call come to.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Waits {
    /// Unordered access behind or ahead of unordered access.
    unordered: bool,
    /// Anything else behind or ahead of a write.
    stall: bool,
    /// And not for shaders' resource reads behind shaders' writes alone.
    wide: bool,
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
    }
    waits
}

/// What a list records for one `Barrier` call of the global barriers
/// `globals` and the texture barriers `textures`, into `out` (emptied
/// first). `kind` describes a texture; `pooled` says whether it shares its
/// memory with others. Says what the global barriers came to.
pub(super) fn plan(
    globals: &[Global],
    textures: &[Texture],
    kind: impl Fn(usize) -> Kind,
    pooled: impl Fn(usize) -> bool,
    out: &mut Vec<Op>,
) -> Waits {
    out.clear();
    let waits = waits(globals);
    if waits.stall {
        out.push(Op::Stall);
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
        COMMON if t.layout[0] != LAYOUT_UNDEFINED => promoted(t, kind),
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

/// The state the common state is left as: what the entry says was done in it
/// is what D3D12 promoted the texture to, and that lasts until a barrier says
/// otherwise (a copy's writes) or the `ExecuteCommandLists` call ends (reads).
/// Right as well where nothing was: "it is correct to use either COMMON or any
/// promotable state" (Direct3D 12's documentation, "Common state promotion").
/// A depth texture is never promoted.
fn promoted(t: &Texture, kind: &Kind) -> u32 {
    let reads = |access: u32| access != ACCESS_COMMON && access & !(ACCESS_SHADER_RESOURCE | ACCESS_COPY_SOURCE) == 0;
    if kind.depth() {
        COMMON
    } else if t.access[0] == ACCESS_COPY_DEST {
        COPY_DEST
    } else if reads(t.access[0]) && !(state(t.layout[1], kind) == COMMON && reads(t.access[1])) {
        let shaders = if t.access[0] & ACCESS_SHADER_RESOURCE != 0 { SHADER_RESOURCE } else { 0 };
        let copies = if t.access[0] & ACCESS_COPY_SOURCE != 0 { COPY_SOURCE } else { 0 };
        crate::host::legal_for(kind.flags, shaders | copies)
    } else {
        COMMON
    }
}

/// The legacy state D3D12 promoted each subresource of a texture in the common
/// layout to, COMMON for none: one for all, or one each once they differ.
#[derive(Default)]
pub(crate) struct Promoted {
    all: u32,
    each: Vec<u32>,
}

impl Promoted {
    fn of(&self, subresource: u32) -> u32 {
        self.each.get(subresource as usize).copied().unwrap_or(self.all)
    }

    /// The states of the subresources `sub` of a texture of `shape`, each made
    /// `to` of what it was.
    fn change(&mut self, shape: [u32; 3], sub: [u32; 6], to: impl Fn(u32) -> u32) {
        if covers(shape, sub) {
            self.all = to(self.all);
            self.each.iter_mut().for_each(|state| *state = to(*state));
        } else {
            if self.each.is_empty() {
                self.each = vec![self.all; shape.iter().product::<u32>() as usize];
            }
            for index in subresources(shape, sub) {
                self.each[index as usize] = to(self.each[index as usize]);
            }
        }
        if let Some(&first) = self.each.first()
            && self.each.iter().all(|&state| state == first)
        {
            self.all = first;
            self.each.clear();
        }
    }

    /// `t`, that leaves the common layout behind any access, names the state
    /// its subresources are in; where they are in several, each that is not in
    /// COMMON is taken back there by a barrier of its own in `ahead`.
    fn named_by(&self, shape: [u32; 3], t: &mut Texture, ahead: &mut Vec<Texture>) {
        let mut indices = subresources(shape, t.sub);
        let first = if self.each.is_empty() { self.all } else { indices.next().map_or(COMMON, |index| self.of(index)) };
        if self.each.is_empty() || indices.all(|index| self.of(index) == first) {
            t.access[0] = access_of(first);
            return;
        }
        for index in subresources(shape, t.sub).filter(|&index| self.of(index) != COMMON) {
            ahead.push(back_to_common(t.resource, [index, 0, 0, 0, 0, 0], self.of(index)));
        }
    }
}

/// The barrier that takes the subresources `sub`, promoted to `state`, back to
/// COMMON.
fn back_to_common(resource: *mut core::ffi::c_void, sub: [u32; 6], state: u32) -> Texture {
    Texture {
        sync: [SYNC_ALL, SYNC_ALL],
        access: [access_of(state), ACCESS_COMMON],
        layout: [LAYOUT_COMMON, LAYOUT_COMMON],
        resource,
        sub,
        flags: 0,
    }
}

/// `state`, promoted, with a use that needs the states `used`.
fn also(state: u32, used: u32) -> u32 {
    if (state | used) & COPY_DEST != 0 { COPY_DEST } else { state | used & (SHADER_RESOURCE | COPY_SOURCE) }
}

/// The access that names the promoted state `state` to [`promoted`].
fn access_of(state: u32) -> u32 {
    let of = |bits: u32, access: u32| if state & bits != 0 { access } else { 0 };
    of(COPY_DEST, ACCESS_COPY_DEST) | of(SHADER_RESOURCE, ACCESS_SHADER_RESOURCE) | of(COPY_SOURCE, ACCESS_COPY_SOURCE)
}

/// Whether D3D12 promotes `copy` at all: not a depth texture, and not one of
/// the layer's own, which are in the state they rest in.
fn promotes(copy: &HostTexture) -> bool {
    copy.rest().is_none() && copy.flags() & D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0 as u32 == 0
}

fn any_access_in_common(t: &Texture) -> bool {
    t.layout[0] == LAYOUT_COMMON && t.access[0] == ACCESS_COMMON
}

/// What one list has D3D12 promote a texture to in the common layout
/// (`crate::host` `Named`).
///
/// An entry may leave the common layout behind any access, which says nothing
/// of the state: it is then the list's own uses that do. A copy's write in the
/// common state is COPY_DEST until a barrier says otherwise, past the end of
/// the `ExecuteCommandLists` call as well, and COMMON is not right for it.
/// Reads last to the end of the call. What lists ahead of this one left is not
/// known while it is recorded, and is asked of the texture as it is submitted
/// ([`Left`]): a barrier ahead of the list then takes the texture back to
/// COMMON ([`Common::ahead`]).
///
/// Kept for each subresource. A shader's read counts for all of them, whatever
/// its view shows: a read state named for one still in COMMON is right as well
/// ([`promoted`]).
#[derive(Default)]
pub(crate) struct Common {
    /// By the uses since the last barrier of each.
    states: Promoted,
    /// An entry left the common layout behind any access.
    asked: bool,
    /// The list has an entry of it.
    entered: bool,
}

impl Common {
    /// The list uses the subresources `sub` of `copy` in a way that needs the
    /// states `needed`.
    pub(crate) fn used(&mut self, copy: &HostTexture, sub: [u32; 6], needed: u32) {
        if promotes(copy) {
            self.states.change(copy.shape(), sub, |state| also(state, needed));
        }
    }

    /// The list records the title's barrier `t` of `copy`. (A shader's read
    /// may be one of several of which the list notes the first, so that one
    /// is taken to go on.)
    pub(crate) fn entered(&mut self, copy: &HostTexture, t: &Texture) {
        self.entered = true;
        self.states.change(copy.shape(), t.sub, |state| state & SHADER_RESOURCE);
    }

    /// `t` is about to be recorded: where it leaves the common layout behind
    /// any access it names the promoted state, with what has to be recorded
    /// ahead of it in `ahead` ([`Promoted::named_by`]).
    pub(crate) fn left(&mut self, copy: &HostTexture, t: &mut Texture, ahead: &mut Vec<Texture>) {
        if any_access_in_common(t) {
            self.asked = true;
            self.states.named_by(copy.shape(), t, ahead);
        }
    }

    /// The barriers that take subresources of `copy` back to COMMON ahead of
    /// the list, in submission `number`, where lists ahead of it left them
    /// promoted: to a copy's write, if this list does anything but write them
    /// again; to reads in the same submission, if it leaves the common layout
    /// behind any access.
    pub(crate) fn ahead(&self, copy: &HostTexture, number: u64, barriers: &mut Vec<Texture>) {
        let shape = copy.shape();
        copy.left(|left| {
            left.read_until(number);
            if left.states.each.is_empty() && left.states.all == COMMON {
                return;
            }
            let mut taken = Vec::new();
            for (sub, layout) in copy.layouts() {
                if layout != LAYOUT_COMMON {
                    continue;
                }
                for index in subresources(shape, sub) {
                    let state = left.states.of(index);
                    let used = self.states.of(index);
                    let matters = match state {
                        COMMON => false,
                        COPY_DEST => self.entered || !matches!(used, COMMON | COPY_DEST),
                        _ => self.asked,
                    };
                    if matters {
                        taken.push((index, state));
                    }
                }
            }
            // One barrier for all of them, where they are all in one state.
            let all = taken.len() == shape.iter().product::<u32>() as usize && taken.iter().all(|t| t.1 == taken[0].1);
            for &(index, state) in if all { &taken[..1] } else { &taken[..] } {
                let sub = if all { WHOLE } else { [index, 0, 0, 0, 0, 0] };
                barriers.push(back_to_common(copy.texture.as_raw(), sub, state));
                left.states.change(shape, sub, |_| COMMON);
            }
        });
    }

    /// The list ran in submission `number`: what it leaves `copy` promoted to.
    pub(crate) fn submitted(&self, copy: &HostTexture, number: u64) {
        if self.states.each.is_empty() && self.states.all == COMMON {
            return;
        }
        copy.left(|left| {
            left.read_until(number);
            left.number = number;
            for index in 0..self.states.each.len() as u32 {
                let used = self.states.of(index);
                left.states.change(copy.shape(), [index, 0, 0, 0, 0, 0], |state| also(state, used));
            }
            if self.states.each.is_empty() {
                left.states.change(copy.shape(), WHOLE, |state| also(state, self.states.all));
            }
        });
    }
}

/// What the lists submitted so far left a texture promoted to in the common
/// layout, and the last submission that had one do so
/// (`crate::resource::HostTexture::left`).
#[derive(Default)]
pub(crate) struct Left {
    states: Promoted,
    number: u64,
}

impl Left {
    /// Reads were over with their submission, if that was not `number`.
    fn read_until(&mut self, number: u64) {
        if self.number != number {
            let written = |state: u32| if state == COPY_DEST { COPY_DEST } else { COMMON };
            self.states.change([1, 1, 1], WHOLE, written);
        }
    }

    /// Whether a subresource is promoted to a copy's write: the common layout
    /// holds no other use of it then.
    fn written(&self, shape: [u32; 3], sub: [u32; 6]) -> bool {
        subresources(shape, sub).any(|index| self.states.of(index) == COPY_DEST)
    }
}

/// Whether the common layout does not hold a use other than a copy's write of
/// the subresources `sub` of `copy` behind the lists submitted so far.
pub(super) fn written_in_common(copy: &HostTexture, sub: [u32; 6], layout: u32) -> bool {
    layout == LAYOUT_COMMON && copy.left(|left| left.written(copy.shape(), sub))
}

/// `t`, the first of a bracket of the layer's own around a use of `copy`
/// behind the lists submitted so far (`super::bracket`): it names what they
/// left the texture promoted to, with what has to be recorded ahead of it in
/// `ahead`, and the bracket's end leaves it in COMMON.
pub(super) fn bracketed(copy: &HostTexture, t: &mut Texture, ahead: &mut Vec<Texture>) {
    if any_access_in_common(t) {
        let shape = copy.shape();
        copy.left(|left| {
            left.states.named_by(shape, t, ahead);
            left.states.change(shape, t.sub, |_| COMMON);
        });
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
        ALL_SUBRESOURCES => [0..mips, 0..slices, 0..planes],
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
    SCRATCH.with_borrow_mut(|(ops, barriers)| {
        let _waits = plan(globals, textures, kind, pooled, ops);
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

/// Into `list`, the transition of `buffer`, one of the layer's own of which
/// every use is known, from the use `before` to the use `after`.
pub(crate) fn buffer(
    list: &crate::host::HostList,
    buffer: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) {
    list.noted_barrier();
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("transition (ours): a buffer from state {:#x} to {:#x}", before.0, after.0));
    #[cfg(any(test, feature = "diagnostics"))]
    {
        let mut counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
        counts.native += 1;
        counts.transitions += 1;
    }
    // SAFETY: an open list, which holds the buffer until it has run.
    unsafe { list.list.ResourceBarrier(&[crate::host::transition(buffer, before, after)]) };
}

/// What the legacy barriers so far were: what the safe form of a wait costs.
#[cfg(any(test, feature = "diagnostics"))]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Counts {
    /// `Barrier` calls translated, and the `ResourceBarrier` calls they made.
    pub(crate) calls: u64,
    pub(crate) native: u64,
    pub(crate) transitions: u64,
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
    /// Lists of the layer's own ahead of a title list, for what that one
    /// could not know as it was recorded (`crate::host` `undefined_list`).
    pub(crate) lists_ahead: u64,
}

/// One more of [`Counts::lists_ahead`].
#[cfg(any(test, feature = "diagnostics"))]
pub(crate) fn list_ahead() {
    COUNTS.lock().unwrap_or_else(|e| e.into_inner()).lists_ahead += 1;
}

#[cfg(any(test, feature = "diagnostics"))]
static COUNTS: std::sync::Mutex<Counts> = std::sync::Mutex::new(Counts {
    calls: 0,
    native: 0,
    transitions: 0,
    unordered: 0,
    unordered_textures: 0,
    stalls: 0,
    stalls_for_shader_reads: 0,
    aliases: 0,
    discards: 0,
    lists_ahead: 0,
});

#[cfg(any(test, feature = "diagnostics"))]
impl Counts {
    /// One call's `ops` ([`plan`]) and what its waits came to.
    fn add(&mut self, ops: &[Op], waits: Waits) {
        self.calls += 1;
        self.native += ops.split(|op| matches!(op, Op::Cut | Op::Discard { .. })).filter(|call| !call.is_empty()).count() as u64;
        self.stalls_for_shader_reads += u64::from(waits.stall && !waits.wide);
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
        // SAFETY: an open list; resources the caller of `record` holds.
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

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;
