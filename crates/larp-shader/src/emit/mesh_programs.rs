//! Console mesh programs and pixel programs for the tests of the mesh emulation, here and in
//! `larp-gpu`: no part of a build without the `host` feature, nor of any shader cache key.

use super::bitcode::{Attr, Bin, Cast, Term, pred};
use super::container::SigElement;
use super::mesh_cs::{TEST_EMULATE_MESH, TEST_VIEWS_UNORDERED, TEST_WAVES_OF_64_ONLY};
use super::shader::Shader;
use super::{EMULATED_BARYCENTRICS, EMULATED_CORNER, HostShader, lower, validator};
use crate::native::{
    ComputeIo, HwStage, MeshIo, NativeProgram, ResourceType, RootParam, RootType, StageIo, Usage, UsedResource, VsOutput,
};
use crate::{io, ir, resource, structure};

/// Lanes of the test programs' groups, their vertices, and their primitives.
pub const LANES: u32 = 64;
pub const PRIMITIVES: u32 = 32;

/// A console mesh program of the tests ([`words`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kind {
    /// The counts it allocates are ones the lowering defers (`SetMeshOutputCounts` of
    /// computed counts), not the declared maxima.
    pub dynamic: bool,
    /// Group g allocates its primitives shifted right by g.
    pub shrink: bool,
    /// It writes a per-primitive output.
    pub per_primitive: bool,
    /// Its lanes read back the group number through shared memory.
    pub shared_memory: bool,
}

fn vop1(op: u32, vdst: u32, src: u32) -> u32 {
    0x7E00_0000 | vdst << 17 | op << 9 | src
}
fn vop2(op: u32, vdst: u32, src0: u32, vsrc1: u32) -> u32 {
    op << 25 | vdst << 17 | vsrc1 << 9 | src0
}
fn vop3(op: u32, vdst: u32, src: [u32; 3]) -> [u32; 2] {
    [0xD400_0000 | op << 16 | vdst, src[2] << 18 | src[1] << 9 | src[0]]
}
fn sop2(op: u32, sdst: u32, src0: u32, src1: u32) -> u32 {
    2 << 30 | op << 23 | sdst << 16 | src1 << 8 | src0
}
fn exp(target: u32, done: bool, en: u32, v: [u32; 4]) -> [u32; 2] {
    [0xF800_0000 | u32::from(done) << 11 | target << 4 | en, v[0] | v[1] << 8 | v[2] << 16 | v[3] << 24]
}
/// A VGPR as a source operand.
fn v(n: u32) -> u32 {
    256 + n
}
/// A small integer as a source operand.
fn k(n: u32) -> u32 {
    128 + n
}

const LITERAL: u32 = 255;
const AND: u32 = 0x1B;
const OR: u32 = 0x1C;
const SHR: u32 = 0x16;
const SHL: u32 = 0x1A;
const ADD_F: u32 = 0x03;
const MUL_F: u32 = 0x08;
const ADD_U: u32 = 0x25;
const CVT_F32_U32: u32 = 0x06;
const LSHL_ADD: u32 = 0x346;

/// The root parameter whose buffer [`reading_mesh`] reads and [`writer`] writes.
pub const READ_SLOT: u8 = 1;

/// A raw buffer descriptor of 256 bytes in s[to] to s[to + 3], at the address in s[from] and
/// the next.
fn buffer_words(to: u32, from: u32) -> Vec<u32> {
    let mov = |to: u32, src: u32| 0xBE80_0300 | to << 16 | src; // s_mov_b32
    vec![mov(to, from), mov(to + 1, from + 1), mov(to + 2, LITERAL), 256, mov(to + 3, LITERAL), 0x3101_4FAC]
}

