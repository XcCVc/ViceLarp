//! Idle upper lanes: a compute program that needs waves of 32 lanes, on a card whose waves all
//! have 64 (AMD's before RDNA). Such a card refuses the pipeline of a program that declares
//! `WaveSize(32)`, and the program's dispatches would be dropped.
//!
//! The program keeps the console's waves: each host wave of 64 lanes is one console wave of 32
//! in its lower lanes, and its upper lanes leave at once. A lane then has the number the console
//! gives it, a ballot has the console's bits (its second dword is 0), and a first lane, a lane
//! read or a reduction sees the lanes of its own console wave and no others. For that a group of
//! several console waves is declared with twice the threads, and the flat index of a thread is
//! made the console's: thread `64 w + n` is lane `n` of console wave `w`, so thread `32 w + n` of
//! the console's group.
//!
//! A barrier is reached by a wave, not by its lanes, on these cards: the upper lanes that left
//! hold up nobody. Group memory is as large as before and the console's threads alone touch it.
//!
//! A group of 32 threads or fewer is one wave there already, whose upper lanes have no thread:
//! nothing is rewritten.
//!
//! What it costs: a wave of 64 lanes takes the card as long with half its lanes idle.

use super::super::shader::Shader;
use super::{Attr, Bin, Inst, Module, Op, Term, V, pred};

type Why = &'static str;

// `dx.op` codes.
const THREAD_ID: u32 = 93;
const THREAD_ID_IN_GROUP: u32 = 95;
const FLAT_THREAD_ID: u32 = 96;
const WAVE_LANE_INDEX: u32 = 111;
const WAVE_LANE_COUNT: u32 = 112;

/// The most threads D3D12 lets a group have.
const MOST_THREADS: u32 = 1024;

const OTHER_INDEX: Why = "waves of 64 alone: a thread index the lanes were not numbered by";
const TOO_MANY: Why = "waves of 64 alone: more threads than a group may have";

/// The threads a group of `group` console threads, in waves of 32, takes in host waves of 64
/// whose upper lanes are idle.
fn host_group(group: u32) -> u32 {
    group / 32 * 64 + group % 32
}

impl Module {
    /// The `dx.op` code of instruction `i`, if it is such a call. Its own, not the one of
    /// `pairs`: these programs' keys do not carry that file's digest.
    fn operation_of(&self, i: u32) -> Option<i64> {
        match &self.insts[i as usize].op {
            Op::Call(f, args) if self.funcs[*f as usize].name.starts_with("dx.op.") => self.int_value(*args.first()?),
            _ => None,
        }
    }

    /// The instructions that call the `dx.op` of `code`.
    fn calls_of(&self, code: u32) -> Vec<u32> {
        (0..self.insts.len() as u32).filter(|&i| self.operation_of(i) == Some(i64::from(code))).collect()
    }

    /// Gives every read of the wave's lane count the console's, 32: the host's own would be 64.
    fn lanes_counted_as_32(&mut self) {
        let (k32, zero) = (self.i32(32), self.i32(0));
        for i in self.calls_of(WAVE_LANE_COUNT) {
            self.insts[i as usize].op = Op::Bin(Bin::Or, k32, zero);
        }
    }

    /// Makes the flat thread index the console's and lets lanes 32 and up leave before the first
    /// instruction of the program, whose first block is `entry` (see the module notes).
    fn idle_upper_lanes(&mut self, entry: usize) {
        let i32t = self.int(32);
        let (k5, k6, k32, k63) = (self.i32(5), self.i32(6), self.i32(32), self.i32(63));
        for i in self.calls_of(FLAT_THREAD_ID) {
            let Some(b) = (0..self.blocks.len()).find(|&b| self.blocks[b].body.contains(&i)) else { continue };
            let new = self.insts.len() as u32;
            let read = self.insts[i as usize].clone();
            let host = V::Inst(new);
            self.insts.push(read);
            for op in [
                Op::Bin(Bin::LShr, host, k6),
                Op::Bin(Bin::Shl, V::Inst(new + 1), k5),
                Op::Bin(Bin::And, host, k63),
            ] {
                self.insts.push(Inst { ty: i32t, op });
            }
            self.insts[i as usize].op = Op::Bin(Bin::Add, V::Inst(new + 2), V::Inst(new + 3));
            let at = self.blocks[b].body.iter().position(|&x| x == i).unwrap_or(0);
            self.blocks[b].body.splice(at..at, new..new + 4);
        }

        // the program itself, behind the test
        let program = self.new_block();
        self.blocks.swap(entry, program);
        for inst in &mut self.insts {
            if let Op::Phi(from) = &mut inst.op {
                for edge in from.iter_mut().filter(|e| e.1 == entry) {
                    edge.1 = program;
                }
            }
        }
        let leave = self.new_block();
        self.blocks[leave].term = Some(Term::Ret);
        let ty = self.func_ty(i32t, vec![i32t]);
        self.ptr(ty);
        let f = self.function("dx.op.waveGetLaneIndex", ty, Some(Attr::ReadOnly), false);
        let code = self.i32(WAVE_LANE_INDEX);
        let lane = self.call(entry, f, vec![code]);
        let lower = self.cmp(entry, pred::IULT, lane, k32);
        self.blocks[entry].term = Some(Term::CondBr(lower, program, leave));
    }
}

