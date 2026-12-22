use std::collections::HashMap;

use super::super::{
    ACCESS_INDIRECT_ARGUMENT, LAYOUT_COMMON, LAYOUT_COPY_DEST, LAYOUT_COPY_SOURCE, LAYOUT_DEPTH_STENCIL_READ,
    LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_DIRECT_GENERIC_READ, LAYOUT_DIRECT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ,
    LAYOUT_RENDER_TARGET, LAYOUT_RESOLVE_DEST, LAYOUT_RESOLVE_SOURCE, LAYOUT_SHADER_RESOURCE, LAYOUT_UNORDERED_ACCESS,
    SYNC_ALL, SYNC_COMPUTE_SHADING, SYNC_COPY, SYNC_EXECUTE_INDIRECT, Wait, WHOLE, subresource_in_range,
};
use super::*;

const TARGET_FLAG: u32 = 1;
const DEPTH_FLAG: u32 = 2;
const UNORDERED_FLAG: u32 = 4;
const DENY_FLAG: u32 = 8;

const PLAIN: Kind = Kind { flags: 0, shape: [1, 1, 1], samples: 1 };

fn of(flags: u32, shape: [u32; 3]) -> Kind {
    Kind { flags, shape, samples: 1 }
}

/// An entry on fake texture `resource` that waits for everything.
fn entry_of(resource: usize, layout: [u32; 2], sub: [u32; 6], flags: u32) -> Texture {
    Texture {
        sync: [SYNC_ALL, SYNC_ALL],
        access: [ACCESS_COMMON, ACCESS_COMMON],
        layout,
        resource: resource as *mut _,
        sub,
        flags,
    }
}

fn planned(globals: &[Global], textures: &[Texture], kind: Kind, pooled: bool) -> Vec<Op> {
    let mut out = vec![Op::Cut];
    plan(globals, textures, |_| kind, |_| pooled, &mut out);
    out
}

fn whole(resource: usize, before: u32, after: u32) -> Op {
    Op::Transition { resource, subresource: ALL_SUBRESOURCES, before, after }
}

/// D3D12's rules for legacy barriers, as its documentation and debug layer
/// have them, over fake resources: what [`plan`] makes of a call must break
/// none, with the state before each transition the one the resource is
/// really in.
struct Judge {
    kinds: HashMap<usize, (Kind, bool)>,
    states: HashMap<(usize, u32), u32>,
    /// The subresources that transitions of the `ResourceBarrier` call in
    /// the making name.
    call: Vec<(usize, u32)>,
    wrong: Vec<String>,
}

const WRITES: u32 = RENDER_TARGET | UNORDERED_ACCESS | DEPTH_WRITE | COPY_DEST | RESOLVE_DEST;

impl Judge {
    fn new() -> Self {
        Judge { kinds: HashMap::new(), states: HashMap::new(), call: Vec::new(), wrong: Vec::new() }
    }

    /// `resource` is made in `state`.
    fn made(&mut self, resource: usize, kind: Kind, pooled: bool, state: u32) {
        self.legal(resource, kind.flags, state);
        self.kinds.insert(resource, (kind, pooled));
        for index in 0..kind.shape.iter().product() {
            self.states.insert((resource, index), state);
        }
    }

    fn state_of(&self, resource: usize, index: u32) -> Option<u32> {
        self.states.get(&(resource, index)).copied()
    }

    /// A state is one write state, or read states alone, and one the
    /// resource's flags allow.
    fn legal(&mut self, resource: usize, flags: u32, state: u32) {
        let writes = state & WRITES;
        if writes != 0 && (writes.count_ones() > 1 || state != writes) {
            self.wrong.push(format!("{resource:#x}: state {state:#x} mixes a write with something else"));
        }
        if crate::host::legal_for(flags, state) != state {
            self.wrong.push(format!("{resource:#x}: state {state:#x} is not one its flags {flags:#x} allow"));
        }
    }

    fn op(&mut self, op: Op) {
        match op {
            Op::Cut => self.call.clear(),
            Op::Alias { after } => {
                if self.kinds.get(&after).is_none_or(|k| !k.1) {
                    self.wrong.push(format!("{after:#x}: an aliasing barrier on a texture that shares no memory"));
                }
            }
            Op::Unordered { resource: 0 } | Op::Stall => {}
            Op::Unordered { resource } => {
                let shape = self.kinds[&resource].0.shape;
                if (0..shape.iter().product()).all(|i| self.state_of(resource, i) != Some(UNORDERED_ACCESS)) {
                    self.wrong.push(format!("{resource:#x}: an unordered access barrier with none of it in that state"));
                }
            }
            Op::Discard { resource, first, count } => {
                self.call.clear();
                let kind = self.kinds[&resource].0;
                let total = kind.shape.iter().product();
                let range = if first == ALL_SUBRESOURCES { 0..total } else { first..first + count };
                let asked = if kind.depth() { DEPTH_WRITE } else { RENDER_TARGET };
                for index in range {
                    if self.state_of(resource, index) != Some(asked) {
                        self.wrong.push(format!("{resource:#x} {index}: discarded in {:?}", self.state_of(resource, index)));
                    }
                }
            }
            Op::Transition { resource, subresource, before, after } => {
                let kind = self.kinds[&resource].0;
                self.legal(resource, kind.flags, before);
                self.legal(resource, kind.flags, after);
                if before == after {
                    self.wrong.push(format!("{resource:#x}: a transition from {before:#x} to itself"));
                }
                let total = kind.shape.iter().product();
                let range = if subresource == ALL_SUBRESOURCES { 0..total } else { subresource..subresource + 1 };
                for index in range {
                    let Some(real) = self.state_of(resource, index) else {
                        self.wrong.push(format!("{resource:#x}: no subresource {index}"));
                        continue;
                    };
                    // The common state may be left as any state D3D12
                    // promotes a texture to.
                    let promoted = real == COMMON && before & !(SHADER_RESOURCE | COPY_SOURCE | COPY_DEST) == 0;
                    if real != before && !promoted {
                        self.wrong.push(format!("{resource:#x} {index}: left as {before:#x} and is in {real:#x}"));
                    }
                    if self.call.contains(&(resource, index)) {
                        self.wrong.push(format!("{resource:#x} {index}: named twice in one ResourceBarrier call"));
                    }
                    self.call.push((resource, index));
                    self.states.insert((resource, index), after);
                }
            }
        }
    }