/// Lane n of group g is corner n % 4 of quad `16 g + n / 4`, whose cell in a grid of 8 by
/// 8 over the target is its number modulo 64: groups past the fourth draw over earlier
/// ones. Its depth in w grows with the corner, so interpolation is perspective. Primitive
/// p is a half of quad p / 2. User data: vertices, primitives, a dword whose bit 31 is set
/// where every eighth primitive is culled, and a float added to the third colour channel
/// (which draw a texel is of).
///
/// With `reads` the float is the first word of the buffer at root parameter
/// [`READ_SLOT`] (its address in s12 and s13) instead.
fn words(kind: Kind, reads: bool) -> Vec<u32> {
    let mut w = Vec::new();
    let mut tint = 11;
    if reads {
        assert!(!kind.shrink, "s12 and s13 are the address");
        w.extend(buffer_words(20, 12));
        w.extend([0x3D << 26 | 0x08 << 18 | 24 << 6 | 20 >> 1, 125 << 25]); // s_buffer_load_dword s24, s[20:23], 0
        tint = 24;
    }
    // v0: the lane (the wave's number in bits 24 to 27 of s3)
    w.push(sop2(0x20, 16, 3, k(24)));
    w.extend(vop3(0x365, 0, [193, 128, 0]));
    w.extend(vop3(LSHL_ADD, 0, [16, k(5), v(0)]));
    // the allocation: vertices s8, primitives s9 (or s17)
    let mut prims = 9;
    if kind.shrink {
        w.push(vop1(0x02, 12, v(5)));
        w.push(sop2(0x20, 13, 12, k(6)));
        w.push(sop2(0x20, 17, 9, 13));
        prims = 17;
    }
    // (a count from s3 differs by wave: the lowering takes the declared maxima then)
    let verts = if kind.dynamic { 8 } else { 3 };
    w.push(0xBF00_0000 | 6 << 16 | 128 << 8 | 16); // s_cmp_eq_u32 s16, 0
    w.push(0xBF84_0004); // s_cbranch_scc0 +4
    w.push(sop2(0x1E, 18, prims, k(12)));
    w.push(sop2(0x10, 18, 18, verts));
    w.push(0xBE80_0300 | 124 << 16 | 18); // s_mov_b32 m0, s18
    w.push(0xBF90_0009); // s_sendmsg GS_ALLOC_REQ

    // v6: the group's number (v5 is read as one value for the wave, as the console's
    // programs do)
    w.push(vop1(0x02, 19, v(5)));
    w.push(sop2(0x20, 19, 19, k(6)));
    w.push(vop1(0x01, 6, 19));
    if kind.shared_memory {
        // ds_write_b32 at the lane's dword, a barrier, ds_read_b32 at the opposite lane's
        w.push(vop2(SHL, 20, k(2), 0));
        w.extend([0xD834_0000, 6 << 8 | 20]);
        w.push(0xBF8A_0000);
        w.push(vop1(0x01, 21, LITERAL));
        w.push(4 * (LANES - 1));
        w.push(vop2(0x26, 21, v(21), 20)); // v_sub_nc_u32 v21, v21, v20
        w.extend([0xD8D8_0000, 6 << 24 | 21]);
    }
    // the vertex: v7 its quad's number, (v8, v9) the cell, (v10, v11) the corner
    w.push(vop2(SHR, 7, k(2), 0));
    w.extend(vop3(LSHL_ADD, 7, [v(6), k(4), v(7)]));
    w.push(vop2(AND, 8, k(7), 7));
    w.push(vop2(SHR, 9, k(3), 7));
    w.push(vop2(AND, 9, k(7), 9));
    w.push(vop2(AND, 10, k(1), 0));
    w.push(vop2(SHR, 11, k(1), 0));
    w.push(vop2(AND, 11, k(1), 11));
    for r in 7..12 {
        w.push(vop1(CVT_F32_U32, 12 + r, v(r)));
    }
    // w = 1 + corner x + corner y; the position in the target times w
    w.push(vop2(ADD_F, 24, v(22), 23));
    w.push(vop2(ADD_F, 24, 242, 24));
    for (cell, corner, to) in [(20, 22, 25), (21, 23, 26)] {
        w.extend([vop2(MUL_F, to, LITERAL, corner), 0.875f32.to_bits()]);
        w.push(vop2(ADD_F, to, v(cell), to));
        w.extend([vop2(MUL_F, to, LITERAL, to), 0.25f32.to_bits()]);
        w.push(vop2(ADD_F, to, 243, to));
        w.push(vop2(MUL_F, to, v(to), 24));
    }
    w.push(vop2(MUL_F, 27, 240, 24));
    w.extend(exp(12, true, 0xF, [25, 26, 27, 24]));
    // the vertex's colour: corner, quad number plus the draw's tint, w
    w.push(vop2(ADD_F, 19, tint, 19));
    w.extend(exp(32, false, 0xF, [22, 23, 19, 24]));

    // the primitive: v28 its half, v29 the quad's first vertex
    w.push(vop2(AND, 28, k(1), 0));
    w.push(vop2(SHR, 29, k(1), 0));
    w.push(vop2(SHL, 29, k(2), 29));
    w.extend(vop3(LSHL_ADD, 30, [v(28), k(1), v(29)])); // first + 2 half
    w.push(vop2(ADD_U, 31, k(1), 29)); // first + 1
    w.push(vop2(ADD_U, 32, k(2), 29));
    w.push(vop2(ADD_U, 32, v(28), 32)); // first + 2 + half
    w.push(vop2(SHL, 31, k(10), 31));
    w.push(vop2(SHL, 32, k(20), 32));
    w.push(vop2(OR, 30, v(30), 31));
    w.push(vop2(OR, 30, v(30), 32));
    // bit 31 where user dword 2 is set and (primitive + group) % 8 is 5
    w.push(vop2(ADD_U, 33, v(0), 6));
    w.push(vop2(AND, 33, k(7), 33));
    w.push(0x7C00_0000 | 0xC2 << 17 | 33 << 9 | k(5)); // v_cmp_eq_u32 vcc, 5, v33
    w.push(vop1(0x01, 34, 10));
    w.push(vop2(0x01, 34, k(0), 34)); // v_cndmask_b32 v34, 0, v34, vcc
    w.push(vop2(OR, 30, v(30), 34));
    w.extend(exp(20, true, 0x1, [30, 0, 0, 0]));
    if kind.per_primitive {
        w.push(vop1(CVT_F32_U32, 35, v(0)));
        w.push(vop1(CVT_F32_U32, 36, v(6)));
        w.push(vop1(0x01, 37, 242));
        w.extend(exp(33, false, 0xF, [35, 36, 37, 35]));
    }
    w.push(0xBF81_0000);
    w
}