impl Shader {
    /// A finished compute program for a host all of whose waves have 64 lanes: one that needs
    /// waves of 32 runs in their lower lanes (see the module notes). No program declares a wave
    /// size then: the host has the one.
    pub fn fit_waves_of_64(&mut self) -> Result<(), Why> {
        let (Some(threads), Some(wave), None) = (self.threads, self.wave_size, self.mesh) else {
            return Ok(());
        };
        #[cfg(test)]
        let as_written = tests::watched(self);
        let group = threads.iter().product::<u32>();
        // (as `host_threads` declares it: in one row where the width is no whole wave)
        let mut declared = self.host_threads().unwrap_or(threads);
        if wave == 32 {
            if group > 32 {
                if host_group(group) > MOST_THREADS {
                    return Err(TOO_MANY);
                }
                if [THREAD_ID, THREAD_ID_IN_GROUP].iter().any(|&code| !self.m.calls_of(code).is_empty()) {
                    return Err(OTHER_INDEX);
                }
                self.m.idle_upper_lanes(self.entry);
                self.flags |= super::super::shader::flags::WAVE_OPS;
                declared = [host_group(group), 1, 1];
            }
            self.m.lanes_counted_as_32();
        }
        self.threads = Some(declared);
        self.wave_size = None;
        #[cfg(test)]
        tests::compared(self, as_written);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! What a group of threads stores, by a small machine that runs a module as a card does: a
    //! wave's lanes in step, the lanes furthest behind first, a wave that comes to a group
    //! barrier waiting there for the others. Each program is run as the lowering made it, on
    //! waves of 32, and as [`Shader::fit_waves_of_64`] left it, on waves of 64.

    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use super::super::{Cast, Const, Rmw};
    use super::*;
    use crate::emit::mesh_programs::{validate, waves_of_64};
    use crate::emit::{HostShader, lower};
    use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
    use crate::{ShaderError, io, ir, resource, structure};

    /// What each console thread stored, in its order: address and value.
    type Stores = BTreeMap<usize, Vec<(u32, u32)>>;

    thread_local! {
        /// Whether [`watched`] runs what this thread's translations make.
        static WATCH: Cell<bool> = const { Cell::new(false) };
        /// What both ran to: the wave size asked for, the threads declared before and after,
        /// the stores of both.
        static RAN: RefCell<Vec<Ran>> = const { RefCell::new(Vec::new()) };
    }

    #[derive(Debug, Clone)]
    struct Ran {
        wave: Option<u32>,
        threads: [[u32; 3]; 2],
        stores: [Stores; 2],
    }

    pub(super) fn watched(s: &Shader) -> Option<(Option<u32>, [u32; 3], Stores)> {
        let threads = s.host_threads()?;
        let wave = s.wave_size.filter(|_| WATCH.get())?;
        Some((Some(wave), threads, run(&s.m, s.entry, threads, wave as usize, wave as usize)))
    }

    pub(super) fn compared(s: &Shader, before: Option<(Option<u32>, [u32; 3], Stores)>) {
        let Some((wave, was, stores)) = before else { return };
        let threads = s.host_threads().expect("a compute program");
        let console = wave.unwrap_or(64) as usize;
        let after = run(&s.m, s.entry, threads, 64, console);
        RAN.with_borrow_mut(|r| r.push(Ran { wave, threads: [was, threads], stores: [stores, after] }));
    }

    #[derive(Debug, Clone)]
    enum Val {
        /// An integer or the bits of a float.
        I(u64),
        /// A structure's fields.
        S(Vec<u64>),
        /// An element of a global.
        P(u32, u64),
    }

    #[derive(Clone)]
    struct Lane {
        block: usize,
        from: usize,
        done: bool,
        env: Vec<Option<Val>>,
    }

    /// A wave: its lanes, and where those that wait at a barrier go on.
    struct Wave {
        lanes: Vec<Lane>,
        waits: Option<(usize, usize, Vec<usize>)>,
    }

    struct Machine<'a> {
        m: &'a Module,
        order: Vec<usize>,
        /// The lanes of a host wave and of a console wave.
        host: usize,
        console: usize,
        group: BTreeMap<(u32, u64), u32>,
        stores: Stores,
    }