    fn ops(&mut self, ops: &[Op]) {
        self.call.clear();
        ops.iter().for_each(|&op| self.op(op));
        self.call.clear();
    }

    #[track_caller]
    fn content(&self, what: impl std::fmt::Debug) {
        assert!(self.wrong.is_empty(), "{what:?}: {:#?}", self.wrong);
    }
}

/// The states of the layouts, by what the texture is.
#[test]
fn a_layout_is_every_state_it_holds() {
    let target = of(TARGET_FLAG | UNORDERED_FLAG, [1, 1, 1]);
    let depth = of(DEPTH_FLAG, [1, 1, 1]);
    for (layout, expected) in [
        (LAYOUT_COMMON, 0),
        (LAYOUT_GENERIC_READ, 0x8c0),
        (LAYOUT_DIRECT_GENERIC_READ, 0x8c0),
        (LAYOUT_RENDER_TARGET, 0x4),
        (LAYOUT_UNORDERED_ACCESS, 0x8),
        (LAYOUT_DIRECT_UNORDERED_ACCESS, 0x8),
        (LAYOUT_SHADER_RESOURCE, 0xc0),
        (LAYOUT_COPY_SOURCE, 0x800),
        (LAYOUT_COPY_DEST, 0x400),
        (LAYOUT_RESOLVE_SOURCE, 0x2000),
        (LAYOUT_RESOLVE_DEST, 0x1000),
        (LAYOUT_UNDEFINED, 0x4),
    ] {
        assert_eq!(state(layout, &target), expected, "layout {layout}");
    }
    assert_eq!(state(LAYOUT_DEPTH_STENCIL_WRITE, &depth), 0x10);
    assert_eq!(state(LAYOUT_DEPTH_STENCIL_READ, &depth), 0x20);
    // Sampled while it is tested against.
    assert_eq!(state(LAYOUT_GENERIC_READ, &depth), 0x8e0);
    assert_eq!(state(LAYOUT_UNDEFINED, &depth), 0x10);
    assert_eq!(state(LAYOUT_UNDEFINED, &PLAIN), 0);
    assert_eq!(state(LAYOUT_UNDEFINED, &of(UNORDERED_FLAG, [1, 1, 1])), 0);
    // A depth texture no shader reads, and one of several samples.
    assert_eq!(state(LAYOUT_GENERIC_READ, &of(DEPTH_FLAG | DENY_FLAG, [1, 1, 1])), 0x820);
    assert_eq!(state(LAYOUT_GENERIC_READ, &Kind { samples: 4, ..target }), 0x28c0);
    // The one it is made in is the one its first barrier leaves.
    assert_eq!(made_in(LAYOUT_UNDEFINED, DEPTH_FLAG, 1).0, 0x10);
    assert_eq!(made_in(LAYOUT_GENERIC_READ, TARGET_FLAG, 4).0, 0x28c0);
}

/// No layout's state mixes a read with a write, for any flags.
#[test]
fn no_state_mixes_reads_and_writes() {
    for flags in 0..16 {
        for samples in [1, 4] {
            for layout in (0..32).chain([LAYOUT_UNDEFINED]) {
                let kind = Kind { flags, shape: [1, 1, 1], samples };
                let state = state(layout, &kind);
                let mut judge = Judge::new();
                judge.legal(1, flags, state);
                judge.content((layout, kind));
            }
        }
    }
}

/// The layer's own reads and copies of a texture go by its state: what
/// `holds` says needs no barrier is in the state.
#[test]
fn a_layout_that_holds_an_access_has_its_state() {
    for (access, needed) in
        [(ACCESS_SHADER_RESOURCE, SHADER_RESOURCE), (ACCESS_COPY_SOURCE, COPY_SOURCE), (ACCESS_COPY_DEST, COPY_DEST)]
    {
        for layout in (0..32).chain([LAYOUT_UNDEFINED]) {
            let state = state(layout, &of(TARGET_FLAG, [1, 1, 1]));
            assert_eq!(holds(layout, access), state & needed == needed && layout != 11 && layout < 24, "{layout} {access:#x}");
        }
    }
}