pub(super) fn element(name: &str, kind: u8, interp: u8, row: u32) -> SigElement {
    SigElement {
        name: name.into(),
        index: 0,
        kind,
        comp: 9,
        interp,
        row: Some(row),
        col: 0,
        cols: 4,
        usage: 0,
        half: false,
    }
}

fn parameter(root: RootType, sgprs: u32, user_data: u8, slot: u8) -> RootParam {
    RootParam { root, table_offset_dwords: 0, sgprs, base_register: 0, user_data, slot }
}

/// The buffer at root parameter [`READ_SLOT`], behind the four constants.
fn buffer(kind: ResourceType) -> UsedResource {
    UsedResource {
        kind,
        root: RootType::Descriptor,
        table_offset_dwords: 0,
        lower_bound: 0,
        stride: 0,
        dwords: 4,
        user_data: 4,
        slot: READ_SLOT,
    }
}

fn native(kind: Kind, reads: bool) -> NativeProgram {
    let out = |row, param| VsOutput { usage: Usage::Generic, row, param, fp16: false, pack2: false };
    let mut outputs = vec![out(1, 0)];
    if kind.per_primitive {
        outputs.push(out(2, 0x81));
    }
    NativeProgram {
        stage: HwStage::Ms,
        wave64: false,
        vgprs: 40,
        layout: std::iter::once(parameter(RootType::Constants, 4, 0, 0))
            .chain(reads.then(|| parameter(RootType::Descriptor, 2, 4, READ_SLOT)))
            .collect(),
        used: reads.then(|| buffer(ResourceType::Cbv)).into_iter().collect(),
        io: StageIo::Ms(MeshIo {
            outputs,
            clip_cntl: 0,
            threads: LANES,
            max_vertices: LANES,
            max_primitives: PRIMITIVES,
            topology: 2,
            lds_bytes: if kind.shared_memory { 4 * LANES } else { 0 },
        }),
        code: words(kind, reads).iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

fn host_shader(stage: HwStage, l: lower::Lowered) -> HostShader {
    HostShader {
        stage,
        dxil: l.dxil,
        user_data: l.user_data,
        static_samplers: Vec::new(),
        samplers: l.samplers,
        root_cbvs: l.root_cbvs,
        root_srvs: l.root_srvs,
        root_uavs: l.root_uavs,
        root_indexed_views: Vec::new(),
        half_views: l.half_views,
        half_accesses: l.half_accesses,
        lds_meetings: l.lds_meetings,
        constant_reads: l.constant_reads,
        slot_views: l.slot_views,
    }
}

/// Runs `f` with this thread's translations, and all else that asks
/// [`super::mesh_emulated`], as on a host with mesh shaders or, `emulated`, without.
pub fn emulating<T>(emulated: bool, f: impl FnOnce() -> T) -> T {
    let was = TEST_EMULATE_MESH.replace(Some(emulated));
    let t = f();
    TEST_EMULATE_MESH.set(was);
    t
}

/// `f` with what is translated on this thread meant for a host with rasterizer ordered views or,
/// `unordered`, without ([`super::views_unordered`]).
pub fn unordered<T>(unordered: bool, f: impl FnOnce() -> T) -> T {
    let was = TEST_VIEWS_UNORDERED.replace(Some(unordered));
    let t = f();
    TEST_VIEWS_UNORDERED.set(was);
    t
}

/// `f` with what is translated on this thread meant for a host without mesh shaders whose waves
/// have 64 lanes and no other number, or, not `only`, 32 too ([`super::waves_of_64_only`]).
pub fn waves_of_64<T>(only: bool, f: impl FnOnce() -> T) -> T {
    let was = TEST_WAVES_OF_64_ONLY.replace(Some(only));
    let t = emulating(true, f);
    TEST_WAVES_OF_64_ONLY.set(was);
    t
}

/// The program translated for a host with mesh shaders or, `emulated`, without.
pub fn mesh(kind: Kind, emulated: bool) -> HostShader {
    translated(kind, false, emulated)
}

/// [`mesh`] whose tint is the first word of a title buffer, a root constant buffer view at
/// [`READ_SLOT`].
pub fn reading_mesh(kind: Kind, emulated: bool) -> HostShader {
    translated(kind, true, emulated)
}

fn translated(kind: Kind, reads: bool, emulated: bool) -> HostShader {
    let outputs = vec![element("SV_Position", 3, 4, 0), element("COLOR", 0, 2, 1)];
    let prims = if kind.per_primitive { vec![element("FACET", 0, 1, 2)] } else { Vec::new() };
    emulating(emulated, || lowered(&native(kind, reads), Vec::new(), outputs, prims, LANES))
}

/// A compute program of one lane that writes the first of its root constants to the first word
/// of the buffer at [`READ_SLOT`], a root unordered access view.
pub fn writer() -> HostShader {
    let mut w = buffer_words(8, 4);
    w.push(vop1(0x01, 1, 0)); // v_mov_b32 v1, s0
    w.extend([0x38 << 26 | 0x1C << 18, k(0) << 24 | 2 << 16 | 1 << 8]); // buffer_store_dword v1, s[8:11], 0
    w.push(0xBF81_0000);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 4,
        layout: vec![
            parameter(RootType::Constants, 4, 0, 0),
            parameter(RootType::Descriptor, 2, 4, READ_SLOT),
        ],
        used: vec![buffer(ResourceType::Uav)],
        io: StageIo::Cs(ComputeIo { rsrc2: 6 << 1, threads: [1, 1, 1] }),
        code: w.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    lowered(&native, Vec::new(), Vec::new(), Vec::new(), 0)
}

/// A compute program of 64 threads in waves of 32 that stores a lane's number to the buffer at
/// [`READ_SLOT`]: one that needs the console's lanes, translated as the thread is set
/// ([`waves_of_64`]).
pub fn lanes() -> HostShader {
    let mut w = buffer_words(8, 4);
    w.extend(vop3(0x365, 1, [193, k(0), 0])); // v_mbcnt_lo_u32_b32 v1, -1, 0
    w.extend([0x38 << 26 | 0x1C << 18, k(0) << 24 | 2 << 16 | 1 << 8]); // buffer_store_dword v1, s[8:11], 0
    w.push(0xBF81_0000);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 4,
        layout: vec![
            parameter(RootType::Constants, 4, 0, 0),
            parameter(RootType::Descriptor, 2, 4, READ_SLOT),
        ],
        used: vec![buffer(ResourceType::Uav)],
        io: StageIo::Cs(ComputeIo { rsrc2: 6 << 1, threads: [LANES, 1, 1] }),
        code: w.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    lowered(&native, Vec::new(), Vec::new(), Vec::new(), 0)
}

/// A vertex program without vertex buffers, for [`Pixel::Colour`]: vertices 0 to 2 are a triangle
/// over the target's lower left half, 3 to 5 one over its upper right half, of one colour each.
pub fn plain_vertex() -> HostShader {
    let mut s = Shader::new(false);
    s.inputs = vec![SigElement { comp: 5, cols: 1, usage: 1, ..element("SV_VertexID", 1, 0, 0) }];
    s.outputs = vec![
        SigElement { usage: 15, ..element("SV_Position", 3, 4, 0) },
        SigElement { usage: 15, ..element("COLOR", 0, 2, 1) },
    ];
    let b = s.entry;
    let args = [s.m.i32(0), s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32)];
    let vertex = s.op(b, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &args);
    // x is right for vertices 1, 3 and 5, y is up for 2, 4 and 5
    let one_of = |s: &mut Shader, bits: u32| {
        let (set, one) = (s.m.i32(bits), s.m.i32(1));
        let bit = s.m.bin(b, Bin::LShr, set, vertex);
        let bit = s.m.bin(b, Bin::And, bit, one);
        s.m.cmp(b, pred::EQ, bit, one)
    };
    let (right, up) = (one_of(&mut s, 0b10_1010), one_of(&mut s, 0b11_0100));
    let (low, high) = (s.m.f32((-1f32).to_bits()), s.m.f32(1f32.to_bits()));
    let (zero, half) = (s.m.f32(0), s.m.f32(0.5f32.to_bits()));
    let three = s.m.i32(3);
    let second = s.m.cmp(b, pred::IUGE, vertex, three);
    let position = [s.m.select(b, right, high, low), s.m.select(b, up, high, low), half, high];
    let number = s.m.cast(b, Cast::UiToFp, vertex, s.t.f32);
    let colour = [s.m.select(b, second, high, half), number, zero, high];
    for (id, values) in [position, colour].into_iter().enumerate() {
        for (c, value) in values.into_iter().enumerate() {
            let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(c as u8), value];
            s.op(b, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
        }
    }
    s.m.terminate(b, Term::Ret);
    generated(HwStage::Vs, s.finish(), Vec::new())
}

/// `native` translated with these signatures.
pub(super) fn lowered(
    native: &NativeProgram,
    inputs: Vec<SigElement>,
    outputs: Vec<SigElement>,
    prims: Vec<SigElement>,
    mesh_stride: u32,
) -> HostShader {
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let stage_io = io::raise(&p, native).expect("io::raise");
    let lowered = lower::lower(&lower::Parts {
        native,
        p: &p,
        st: &st,
        io: &stage_io,
        res: &res,
        inputs,
        outputs,
        prims,
        mesh_stride,
    });
    let shader = host_shader(native.stage, lowered.expect("lower"));
    validate(&shader.dxil);
    shader
}

/// What a test pixel program writes to its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pixel {
    /// The interpolated colour.
    Colour,
    /// The interpolated colour plus 16 times the per-primitive output.
    Facet,
    /// The colour from the emulated barycentrics and the three corners' values.
    Weighed,
}