    /// What the threads of one group store.
    fn run(m: &Module, entry: usize, threads: [u32; 3], host: usize, console: usize) -> Stores {
        let all = threads.iter().product::<u32>() as usize;
        assert!(all <= MOST_THREADS as usize);
        let (rpo, ..) = m.analyze();
        assert_eq!(rpo.first(), Some(&entry), "the entry comes first");
        let mut order = vec![usize::MAX; m.blocks.len()];
        for (n, &b) in rpo.iter().enumerate() {
            order[b] = n;
        }
        let lane = Lane { block: entry, from: usize::MAX, done: false, env: vec![None; m.insts.len()] };
        let mut waves: Vec<Wave> = (0..all.div_ceil(host))
            .map(|w| Wave { lanes: vec![lane.clone(); host.min(all - w * host)], waits: None })
            .collect();
        let mut machine = Machine { m, order, host, console, group: BTreeMap::new(), stores: Stores::new() };
        for _ in 0..100_000 {
            for (w, wave) in waves.iter_mut().enumerate() {
                machine.until_barrier(w, wave);
            }
            if waves.iter().all(|w| w.waits.is_none()) {
                return machine.stores;
            }
            // (a wave that ended holds up nobody)
        }
        panic!("the group never ends");
    }

    /// A number a memory read gives, the same for the same place.
    fn noise(a: u64) -> u64 {
        let x = (a ^ 0x9E37_79B9).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        (x ^ x >> 32) & 0xFFFF_FFFF
    }

    impl Machine<'_> {
        /// Runs wave `w` to its next group barrier, or to its end.
        fn until_barrier(&mut self, w: usize, wave: &mut Wave) {
            let mut at = wave.waits.take();
            for _ in 0..1_000_000 {
                let (block, from, here) = match at.take() {
                    Some(at) => at,
                    None => {
                        let next = wave.lanes.iter().filter(|l| !l.done).map(|l| l.block);
                        let Some(b) = next.min_by_key(|&b| self.order[b]) else { return };
                        let here: Vec<usize> =
                            (0..wave.lanes.len()).filter(|&n| !wave.lanes[n].done && wave.lanes[n].block == b).collect();
                        self.phis(wave, b, &here);
                        (b, 0, here)
                    }
                };
                let body = &self.m.blocks[block].body;
                for (n, &i) in body.iter().enumerate().skip(from) {
                    if self.instruction(w, wave, i, &here) {
                        wave.waits = Some((block, n + 1, here));
                        return;
                    }
                }
                for &n in &here {
                    let to = match self.m.blocks[block].term.expect("a block that ends") {
                        Term::Ret => None,
                        Term::Br(t) => Some(t),
                        Term::CondBr(c, t, f) => Some(if self.int(&wave.lanes[n], c) & 1 != 0 { t } else { f }),
                    };
                    let l = &mut wave.lanes[n];
                    l.from = block;
                    match to {
                        Some(t) => l.block = t,
                        None => l.done = true,
                    }
                }
            }
            panic!("a wave never ends");
        }

        fn phis(&self, wave: &mut Wave, b: usize, here: &[usize]) {
            for &n in here {
                let l = &wave.lanes[n];
                let new: Vec<(u32, Val)> = self.m.blocks[b]
                    .phis
                    .iter()
                    .map(|&p| {
                        let Op::Phi(from) = &self.m.insts[p as usize].op else { panic!("a phi") };
                        let &(v, _) = from.iter().find(|e| e.1 == l.from).expect("the edge a lane came by");
                        (p, self.val(l, v))
                    })
                    .collect();
                for (p, v) in new {
                    wave.lanes[n].env[p as usize] = Some(v);
                }
            }
        }