/// Every range a barrier can name, as the subresources the layer's own
/// record of the layouts takes it for.
#[test]
fn a_range_is_the_subresources_the_tracker_takes_it_for() {
    let counts = [1, 2, 3, u32::MAX];
    for shape in [[1, 1, 1], [4, 1, 1], [4, 3, 1], [1, 6, 1], [3, 2, 2], [1, 1, 2]] {
        let total: u32 = shape.iter().product();
        let mut ranges = vec![WHOLE];
        ranges.extend((0..total + 2).map(|i| [i, 0, 0, 0, 0, 0]));
        for mip in 0..4 {
            for slice in 0..4 {
                for plane in 0..2 {
                    for m in counts {
                        for s in counts {
                            ranges.extend(counts.map(|p| [mip, m, slice, s, plane, p]));
                        }
                    }
                }
            }
        }
        for sub in ranges {
            let expected: Vec<u32> = (0..total).filter(|&i| subresource_in_range(shape, sub, i)).collect();
            assert_eq!(subresources(shape, sub).collect::<Vec<_>>(), expected, "{shape:?} {sub:?}");
            assert_eq!(covers(shape, sub), expected.len() == total as usize, "{shape:?} {sub:?}");
        }
    }
}

/// One whole texture is one transition; a part is one for each subresource,
/// the stencil plane's behind the depth plane's.
#[test]
fn a_whole_texture_is_one_transition() {
    let kind = of(DEPTH_FLAG, [2, 1, 2]);
    let layout = [LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_DEPTH_STENCIL_READ];
    assert_eq!(planned(&[], &[entry_of(1, layout, WHOLE, 0)], kind, false), [whole(1, 0x10, 0x20)]);
    assert_eq!(planned(&[], &[entry_of(1, layout, [0, 2, 0, 1, 0, 2], 0)], kind, false), [whole(1, 0x10, 0x20)]);
    let one = |subresource| Op::Transition { resource: 1, subresource, before: 0x10, after: 0x20 };
    assert_eq!(planned(&[], &[entry_of(1, layout, [0, 2, 0, 1, 1, 1], 0)], kind, false), [one(2), one(3)]);
}

/// Layouts of one state: a barrier only behind shader writes, one a call.
#[test]
fn only_shader_writes_wait_in_one_state() {
    let kind = of(TARGET_FLAG | UNORDERED_FLAG, [2, 1, 1]);
    for layout in [LAYOUT_RENDER_TARGET, LAYOUT_COPY_DEST, LAYOUT_GENERIC_READ, LAYOUT_COMMON] {
        assert_eq!(planned(&[], &[entry_of(1, [layout; 2], WHOLE, 0)], kind, false), []);
    }
    let again = entry_of(1, [LAYOUT_UNORDERED_ACCESS, LAYOUT_DIRECT_UNORDERED_ACCESS], [0, 0, 0, 0, 0, 0], 0);
    let other = Texture { sub: [1, 0, 0, 0, 0, 0], ..again };
    assert_eq!(planned(&[], &[again, other], kind, false), [Op::Unordered { resource: 1 }]);
    assert_eq!(planned(&[], &[Texture { sync: [SYNC_NONE, SYNC_ALL], ..again }], kind, false), []);
}

/// What a copy wrote in the common state is in COPY_DEST until a barrier
/// says otherwise, and what was read there is in the state it was read in.
#[test]
fn the_common_state_is_left_as_what_was_done_in_it() {
    let from = |access, after| Texture { access: [access, ACCESS_COMMON], ..entry_of(1, [LAYOUT_COMMON, after], WHOLE, 0) };
    let kind = of(UNORDERED_FLAG, [1, 1, 1]);
    assert_eq!(planned(&[], &[from(ACCESS_COPY_DEST, LAYOUT_GENERIC_READ)], kind, false), [whole(1, 0x400, 0x8c0)]);
    assert_eq!(planned(&[], &[from(ACCESS_COPY_DEST, LAYOUT_COMMON)], kind, false), [whole(1, 0x400, 0)]);
    assert_eq!(planned(&[], &[from(ACCESS_COMMON, LAYOUT_GENERIC_READ)], kind, false), [whole(1, 0, 0x8c0)]);
    assert_eq!(planned(&[], &[from(ACCESS_SHADER_RESOURCE, LAYOUT_COPY_DEST)], kind, false), [whole(1, 0xc0, 0x400)]);
    assert_eq!(planned(&[], &[from(ACCESS_COPY_SOURCE, LAYOUT_COPY_DEST)], kind, false), [whole(1, 0x800, 0x400)]);
    let both = ACCESS_COPY_SOURCE | ACCESS_SHADER_RESOURCE;
    assert_eq!(planned(&[], &[from(both, LAYOUT_COPY_DEST)], kind, false), [whole(1, 0x8c0, 0x400)]);
    // Read, and to be written there: it waits. To be read again: nothing.
    assert_eq!(planned(&[], &[from(ACCESS_SHADER_RESOURCE, LAYOUT_COMMON)], kind, false), [whole(1, 0xc0, 0)]);
    let read = Texture { access: [ACCESS_SHADER_RESOURCE, both], ..from(ACCESS_COMMON, LAYOUT_COMMON) };
    assert_eq!(planned(&[], &[read], kind, false), []);
    // Nothing said of what was done (0: no access of a legacy list's).
    assert_eq!(planned(&[], &[from(ACCESS_NO_ACCESS, LAYOUT_COPY_DEST)], kind, false), [whole(1, 0, 0x400)]);
    // A depth texture is never promoted.
    let depth = of(DEPTH_FLAG, [1, 1, 1]);
    assert_eq!(planned(&[], &[from(ACCESS_SHADER_RESOURCE, LAYOUT_DEPTH_STENCIL_WRITE)], depth, false), [whole(1, 0, 0x10)]);
}