pub fn pixel(kind: Pixel) -> HostShader {
    let mut s = Shader::new(true);
    s.outputs = vec![SigElement { usage: 15, ..element("SV_Target", 16, 0, 0) }];
    s.inputs = vec![SigElement { usage: 0, ..element("SV_Position", 3, 4, 0) }];
    let read = |e: SigElement| SigElement { usage: 15, ..e };
    match kind {
        Pixel::Colour => s.inputs.push(read(element("COLOR", 0, 2, 1))),
        Pixel::Facet => {
            s.inputs.push(read(element("COLOR", 0, 2, 1)));
            s.inputs.push(read(element("FACET", 0, 1, 2)));
        }
        Pixel::Weighed => {
            let weights = element(EMULATED_BARYCENTRICS, 0, 2, 1);
            s.inputs.push(SigElement { cols: 3, usage: 7, ..weights });
            for corner in 0..3 {
                s.inputs.push(read(element(&format!("{EMULATED_CORNER}{corner}_COLOR"), 0, 1, 2 + corner)));
            }
        }
    }
    let b = s.entry;
    let load = |s: &mut Shader, id: u32, c: u8| {
        let args = [s.m.i32(id), s.m.i32(0), s.m.i8(c), s.m.undef(s.t.i32)];
        s.op(b, "loadInput.f32", Attr::ReadNone, s.t.f32, 4, &args)
    };
    for c in 0..4u8 {
        let value = match kind {
            Pixel::Colour => load(&mut s, 1, c),
            Pixel::Facet => {
                let (colour, facet) = (load(&mut s, 1, c), load(&mut s, 2, c));
                let by = s.m.f32(16f32.to_bits());
                let facet = s.m.bin(b, Bin::Mul, facet, by);
                s.m.bin(b, Bin::Add, colour, facet)
            }
            Pixel::Weighed => {
                let mut sum = s.m.f32(0);
                for corner in 0..3u8 {
                    let (weight, value) = (load(&mut s, 1, corner), load(&mut s, 2 + u32::from(corner), c));
                    let part = s.m.bin(b, Bin::Mul, weight, value);
                    sum = s.m.bin(b, Bin::Add, sum, part);
                }
                sum
            }
        };
        let args = [s.m.i32(0), s.m.i32(0), s.m.i8(c), value];
        s.op(b, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
    }
    s.m.terminate(b, Term::Ret);
    generated(HwStage::Ps, s.finish(), Vec::new())
}

pub fn generated(stage: HwStage, dxil: Vec<u8>, root_srvs: Vec<u8>) -> HostShader {
    validate(&dxil);
    HostShader {
        stage,
        dxil,
        user_data: Vec::new(),
        static_samplers: Vec::new(),
        samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs,
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
    }
}

/// Validates with `dxil.dll` where there is one, and says once where there is none. `LARP_DXIL`
/// names one: then it must load.
pub fn validate(dxil: &[u8]) {
    let path = validator::Validator::default_path();
    match validator::Validator::load(path.as_deref()) {
        Ok(mut v) => {
            let mut copy = dxil.to_vec();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
        Err(why) => {
            assert!(std::env::var_os("LARP_DXIL").is_none(), "LARP_DXIL names a validator that does not load: {why}");
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| eprintln!("no DXIL validator ({why}): the test programs are NOT validated (said once)"));
        }
    }
}

pub const KINDS: [Kind; 6] = [
    Kind { dynamic: false, shrink: false, per_primitive: false, shared_memory: false },
    Kind { dynamic: true, shrink: false, per_primitive: false, shared_memory: false },
    Kind { dynamic: true, shrink: true, per_primitive: false, shared_memory: false },
    Kind { dynamic: false, shrink: false, per_primitive: true, shared_memory: false },
    Kind { dynamic: true, shrink: true, per_primitive: true, shared_memory: false },
    Kind { dynamic: true, shrink: false, per_primitive: false, shared_memory: true },
];