        fn val(&self, l: &Lane, v: V) -> Val {
            match v {
                V::Inst(i) => l.env[i as usize].clone().expect("a value made before it is read"),
                V::Const(i) => match &self.m.consts[i as usize].1 {
                    Const::Int(x) => Val::I(*x as u64),
                    Const::Float(x) => Val::I(u64::from(*x)),
                    Const::Undef => Val::I(0),
                    Const::Aggregate(of) => Val::S(vec![0; of.len()]),
                },
                V::Global(g) => Val::P(g, 0),
                V::Func(_) => panic!("a function as a value"),
            }
        }

        fn int(&self, l: &Lane, v: V) -> u64 {
            match self.val(l, v) {
                Val::I(x) => x,
                other => panic!("a number, not {other:?}"),
            }
        }

        /// The bits of an integer type, 32 of any other.
        fn bits(&self, v: V) -> u32 {
            match self.m.types[self.m.type_of(v).0 as usize] {
                super::super::TypeDef::Int(n) => n,
                _ => 32,
            }
        }

        /// Runs instruction `i` for the lanes `here`; whether they then wait for the group.
        fn instruction(&mut self, w: usize, wave: &mut Wave, i: u32, here: &[usize]) -> bool {
            let inst = self.m.insts[i as usize].clone();
            if let Op::Call(_, args) = &inst.op {
                let code = self.m.operation_of(i).expect("a dx.op");
                if code == 80 {
                    return self.m.int_value(args[1]).expect("a barrier's mode") & 1 != 0;
                }
                let made = self.operation(w, wave, code, &args[1..], here);
                for (&n, v) in here.iter().zip(made) {
                    wave.lanes[n].env[i as usize] = v;
                }
                return false;
            }
            let own = match self.m.types[inst.ty.0 as usize] {
                super::super::TypeDef::Int(n) => n,
                _ => 32,
            };
            let mask = |bits: u32| if bits >= 64 { u64::MAX } else { (1 << bits) - 1 };
            for &n in here {
                let l = &wave.lanes[n];
                let get = |v: V| self.int(l, v) & mask(self.bits(v));
                let signed = |v: V| {
                    let up = 64 - self.bits(v);
                    (self.int(l, v) << up) as i64 >> up
                };
                let made = match &inst.op {
                    Op::Bin(op, a, b) => {
                        let (x, y) = (get(*a), get(*b));
                        Val::I(
                            mask(own)
                                & match op {
                                    Bin::Add => x.wrapping_add(y),
                                    Bin::Sub => x.wrapping_sub(y),
                                    Bin::Mul => x.wrapping_mul(y),
                                    Bin::UDiv => x / y,
                                    Bin::URem => x % y,
                                    Bin::Shl => x << y,
                                    Bin::LShr => x >> y,
                                    Bin::AShr => (signed(*a) >> y) as u64,
                                    Bin::And => x & y,
                                    Bin::Or => x | y,
                                    Bin::Xor => x ^ y,
                                    other => panic!("{other:?}"),
                                },
                        )
                    }
                    Op::Cast(cast, v) => Val::I(match cast {
                        Cast::Trunc | Cast::ZExt | Cast::Bitcast => get(*v) & mask(own),
                        Cast::SExt => signed(*v) as u64 & mask(own),
                        other => panic!("{other:?}"),
                    }),
                    Op::Cmp(p, a, b) => {
                        let (x, y, s, t) = (get(*a), get(*b), signed(*a), signed(*b));
                        Val::I(u64::from(match *p {
                            pred::EQ => x == y,
                            pred::NE => x != y,
                            pred::IULT => x < y,
                            pred::IULE => x <= y,
                            pred::IUGT => x > y,
                            pred::IUGE => x >= y,
                            pred::SLT => s < t,
                            pred::SLE => s <= t,
                            pred::SGT => s > t,
                            pred::SGE => s >= t,
                            other => panic!("predicate {other}"),
                        }))
                    }
                    Op::Select(c, t, f) => self.val(l, if get(*c) & 1 != 0 { *t } else { *f }),
                    Op::Extract(from, k) => match self.val(l, *from) {
                        Val::S(of) => Val::I(of[*k as usize]),
                        other => panic!("a field of {other:?}"),
                    },
                    Op::Gep(_, base, index) => {
                        let Val::P(g, at) = self.val(l, *base) else { panic!("an element of a global") };
                        Val::P(g, at + index.last().map_or(0, |&v| get(v)))
                    }
                    Op::Load(p) => {
                        let Val::P(g, at) = self.val(l, *p) else { panic!("a load") };
                        Val::I(self.group.get(&(g, at)).copied().map_or_else(|| noise(at << 8 | 7), u64::from))
                    }
                    Op::Store(p, v) => {
                        let Val::P(g, at) = self.val(l, *p) else { panic!("a store") };
                        let v = get(*v) as u32;
                        assert!(n < self.console, "an idle lane stores");
                        self.group.insert((g, at), v);
                        continue;
                    }
                    Op::AtomicRmw(op, p, v) => {
                        let Val::P(g, at) = self.val(l, *p) else { panic!("an atomic") };
                        let v = get(*v) as u32;
                        assert!(n < self.console, "an idle lane stores");
                        let old = self.group.get(&(g, at)).copied().unwrap_or(0);
                        let new = match op {
                            Rmw::Add => old.wrapping_add(v),
                            Rmw::Or => old | v,
                            Rmw::And => old & v,
                            Rmw::UMax => old.max(v),
                            Rmw::UMin => old.min(v),
                            Rmw::Xchg => v,
                            other => panic!("{other:?}"),
                        };
                        self.group.insert((g, at), new);
                        Val::I(u64::from(old))
                    }
                    other => panic!("{other:?}"),
                };
                wave.lanes[n].env[i as usize] = Some(made);
            }
            false
        }