/// A step of the title's on a texture of two mips it keeps in the common
/// layout: a copy's write or read of one of them, a read of the first through
/// a shader's view, or an entry behind any access.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Writes(u32),
    Reads(u32),
    Shows,
    /// To another layout and back, all of it or one mip.
    Leaves(Option<u32>),
    /// From the common layout to itself.
    Waits,
}

/// Every run of four such steps, over the lists and submissions they may fall
/// in, recorded before any is submitted: each barrier names the state D3D12
/// has the subresource in, and each use finds it in one it may be made in.
#[test]
fn a_texture_left_behind_any_access_is_left_from_the_state_it_is_in() {
    use Step::*;
    const STEPS: [Step; 7] = [Writes(0), Writes(1), Reads(1), Shows, Leaves(Some(0)), Leaves(None), Waits];
    let mut judged = 0;
    for run in 0..STEPS.len().pow(4) * 27 {
        let steps: Vec<Step> = (0..4).map(|i| STEPS[run / 27 / STEPS.len().pow(i) % STEPS.len()]).collect();
        // What comes between two steps: nothing, a new list, a new submission.
        let mut submissions = vec![vec![vec![steps[0]]]];
        for (i, &step) in (0..3).zip(&steps[1..]) {
            match run / 3usize.pow(i) % 3 {
                0 => {}
                1 => submissions.last_mut().unwrap().push(Vec::new()),
                _ => submissions.push(vec![Vec::new()]),
            }
            submissions.last_mut().unwrap().last_mut().unwrap().push(step);
        }
        // What the title may do: a write of a mip and what else it does with
        // that mip in one submission have a barrier of it between them.
        let allowed = submissions.iter().all(|lists| {
            (0..2).all(|mip| {
                let of_it: Vec<Step> = lists.concat().into_iter().filter(|step| touches(*step, mip)).collect();
                let of_a_scope = |scope: &[Step]| !scope.contains(&Writes(mip)) || scope.iter().all(|&s| s == Writes(mip));
                of_it.split(|step| matches!(step, Leaves(_) | Waits)).all(of_a_scope)
            })
        });
        if allowed {
            judged += 1;
            if let Err(wrong) = common_layout_judged(&submissions) {
                panic!("{submissions:?}: {wrong}");
            }
        }
    }
    assert!(judged > 10_000, "{judged}");
}

fn touches(step: Step, mip: u32) -> bool {
    match step {
        Step::Writes(at) | Step::Reads(at) => at == mip,
        Step::Shows => mip == 0,
        Step::Leaves(at) => at.is_none_or(|at| at == mip),
        Step::Waits => true,
    }
}

fn common_layout_judged(submissions: &[Vec<Vec<Step>>]) -> Result<(), String> {
    enum Done {
        Uses(u32, u32),
        Records(Vec<Op>),
    }
    const SHAPE: [u32; 3] = [2, 1, 1];
    let kind = of(0, SHAPE);
    let copy = crate::resource::copyback_tests::host_texture_of(SHAPE);
    let one = |mip: u32| [mip, 0, 0, 0, 0, 0];
    // Recorded, all of them, before any is submitted.
    let recorded: Vec<Vec<(Common, Vec<Done>)>> = submissions
        .iter()
        .map(|lists| {
            let list = |steps: &Vec<Step>| {
                let mut common = Common::default();
                let mut out = Vec::new();
                for step in steps {
                    let away = [[LAYOUT_COMMON, LAYOUT_SHADER_RESOURCE], [LAYOUT_SHADER_RESOURCE, LAYOUT_COMMON]];
                    let (sub, layouts) = match *step {
                        Step::Writes(mip) => {
                            common.used(&copy, one(mip), COPY_DEST);
                            out.push(Done::Uses(mip, COPY_DEST));
                            continue;
                        }
                        Step::Reads(mip) => {
                            common.used(&copy, one(mip), COPY_SOURCE);
                            out.push(Done::Uses(mip, COPY_SOURCE));
                            continue;
                        }
                        Step::Shows => {
                            common.used(&copy, WHOLE, SHADER_RESOURCE);
                            out.push(Done::Uses(0, SHADER_RESOURCE));
                            continue;
                        }
                        Step::Leaves(mip) => (mip.map_or(WHOLE, one), &away[..]),
                        Step::Waits => (WHOLE, &[[LAYOUT_COMMON; 2]][..]),
                    };
                    for &layout in layouts {
                        let mut t = Texture { resource: copy.texture.as_raw(), ..entry_of(0, layout, sub, 0) };
                        let mut ahead = Vec::new();
                        common.left(&copy, &mut t, &mut ahead);
                        common.entered(&copy, &t);
                        out.push(Done::Records(planned(&[], &ahead, kind, false)));
                        out.push(Done::Records(planned(&[], &[t], kind, false)));
                    }
                }
                (common, out)
            };
            lists.iter().map(list).collect()
        })
        .collect();
    let now = std::cell::Cell::new([COMMON; 2]);
    let reads = |state: u32| state & !(SHADER_RESOURCE | COPY_SOURCE) == 0;
    let change = |mip: u32, to: u32| {
        let mut states = now.get();
        let was = std::mem::replace(&mut states[mip as usize], to);
        now.set(states);
        was
    };
    let run = |done: &Done| match done {
        Done::Uses(mip, state) => {
            let was = now.get()[*mip as usize];
            if was != COMMON && was != *state && !(reads(was) && reads(*state)) {
                return Err(format!("mip {mip} used as {state:#x} in {was:#x}"));
            }
            change(*mip, was | state);
            Ok(())
        }
        Done::Records(ops) => ops.iter().try_for_each(|op| {
            let Op::Transition { before, after, subresource, .. } = *op else { return Ok(()) };
            (0..2).filter(|&mip| matches!(subresource, ALL_SUBRESOURCES) || subresource == mip).try_for_each(|mip| {
                let was = change(mip, after);
                // (Of the read states more may be named than it is in: a
                // shader's view is taken to show every subresource.)
                let right = was == before || was == COMMON || (reads(was) && reads(before) && was & !before == 0);
                right.then_some(()).ok_or_else(|| format!("mip {mip} left as {before:#x}, in {was:#x}"))
            })
        }),
    };
    for (number, lists) in (1..).zip(&recorded) {
        for (common, steps) in lists {
            let mut ahead = Vec::new();
            common.ahead(&copy, number, &mut ahead);
            run(&Done::Records(planned(&[], &ahead, kind, false)))?;
            steps.iter().try_for_each(run)?;
            common.submitted(&copy, number);
        }
        // Reads are over with the call, a copy's write is not.
        now.set(now.get().map(|state| if reads(state) { COMMON } else { state }));
    }
    Ok(())
}