        /// What the `dx.op` of `code` gives each of the lanes `here`.
        fn operation(&mut self, w: usize, wave: &Wave, code: i64, args: &[V], here: &[usize]) -> Vec<Option<Val>> {
            let arg = |n: usize, k: usize| self.int(&wave.lanes[n], args[k]);
            let each = |f: &dyn Fn(usize) -> u64| here.iter().map(|&n| Some(Val::I(f(n)))).collect::<Vec<_>>();
            match code {
                96 => each(&|n| (w * self.host + n) as u64),
                94 => each(&|_| 3),
                111 => each(&|n| n as u64),
                112 => each(&|_| self.host as u64),
                110 => each(&|n| u64::from(n == here[0])),
                116 => {
                    let mut set = [0u64; 4];
                    for &n in here.iter().filter(|&&n| arg(n, 0) & 1 != 0) {
                        set[n / 32] |= 1 << (n % 32);
                    }
                    here.iter().map(|_| Some(Val::S(set.to_vec()))).collect()
                }
                117 => each(&|n| {
                    let from = arg(n, 1) as usize;
                    // a lane that is not here has no value: a number that says so
                    if here.contains(&from) { arg(from, 0) } else { noise(from as u64) }
                }),
                118 => each(&|_| arg(here[0], 0)),
                31 => each(&|n| u64::from((arg(n, 0) as u32).count_ones())),
                32 => each(&|n| {
                    let x = arg(n, 0) as u32;
                    if x == 0 { 0xFFFF_FFFF } else { u64::from(x.trailing_zeros()) }
                }),
                39 => each(&|n| arg(n, 0).max(arg(n, 1))),
                40 => each(&|n| arg(n, 0).min(arg(n, 1))),
                // handles
                57 | 160 | 216..=218 => each(&|_| 0),
                // the root constants: a small number each
                59 => here.iter().map(|&n| Some(Val::S((0..4).map(|c| 40 + 3 * (arg(n, 1) * 4 + c)).collect()))).collect(),
                68 | 139 => {
                    let at = |n: usize| noise(arg(n, 1) << 32 | arg(n, 2) & 0xFFFF_FFFF);
                    here.iter().map(|&n| Some(Val::S((0..5).map(|c| noise(at(n) << 4 | c)).collect()))).collect()
                }
                69 | 140 => {
                    let stored: Vec<_> = here
                        .iter()
                        .flat_map(|&n| {
                            let mask = arg(n, 7);
                            (0..4usize)
                                .filter(move |&c| mask >> c & 1 != 0)
                                .map(move |c| (n, c))
                                .collect::<Vec<_>>()
                        })
                        .map(|(n, c)| (n, (arg(n, 1) as u32 + 4 * c as u32, arg(n, 3 + c) as u32)))
                        .collect();
                    for (n, what) in stored {
                        assert!(n < self.console, "an idle lane stores");
                        self.stores.entry(w * self.console + n).or_default().push(what);
                    }
                    here.iter().map(|_| None).collect()
                }
                other => panic!("dx.op {other}"),
            }
        }
    }

    // ---- console programs ----

    const EXEC: u32 = 126;
    const VCC: u32 = 106;
    const fn sop1(op: u32, dst: u32, src: u32) -> u32 {
        0xBE80_0000 | dst << 16 | op << 8 | src
    }
    const fn vop1(op: u32, dst: u32, src: u32) -> u32 {
        0x7E00_0000 | dst << 17 | op << 9 | src
    }
    const fn vop3(op: u32, dst: u32, a: u32, b: u32, c: u32) -> [u32; 2] {
        [0xD400_0000 | op << 16 | dst, a | b << 9 | c << 18]
    }
    /// `v_add_nc_u32 v<dst>, <a>, v<b>`.
    const fn v_add(dst: u32, a: u32, b: u32) -> u32 {
        0x25 << 25 | dst << 17 | b << 9 | a
    }
    /// `v_mbcnt_lo_u32_b32 v<dst>, <mask>, 0`: the lane, or the lanes of a mask below it.
    const fn mbcnt(dst: u32, mask: u32) -> [u32; 2] {
        vop3(0x365, dst, mask, 128, 0)
    }
    /// `v_cmp_gt_u32 vcc, s<a>, v<b>`.
    const fn cmp_gt(a: u32, b: u32) -> u32 {
        0x7C00_0000 | 0xC4 << 17 | b << 9 | a
    }
    const S_BARRIER: u32 = 0xBF8A_0000;

    /// `body` as a console program in waves of 32 whose groups are `threads`, in `s0..s3` root
    /// constants, in `v0` the thread's place along x, in `v1` what it stores; `lds` dwords of
    /// group memory. As a card with waves of 64 alone gets it.
    fn translated(threads: [u32; 3], lds: u32, body: &[u32]) -> Result<HostShader, ShaderError> {
        translated_in(false, threads, lds, body)
    }

    /// [`translated`], or, `wave64`, a program in the console's waves of 64 with the forms for
    /// host waves of 32 ([`lower::with_forced_wave32`]): two of them to a console wave.
    fn translated_in(wave64: bool, threads: [u32; 3], lds: u32, body: &[u32]) -> Result<HostShader, ShaderError> {
        // s_mov_b32 s5, 0; s_load_dwordx4 s[8:11], s[4:5], 0
        let mut words = vec![sop1(0x03, 5, 128), 0x3D << 26 | 0x02 << 18 | 8 << 6 | 4 >> 1, 125 << 25];
        words.extend_from_slice(body);
        // buffer_store_dword v1, off, s[8:11], 0; s_endpgm
        words.extend_from_slice(&[0x38 << 26 | 0x1C << 18, 0x80 << 24 | 2 << 16 | 1 << 8, 0xBF81_0000]);
        let parameter = |root, sgprs, user_data, slot| RootParam {
            root,
            table_offset_dwords: 0,
            sgprs,
            base_register: 0,
            user_data,
            slot,
        };
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64,
            vgprs: 16,
            layout: vec![parameter(RootType::Constants, 4, 0, 0), parameter(RootType::Table, 1, 4, 1)],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 4,
                slot: 1,
            }],
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1 | lds.div_ceil(128) << 15, threads }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        let was = lower::TEST_HOST_WAVE32.replace(Some(wave64));
        let made = waves_of_64(true, || {
            let p = ir::build(&native.code, native.wave64, native.vgprs)?;
            let st = structure::structure(&p)?;
            let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
            let io = io::raise(&p, &native)?;
            let c = crate::dxbc::Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] };
            let emit = || crate::emit::emit(&c, &native, &p, &st, &io, &res);
            if wave64 { lower::with_forced_wave32(emit) } else { emit() }
        });
        lower::TEST_HOST_WAVE32.set(was);
        made
    }

    /// Translates `body` and runs it both ways: what [`compared`] saw of the form taken, and
    /// the program.
    fn both(name: &str, threads: [u32; 3], lds: u32, body: &[u32]) -> (Ran, HostShader) {
        both_in(false, name, threads, lds, body)
    }

    fn both_in(wave64: bool, name: &str, threads: [u32; 3], lds: u32, body: &[u32]) -> (Ran, HostShader) {
        RAN.with_borrow_mut(Vec::clear);
        WATCH.set(true);
        let made = translated_in(wave64, threads, lds, body);
        WATCH.set(false);
        let made = made.unwrap_or_else(|e| panic!("{name} {threads:?}: {e}"));
        let ran = RAN.with_borrow(|r| r.last().cloned()).unwrap_or_else(|| panic!("{name}: asks for no wave size"));
        (ran, made)
    }

    /// The wave sizes `PSV0` declares.
    fn declared(shader: &HostShader) -> (u32, u32) {
        let c = crate::dxbc::Container::parse(&shader.dxil).expect("a container");
        let psv = c.part(crate::dxbc::FourCC::PSV0).expect("PSV0").data;
        (crate::dxbc::u32_at(psv, 20).unwrap(), crate::dxbc::u32_at(psv, 24).unwrap())
    }

    /// The programs: each reads other lanes in a way of its own.
    fn programs() -> Vec<(&'static str, Vec<u32>)> {
        let mut all: Vec<(&str, Vec<u32>)> = Vec::new();
        // the thread's lane
        all.push(("lane", mbcnt(1, 193).to_vec()));
        // the lane, and the thread's place along x beside it
        let mut p = mbcnt(1, 193).to_vec();
        p.extend(vop3(0x346, 1, 256, 128 + 8, 256 + 1)); // v_lshl_add_u32 v1, v0, 8, v1
        all.push(("lane and thread", p));
        // a mask as a number: the lanes whose thread is below a constant
        let mut p = vec![cmp_gt(0, 0), sop1(0x03, 12, VCC), vop1(0x01, 1, 12)];
        p.extend(mbcnt(2, 12));
        p.push(v_add(1, 256 + 1, 2));
        all.push(("mask", p));
        // the first lane's thread, where not every lane is, beside the lane
        let mut p = vec![
            cmp_gt(1, 0),
            sop1(0x3C, 13, VCC), // s_and_saveexec_b32
            vop1(0x02, 12, 256), // v_readfirstlane_b32 s12, v0
            sop1(0x03, EXEC, 13),
        ];
        p.extend(mbcnt(2, 193));
        p.push(v_add(1, 12, 2));
        all.push(("first lane", p));
        // lane 5's thread
        let mut p = vec![sop1(0x03, 13, 128 + 5)];
        p.extend(vop3(0x360, 12, 256, 13, 0)); // v_readlane_b32 s12, v0, s13
        p.push(vop1(0x01, 1, 12));
        all.push(("lane 5", p));
        // the lane 16 further on
        let mut p = vec![vop1(0x01, 6, 256)];
        p.extend(vop3(0x377, 7, 256 + 6, 128, 128));
        p.extend(vop3(0x378, 1, 256 + 7, 128, 128));
        all.push(("permlane", p));
        all
    }

    const GROUPS: [[u32; 3]; 9] = [
        [64, 1, 1],
        [8, 8, 1],
        [128, 1, 1],
        [4, 4, 4],
        [32, 1, 1],
        [8, 4, 1],
        [48, 1, 1],
        [16, 1, 1],
        [512, 1, 1],
    ];

    /// Every thread of the console's group stores what it stored on waves of 32, and nobody else
    /// stores anything.
    #[test]
    fn each_thread_stores_the_same_on_waves_of_64_alone() {
        for (name, body) in programs() {
            for threads in GROUPS {
                let (ran, shader) = both(name, threads, 0, &body);
                let group = threads.iter().product::<u32>();
                assert_eq!(ran.wave, Some(32), "{name} {threads:?}");
                assert_eq!(ran.stores[0].len(), group as usize, "{name} {threads:?}");
                assert_eq!(ran.stores[0], ran.stores[1], "{name} {threads:?}");
                let host = ran.threads[1].iter().product::<u32>();
                assert_eq!(host, if group > 32 { host_group(group) } else { group }, "{name} {threads:?}");
                assert!(matches!(declared(&shader), (0, u32::MAX)), "{name}: no wave size declared");
            }
        }
    }

    /// Group memory with a barrier, and the exchange within one wave: each thread leaves its
    /// number for the others.
    #[test]
    fn group_memory_is_the_console_group_s() {
        // v2 = the thread's lane * 4; ds_write_b32 v2, v0; barrier; ds_read_b32 v1, v3 (the
        // next lane's)
        let mut p = vec![0xBEFC_03C1]; // s_mov_b32 m0, -1
        p.extend(mbcnt(2, 193));
        p.push(0x1A << 25 | 2 << 17 | 2 << 9 | (128 + 2)); // v_lshlrev_b32 v2, 2, v2
        p.extend([0xD834_0000, 0x0000_0002]); // ds_write_b32 v2, v0
        p.push(S_BARRIER);
        p.push(0x1D << 25 | 3 << 17 | 2 << 9 | (128 + 4)); // v_xor_b32 v3, 4, v2
        p.extend([0xD8D8_0000, 0x0100_0003]); // ds_read_b32 v1, v3
        for threads in [[32, 1, 1], [8, 4, 1]] {
            let (ran, _) = both("group memory", threads, 128, &p);
            assert_eq!(ran.stores[0].len(), 32);
            assert_eq!(ran.stores[0], ran.stores[1], "{threads:?}");
            let values: Vec<u32> = ran.stores[1].values().map(|s| s[0].1).collect();
            assert!(values.windows(2).any(|w| w[0] != w[1]), "the lanes read each other's");
        }
    }

    /// A console wave of 64 as two host waves of 32, which exchange masks through group memory
    /// with barriers between: each now in a wave of 64 of its own, half of it idle.
    #[test]
    fn a_console_wave_in_two_halves_still_meets_itself() {
        // the lanes whose thread is below a constant, counted: s_bcnt1_i32_b64 s12, vcc
        let mut p = vec![cmp_gt(2, 0), sop1(0x10, 12, VCC), vop1(0x01, 1, 12)];
        // and those of them below the lane: v_mbcnt_lo / v_mbcnt_hi v2, vcc
        p.extend(vop3(0x365, 2, VCC, 128, 0));
        p.extend(vop3(0x366, 2, VCC + 1, 256 + 2, 0));
        p.extend(vop3(0x346, 1, 256 + 1, 128 + 8, 256 + 2)); // v_lshl_add_u32 v1, v1, 8, v2
        for threads in [[64, 1, 1], [8, 8, 1], [128, 1, 1]] {
            let (ran, _) = both_in(true, "halves", threads, 0, &p);
            let group = threads.iter().product::<u32>() as usize;
            assert_eq!(ran.wave, Some(32));
            assert_eq!(ran.stores[0].len(), group);
            assert_eq!(ran.stores[0], ran.stores[1], "{threads:?}");
            assert_eq!(ran.threads[1].iter().product::<u32>() as usize, 2 * group);
        }
        // s2 is 46 there: of the first console wave's threads 0 to 45, whichever half asks
        let (ran, _) = both_in(true, "halves", [64, 1, 1], 0, &p);
        for (thread, stored) in &ran.stores[1] {
            assert_eq!(stored[0].1, 46 << 8 | (*thread as u32).min(46), "thread {thread}");
        }
    }

    /// The machine tells a wrong program from a right one: run as it was on waves of 64, a
    /// program for waves of 32 stores something else.
    #[test]
    fn a_program_for_waves_of_32_is_not_right_on_waves_of_64_as_it_is() {
        let (_, body) = programs().swap_remove(0);
        let (ran, _) = both("lane", [64, 1, 1], 0, &body);
        // 64 lanes of one wave, numbered 0 to 63, against two waves numbered 0 to 31
        let lanes: Vec<u32> = ran.stores[1].values().map(|s| s[0].1).collect();
        assert_eq!(lanes, (0..64).map(|n| n % 32).collect::<Vec<_>>());
    }

    /// More threads than D3D12 lets a group have are said, not declared.
    #[test]
    fn a_group_that_would_have_too_many_threads_is_refused() {
        let (_, body) = programs().swap_remove(0);
        let refused = translated([1024, 1, 1], 0, &body).map(|_| ());
        assert!(matches!(&refused, Err(e) if e.to_string().contains(TOO_MANY)), "{refused:?}");
    }

    /// The host's validator takes the programs (where there is one).
    #[test]
    fn the_validator_takes_them() {
        for (name, body) in programs() {
            for threads in GROUPS {
                validate(&translated(threads, 0, &body).expect(name).dxil);
            }
        }
    }
}