/// One texture gives memory up and another takes it over in one call,
/// whichever the title names first.
#[test]
fn memory_changes_hands_after_it_was_given_up() {
    let kind = of(TARGET_FLAG, [1, 1, 1]);
    let gives = entry_of(1, [LAYOUT_SHADER_RESOURCE, LAYOUT_UNDEFINED], WHOLE, 0);
    let takes = entry_of(2, [LAYOUT_UNDEFINED, LAYOUT_COPY_DEST], WHOLE, 1);
    let order = [
        whole(1, 0xc0, 0x4),
        Op::Cut,
        Op::Alias { after: 2 },
        Op::Cut,
        Op::Discard { resource: 2, first: ALL_SUBRESOURCES, count: 0 },
        whole(2, 0x4, 0x400),
    ];
    assert_eq!(planned(&[], &[gives, takes], kind, true), order);
    assert_eq!(planned(&[], &[takes, gives], kind, true), order);
    // Without the flag as well: what the card keeps beside a target's
    // texels is another texture's texels by now.
    assert_eq!(planned(&[], &[gives, Texture { flags: 0, ..takes }], kind, true), order);
    // With memory of its own: nothing to hand over, and no discard but the
    // title's.
    let own = [Op::Discard { resource: 2, first: ALL_SUBRESOURCES, count: 0 }, whole(2, 0x4, 0x400)];
    assert_eq!(planned(&[], &[takes], kind, false), own);
    assert_eq!(planned(&[], &[Texture { flags: 0, ..takes }], kind, false), [whole(2, 0x4, 0x400)]);
    // No target: D3D12 takes no discard of it, and it keeps nothing there.
    assert_eq!(planned(&[], &[takes], of(UNORDERED_FLAG, [1, 1, 1]), true), [
        Op::Alias { after: 2 },
        Op::Cut,
        whole(2, 0, 0x400)
    ]);
}

/// The discard of a part of a target names the runs of its subresources.
#[test]
fn a_part_is_discarded_in_runs() {
    let kind = of(TARGET_FLAG, [4, 3, 1]);
    let part = entry_of(1, [LAYOUT_UNDEFINED, LAYOUT_RENDER_TARGET], [1, 2, 1, 2, 0, 1], 1);
    assert_eq!(planned(&[], &[part], kind, false), [
        Op::Discard { resource: 1, first: 5, count: 2 },
        Op::Discard { resource: 1, first: 9, count: 2 }
    ]);
}

/// The texture barriers after the one that takes a texture into use stay
/// behind it, each in a call of its own.
#[test]
fn a_subresource_named_twice_starts_another_call() {
    let kind = of(TARGET_FLAG, [1, 1, 1]);
    let chain = [
        entry_of(1, [LAYOUT_SHADER_RESOURCE, LAYOUT_COPY_SOURCE], WHOLE, 0),
        entry_of(1, [LAYOUT_COPY_SOURCE, LAYOUT_RENDER_TARGET], [0, 0, 0, 0, 0, 0], 0),
    ];
    assert_eq!(planned(&[], &chain, kind, false), [whole(1, 0xc0, 0x800), Op::Cut, whole(1, 0x800, 0x4)]);
}

fn global(sync: [u32; 2], access: [u32; 2]) -> Global {
    Global { sync, access }
}

/// The waits that name no resource: what each records.
#[test]
fn a_wait_with_a_write_stalls_unless_shaders_wait_for_shaders_alone() {
    let any = Op::Unordered { resource: 0 };
    let of_waits = |g: Global| planned(&[g], &[], PLAIN, false);
    // Shader writes behind shader writes: the barrier D3D12 has for it.
    assert_eq!(of_waits(super::super::EXPOSURE_WAIT), [any]);
    // Shader writes, then a shader's resource read: that barrier says
    // unordered access on both sides, so not it alone.
    let read = global([SYNC_COMPUTE_SHADING; 2], [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE]);
    assert_eq!(of_waits(read), [Op::Stall, any]);
    // Shader writes, then a draw's reads, or indirect arguments.
    let draw = global([SYNC_COMPUTE_SHADING, 0x2], [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE | 0x2]);
    assert_eq!(of_waits(draw), [Op::Stall, any]);
    let arguments = global([SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT], [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT]);
    assert_eq!(of_waits(arguments), [Op::Stall, any]);
    // Everything before everything.
    assert_eq!(of_waits(super::super::FULL), [Op::Stall, any]);
    // However many waits a call holds, it stalls once.
    assert_eq!(planned(&[super::super::FULL, arguments, read], &[], PLAIN, false), [Op::Stall, any]);
    // Copies' writes, then a view's reads.
    let copied = global([SYNC_COPY, 0x1000], [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE]);
    assert_eq!(of_waits(copied), [Op::Stall]);
    // Copies behind copies, and reads behind reads: nothing.
    assert_eq!(of_waits(global([SYNC_ALL; 2], [ACCESS_SHADER_RESOURCE, ACCESS_INDIRECT_ARGUMENT])), []);
    // A read that a write follows waits as well.
    let read_first = global([0x1000, SYNC_COMPUTE_SHADING], [ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS]);
    assert_eq!(of_waits(read_first), [Op::Stall, any]);
    let target = global([SYNC_ALL; 2], [ACCESS_RENDER_TARGET, ACCESS_SHADER_RESOURCE]);
    assert_eq!(of_waits(target), [Op::Stall]);
    // Ahead of the textures' barriers of the same call, and in one call.
    let read_after = entry_of(1, [LAYOUT_COPY_DEST, LAYOUT_SHADER_RESOURCE], WHOLE, 0);
    assert_eq!(planned(&[read], &[read_after], PLAIN, false), [Op::Stall, any, whole(1, 0x400, 0xc0)]);
}

/// Each wait of the layer's own: what follows a write by anything but the
/// same kind of access stalls.
#[test]
fn the_layers_own_waits_stall() {
    let of_wait = |wait: Wait| planned(&[wait.global()], &[], PLAIN, false);
    let any = Op::Unordered { resource: 0 };
    for wait in [Wait::ClampAfter, Wait::WindowCull, Wait::CopyBefore] {
        assert_eq!(of_wait(wait), [Op::Stall, any]);
    }
    assert!(of_wait(Wait::CopyAfter).contains(&Op::Stall));
    // Legacy copies run one after the other by themselves.
    assert_eq!(of_wait(Wait::CopyBetween), []);
    // Ray-tracing structures: such a card has none.
    assert_eq!(of_wait(Wait::StructureCopyBefore), []);
}

/// Of every pair of accesses a wait can name, the ones that record less
/// than a stall: a write is on neither side, or shaders' unordered access or
/// copies' accesses are on both.
#[test]
fn no_wait_with_a_write_gets_less_than_the_stall() {
    let writes = [ACCESS_UNORDERED_ACCESS, ACCESS_COPY_DEST, ACCESS_RENDER_TARGET, ACCESS_DEPTH_STENCIL_WRITE, ACCESS_COMMON];
    let reads = [0x1, 0x2, 0x4, 0x40, ACCESS_SHADER_RESOURCE, ACCESS_INDIRECT_ARGUMENT, ACCESS_COPY_SOURCE];
    let all: Vec<u32> = writes.into_iter().chain(reads).collect();
    for &before in &all {
        for &after in &all {
            let ops = planned(&[global([SYNC_ALL; 2], [before, after])], &[], PLAIN, false);
            let copies = [before, after].iter().all(|a| [ACCESS_COPY_DEST, ACCESS_COPY_SOURCE].contains(a));
            let shaders = [before, after] == [ACCESS_UNORDERED_ACCESS; 2];
            let written = writes.contains(&before) || writes.contains(&after);
            assert_eq!(ops.contains(&Op::Stall), written && !copies && !shaders, "{before:#x} {after:#x}");
            assert_eq!(ops.is_empty(), !written || copies, "{before:#x} {after:#x}");
        }
    }
}

/// The counts of what was recorded.
#[test]
fn the_counts_tell_the_stalls_apart() {
    let read = global([SYNC_COMPUTE_SHADING; 2], [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE]);
    let mut counts = Counts::default();
    let mut ops = Vec::new();
    let kind = of(TARGET_FLAG, [1, 1, 1]);
    let takes = entry_of(2, [LAYOUT_UNDEFINED, LAYOUT_COPY_DEST], WHOLE, 1);
    for (globals, textures) in
        [(&[read][..], &[][..]), (&[read, super::super::FULL], &[takes]), (&[super::super::EXPOSURE_WAIT], &[])]
    {
        let waits = plan(globals, textures, |_| kind, |_| true, &mut ops);
        counts.add(&ops, waits);
    }
    assert_eq!(counts, Counts {
        calls: 3,
        // (The second: its waits, the aliasing barrier, and behind the
        // discard the transition.)
        native: 1 + 3 + 1,
        transitions: 1,
        unordered: 3,
        unordered_textures: 0,
        stalls: 2,
        stalls_for_shader_reads: 1,
        aliases: 1,
        discards: 1,
        lists_ahead: 0,
    });
}

/// A small generator of repeatable numbers.
struct Numbers(u64);
impl Numbers {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
}

/// Random calls of a title that keeps the enhanced rules (each entry leaves
/// the layout its subresources are in, or none at all where the layer put
/// them back first) break no legacy rule, over textures of every kind,
/// parts, chains in one call and members of a pool.
#[test]
fn no_call_of_a_title_breaks_a_legacy_rule() {
    const LAYOUTS: [(u32, u32); 12] = [
        (LAYOUT_COMMON, 0),
        (LAYOUT_GENERIC_READ, 0),
        (LAYOUT_DIRECT_GENERIC_READ, 0),
        (LAYOUT_COPY_SOURCE, 0),
        (LAYOUT_COPY_DEST, 0),
        (LAYOUT_SHADER_RESOURCE, 0),
        (LAYOUT_RENDER_TARGET, TARGET_FLAG),
        (LAYOUT_UNORDERED_ACCESS, UNORDERED_FLAG),
        (LAYOUT_DIRECT_UNORDERED_ACCESS, UNORDERED_FLAG),
        (LAYOUT_DEPTH_STENCIL_WRITE, DEPTH_FLAG),
        (LAYOUT_DEPTH_STENCIL_READ, DEPTH_FLAG),
        (LAYOUT_UNDEFINED, 0),
    ];
    let kinds = [
        of(0, [5, 1, 1]),
        of(TARGET_FLAG, [1, 1, 1]),
        of(TARGET_FLAG | UNORDERED_FLAG, [4, 6, 1]),
        of(UNORDERED_FLAG, [3, 2, 1]),
        of(DEPTH_FLAG, [2, 2, 2]),
        of(DEPTH_FLAG | DENY_FLAG, [1, 1, 1]),
        Kind { flags: TARGET_FLAG, shape: [1, 1, 1], samples: 4 },
    ];
    let mut numbers = Numbers(0x9e37_79b9_7f4a_7c15);
    let (mut transitions, mut discards, mut aliases) = (0, 0, 0);
    for round in 0..400 {
        let mut judge = Judge::new();
        // The textures and the layout of each subresource, as the layer
        // keeps them.
        let textures: Vec<(usize, Kind, bool)> =
            (0..6).map(|i| (i + 1, kinds[numbers.below(kinds.len())], numbers.below(3) == 0)).collect();
        let mut layouts: HashMap<(usize, u32), u32> = HashMap::new();
        for &(resource, kind, pooled) in &textures {
            let first = if pooled { LAYOUT_UNDEFINED } else { LAYOUT_COMMON };
            judge.made(resource, kind, pooled, state(first, &kind));
            layouts.extend((0..kind.shape.iter().product()).map(|i| ((resource, i), first)));
        }
        let kind = |r: usize| textures[r - 1].1;
        let pooled = |r: usize| textures[r - 1].2;
        for _ in 0..12 {
            let mut entries: Vec<Texture> = Vec::new();
            let mut ahead: Vec<Texture> = Vec::new();
            for _ in 0..1 + numbers.below(6) {
                let (resource, k, _) = textures[numbers.below(textures.len())];
                let [mips, slices, planes] = k.shape.map(|n| n as usize);
                let sub = match numbers.below(3) {
                    0 => WHOLE,
                    1 => [numbers.below(mips * slices * planes) as u32, 0, 0, 0, 0, 0],
                    _ => {
                        let (m, s, p) = (numbers.below(mips), numbers.below(slices), numbers.below(planes));
                        let some = |n: &mut Numbers, left: usize| (1 + n.below(left)) as u32;
                        let counts = (some(&mut numbers, mips - m), some(&mut numbers, slices - s), some(&mut numbers, planes - p));
                        [m as u32, counts.0, s as u32, counts.1, p as u32, counts.2]
                    }
                };
                let named: Vec<u32> =
                    (0..(mips * slices * planes) as u32).filter(|&i| subresource_in_range(k.shape, sub, i)).collect();
                let left = layouts[&(resource, named[0])];
                if named.iter().any(|&i| layouts[&(resource, i)] != left) {
                    continue; // no title entry can name these together
                }
                let (to, needs) = LAYOUTS[numbers.below(LAYOUTS.len())];
                if k.flags & needs != needs {
                    continue;
                }
                // Now and then out of no layout, whatever it is in: the
                // layer puts it there ahead of the call (`leave_undefined`).
                let first_in_call = entries.iter().all(|e| e.resource as usize != resource);
                let mut from = left;
                if numbers.below(4) == 0 && left != LAYOUT_UNDEFINED && to != LAYOUT_UNDEFINED && first_in_call {
                    ahead.push(entry_of(resource, [left, LAYOUT_UNDEFINED], sub, 0));
                    from = LAYOUT_UNDEFINED;
                }
                let discard = u32::from(from == LAYOUT_UNDEFINED && numbers.below(2) == 0);
                entries.push(entry_of(resource, [from, to], sub, discard));
                layouts.extend(named.iter().map(|&i| ((resource, i), to)));
            }
            let globals = [super::super::FULL, super::super::EXPOSURE_WAIT, Wait::ClampAfter.global()];
            let globals = &globals[..numbers.below(4)];
            let mut ops = Vec::new();
            for (globals, call) in [(&[][..], &ahead), (globals, &entries)] {
                plan(globals, call, kind, pooled, &mut ops);
                judge.ops(&ops);
                judge.content((round, call.iter().map(|t| (t.resource, t.layout, t.sub, t.flags)).collect::<Vec<_>>(), &ops));
                transitions += ops.iter().filter(|op| matches!(op, Op::Transition { .. })).count();
                discards += ops.iter().filter(|op| matches!(op, Op::Discard { .. })).count();
                aliases += ops.iter().filter(|op| matches!(op, Op::Alias { .. })).count();
            }
            // And every subresource is where the layout says.
            for (&(resource, index), &layout) in &layouts {
                assert_eq!(judge.state_of(resource, index), Some(state(layout, &kind(resource))), "{round}: {resource} {index}");
            }
        }
    }
    assert!(transitions > 10_000 && discards > 500 && aliases > 200, "{transitions} {discards} {aliases}: too few tried");
}

/// The judge finds what is wrong: a wrong state before, a mixed state, a
/// subresource named twice, a discard in another state.
#[test]
fn the_judge_knows_a_wrong_barrier() {
    let kind = of(TARGET_FLAG, [1, 1, 1]);
    for wrong in [
        &[whole(1, 0x4, 0xc0)][..],
        &[whole(1, 0xc0, 0x44)],
        &[whole(1, 0xc0, 0x4), whole(1, 0x4, 0xc0)],
        &[whole(1, 0xc0, 0x8)],
        &[whole(1, 0xc0, 0xc0)],
        &[Op::Discard { resource: 1, first: ALL_SUBRESOURCES, count: 0 }],
        &[Op::Alias { after: 1 }],
        &[Op::Unordered { resource: 1 }],
    ] {
        let mut judge = Judge::new();
        judge.made(1, kind, false, 0xc0);
        judge.ops(wrong);
        assert!(!judge.wrong.is_empty(), "{wrong:?}");
    }
}

/// A command list that keeps what is recorded through [`super::super::record`]
/// and no more: any other call ends the test.
mod fake {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::mem::offset_of;

    use super::*;

    const SLOTS: usize = size_of::<ID3D12GraphicsCommandList7_Vtbl>() / size_of::<*const ()>();

    #[repr(C)]
    pub(super) struct List {
        table: *const [*const (); SLOTS],
        /// Each `Barrier` call: its groups' type, count and records' address.
        pub(super) calls: RefCell<Vec<Vec<(i32, u32, usize)>>>,
    }

    unsafe extern "system" fn barrier(this: *mut c_void, count: u32, groups: *const D3D12_BARRIER_GROUP) {
        // SAFETY: `with`'s list and the caller's groups.
        let (list, groups) = unsafe { (&*this.cast::<List>(), std::slice::from_raw_parts(groups, count as usize)) };
        // SAFETY: the union's members are all one pointer.
        let of = |g: &D3D12_BARRIER_GROUP| (g.Type.0, g.NumBarriers, unsafe { g.Anonymous.pGlobalBarriers } as usize);
        list.calls.borrow_mut().push(groups.iter().map(of).collect());
    }

    extern "system" fn unexpected() {
        eprintln!("a call the recorder does not make");
        std::process::abort();
    }

    struct Table([*const (); SLOTS]);
    // SAFETY: pointers to functions.
    unsafe impl Sync for Table {}
    static TABLE: Table = Table({
        let mut t = [unexpected as *const (); SLOTS];
        t[offset_of!(ID3D12GraphicsCommandList7_Vtbl, Barrier) / size_of::<*const ()>()] = barrier as *const ();
        t
    });

    /// What `record` calls on the list it is given.
    pub(super) fn with(record: impl FnOnce(&ID3D12GraphicsCommandList7)) -> Vec<Vec<(i32, u32, usize)>> {
        let list = List { table: &raw const TABLE.0, calls: RefCell::default() };
        // SAFETY: an object that begins with its table, and outlives the
        // borrow, which never releases it.
        let borrowed = std::mem::ManuallyDrop::new(unsafe { ID3D12GraphicsCommandList7::from_raw((&raw const list).cast_mut().cast()) });
        record(&borrowed);
        list.calls.into_inner()
    }
}

/// With enhanced barriers a call is what it was before this module: one
/// `Barrier` call, the global barriers' group before the textures', of the
/// very records given, and no other call of the list's.
#[test]
fn an_enhanced_card_gets_one_barrier_call_of_the_same_records() {
    assert!(!on(), "the mode is off unless a device without enhanced barriers turned it on");
    let globals = [super::super::FULL, super::super::EXPOSURE_WAIT];
    let textures = [
        entry_of(1, [LAYOUT_UNDEFINED, LAYOUT_RENDER_TARGET], WHOLE, 1),
        entry_of(2, [LAYOUT_UNORDERED_ACCESS; 2], [1, 2, 0, 1, 0, 1], 0),
        entry_of(1, [LAYOUT_RENDER_TARGET, LAYOUT_UNDEFINED], WHOLE, 0),
    ];
    let global = (D3D12_BARRIER_TYPE_GLOBAL.0, 2, globals.as_ptr() as usize);
    let texture = (D3D12_BARRIER_TYPE_TEXTURE.0, 3, textures.as_ptr() as usize);
    let calls = |g: &[Global], t: &[Texture]| fake::with(|list| super::super::record(list, g, t));
    assert_eq!(calls(&globals, &textures), [[global, texture]]);
    assert_eq!(calls(&globals, &[]), [[global]]);
    assert_eq!(calls(&[], &textures), [[texture]]);
}

/// And the layer's own choices stay those of the enhanced layouts.
#[test]
fn an_enhanced_card_keeps_its_layouts() {
    use super::super::{holds, made_in, twin_copied};
    for access in [ACCESS_SHADER_RESOURCE, ACCESS_COPY_SOURCE, ACCESS_COPY_DEST] {
        assert!(holds(LAYOUT_COMMON, access), "the common layout holds {access:#x}");
    }
    assert_eq!(made_in(LAYOUT_UNDEFINED, false), LAYOUT_COMMON);
    let _: fn(&crate::resource::HostTexture, [u32; 6], bool) -> Option<[Texture; 2]> = twin_copied;
}
