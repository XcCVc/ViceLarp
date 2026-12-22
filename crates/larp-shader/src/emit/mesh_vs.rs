//! The vertex stage of a mesh pipeline on a graphics card without mesh shaders: it reads what
//! the mesh program, run as a compute program, stored (`mesh_cs.rs`), and writes the inputs
//! of the title's pixel program, register for register, so that program links unchanged.
//!
//! It has no input layout: `SV_VertexID` is an index of the list the compute program wrote.
//! Where every input comes from a vertex output and is the same at every corner that shares
//! the vertex, the index is that vertex's record and the card reuses the stage's results.
//! Where the pixel program reads per-primitive outputs or the emulated barycentrics of a card
//! that has none ([`super::EMULATED_BARYCENTRICS`], [`super::EMULATED_CORNER`]), the index
//! names a primitive and a corner of it ([`MeshVertexStage::corners`]) and the stage writes
//! them itself: behind a vertex shader of the title's that takes a geometry stage
//! (`bary_gs.rs`), which costs an old card far more than three vertices a triangle do.

use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::container::SigElement;
use super::mesh_cs::{Field, Layout, NOT_DRAWN, SLOT_MESH_RECORDS};
use super::shader::Shader;
use crate::ShaderError;
use crate::dxbc::{Container, FourCC};

/// The vertex stage of a mesh pipeline ([`mesh_vertex_stage`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshVertexStage {
    /// A DXIL container, `vs_6_6`. It reads the root SRV [`SLOT_MESH_RECORDS`] and nothing
    /// else.
    pub dxil: Vec<u8>,
    /// What the mesh program's indices must be for it: the host's dword
    /// [`super::USER_MESH_OUTPUT`] is 1 where this is set, else 0.
    pub corners: bool,
}

impl MeshVertexStage {
    /// The stage as the host binds one: the root SRV of the records alone.
    pub fn into_host(self) -> super::HostShader {
        super::HostShader {
            stage: crate::HwStage::Vs,
            dxil: self.dxil,
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: vec![SLOT_MESH_RECORDS],
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            lds_meetings: [0; 2],
        }
    }
}

/// Where an output's columns come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Src {
    /// The vertex output's field from dword `at` on, of the vertex itself or of corner `k` of
    /// its primitive. Bit c of `written`: the mesh program writes column c.
    Vertex { k: Option<u32>, at: u32, written: u8 },
    /// The primitive output's field from dword `at` on.
    Primitive { at: u32, written: u8 },
    /// Column c is 1 at corner c.
    Weights,
    Zero,
}

/// The vertex stage between the mesh program `cs`, translated to compute, and the translated
/// pixel program `ps` (`None`: depth alone), both DXIL containers. An error where the pixel
/// program reads what the stage cannot give it.
pub fn mesh_vertex_stage(cs: &[u8], ps: Option<&[u8]>) -> Result<MeshVertexStage, ShaderError> {
    let unsupported = |what| ShaderError::Unsupported { offset: 0, what };
    let layout = Layout::read(cs)?;
    if layout.vertex.iter().chain(&layout.primitive).any(|f| matches!(f.element.kind, 4 | 5) && f.element.usage != 0) {
        return Err(unsupported("a mesh program that picks its render target or viewport"));
    }
    let outputs = match ps {
        Some(ps) => inputs_of(&layout, ps)?,
        None => Vec::new(),
    };
    let outputs = with_rasterizer_outputs(&layout, outputs)?;
    let corners = outputs
        .iter()
        .any(|(_, src)| matches!(src, Src::Primitive { .. } | Src::Weights | Src::Vertex { k: Some(_), .. }));
    Ok(MeshVertexStage { dxil: emit(&layout, &outputs, corners), corners })
}

/// The pixel program's inputs as outputs of the stage, with where each comes from.
fn inputs_of(layout: &Layout, ps: &[u8]) -> Result<Vec<(SigElement, Src)>, ShaderError> {
    let c = Container::parse(ps)?;
    let inputs = match c.part(FourCC::ISG1) {
        Some(part) => super::signature(part.data)?,
        None => Vec::new(),
    };
    let modes = c.part(FourCC::PSV0).map(|p| super::bary_gs::psv_input_interps(p.data)).unwrap_or_default();
    let mut outputs: Vec<(SigElement, Src)> = Vec::new();
    for input in inputs.iter().filter(|e| e.row.is_some()) {
        let corner = (input.kind == 0)
            .then(|| input.name.strip_prefix(super::EMULATED_CORNER))
            .flatten()
            .and_then(|rest| {
                let (k, name) = rest.split_once('_')?;
                let k = k.parse::<u32>().ok().filter(|k| *k <= 2)?;
                Some((k, SigElement { name: name.into(), ..input.clone() }))
            });
        let (src, fallback) = if input.kind == 0 && input.name == super::EMULATED_BARYCENTRICS {
            (Src::Weights, 2)
        } else if let Some((k, of)) = corner {
            (find(layout, &of, Some(k)), 1)
        } else if matches!(input.kind, 0 | 3 | 6 | 7) {
            let src = find(layout, input, None);
            let constant = input.comp != 9 || matches!(src, Src::Primitive { .. });
            (src, if input.kind == 3 { 4 } else if constant { 1 } else { 2 })
        } else {
            // what the rasterizer itself gives (front face, primitive number, coverage)
            continue;
        };
        let mode = modes
            .iter()
            .find(|&&(row, col, kind, _)| Some(row) == input.row && col == input.col && kind == input.kind)
            .map(|m| m.3);
        let interp = mode.unwrap_or(fallback);
        outputs.push((SigElement { interp, usage: (1 << input.cols) - 1, ..input.clone() }, src));
    }
    // Elements packed in one row share its interpolation (DXIL's packing rule).
    for k in 1..outputs.len() {
        let (row, kind) = (outputs[k].0.row, outputs[k].0.kind);
        if let Some(j) = (0..k).find(|&j| outputs[j].0.row == row && outputs[j].0.kind == kind) {
            outputs[k].0.interp = outputs[j].0.interp;
        }
    }
    Ok(outputs)
}

/// Where the columns of `of` come from: the mesh program's output of the same semantic that
/// holds its first column, at corner `k` of the primitive if given.
fn find(layout: &Layout, of: &SigElement, k: Option<u32>) -> Src {
    let held = |f: &Field| {
        let e = &f.element;
        let same = if of.kind == 0 { e.kind == 0 && e.name == of.name } else { e.kind == of.kind };
        (same && e.index == of.index && of.col >= e.col && of.col < e.col + e.cols).then(|| {
            let skip = of.col - e.col;
            (f.at + u32::from(skip), e.usage >> skip)
        })
    };
    if let Some((at, written)) = layout.vertex.iter().find_map(held) {
        Src::Vertex { k, at, written }
    } else if let Some((at, written)) = layout.primitive.iter().find_map(held) {
        Src::Primitive { at, written }
    } else {
        Src::Zero
    }
}

/// The rows of a vertex stage's outputs, and those of its clip and cull distances together
/// (DXIL's `META.CLIPCULLMAXROWS`).
const ROWS: u32 = 32;
const CLIP_ROWS: usize = 2;

/// `outputs` and what the rasterizer needs whether or not the pixel program reads it: the
/// position on a row of its own, and the clip and cull distances packed as the mesh program has
/// them, beside those the pixel program reads. An error without a position, and where the rows do
/// not hold them all.
fn with_rasterizer_outputs(
    layout: &Layout,
    mut outputs: Vec<(SigElement, Src)>,
) -> Result<Vec<(SigElement, Src)>, ShaderError> {
    let unsupported = |what| ShaderError::Unsupported { offset: 0, what };
    let distance = |e: &SigElement| matches!(e.kind, 6 | 7);
    let same = |a: &SigElement, b: &SigElement| a.kind == b.kind && a.index == b.index;
    let free = |outputs: &[(SigElement, Src)]| outputs.iter().filter_map(|(e, _)| e.row).map(|r| r + 1).max().unwrap_or(0);
    // Of the mesh program's rows of distances, the first, and where it lies among the outputs.
    let distances = || layout.vertex.iter().map(|f| &f.element).filter(|&e| distance(e));
    let first = distances().filter_map(|e| e.row).min().unwrap_or(0);
    let mut base = distances().find_map(|e| {
        let read = outputs.iter().find(|(o, _)| same(o, e))?.0.row?;
        read.checked_sub(e.row? - first)
    });
    for f in layout.vertex.iter().filter(|f| f.element.kind == 3 || distance(&f.element)) {
        let e = &f.element;
        if outputs.iter().any(|(o, _)| same(o, e)) {
            continue;
        }
        let (row, col, interp) = if distance(e) {
            let base = *base.get_or_insert_with(|| free(&outputs));
            (base + e.row.unwrap_or(first) - first, e.col, 2)
        } else {
            (free(&outputs), 0, 4)
        };
        // (Elements in one row share its interpolation, and no other kind lies beside distances.)
        let columns = |e: &SigElement| ((1u32 << e.cols) - 1) << e.col;
        let made = SigElement { row: Some(row), col, interp, usage: (1 << e.cols) - 1, ..e.clone() };
        let beside = outputs.iter().map(|(o, _)| o).filter(|o| o.row == Some(row));
        let mut interp = interp;
        for other in beside {
            if !distance(other) || columns(other) & columns(&made) != 0 {
                return Err(unsupported("clip distances that find no room beside the pixel program's inputs"));
            }
            interp = other.interp;
        }
        outputs.push((SigElement { interp, ..made }, Src::Vertex { k: None, at: f.at, written: e.usage }));
    }
    if !outputs.iter().any(|(e, _)| e.kind == 3) {
        return Err(unsupported("a mesh program without a position"));
    }
    let rows: std::collections::BTreeSet<_> =
        outputs.iter().filter(|(e, _)| distance(e)).filter_map(|(e, _)| e.row).collect();
    if rows.len() > CLIP_ROWS || free(&outputs) > ROWS {
        return Err(unsupported("more outputs of a mesh program than a vertex stage has rows for"));
    }
    Ok(outputs)
}

fn emit(layout: &Layout, outputs: &[(SigElement, Src)], corners: bool) -> Vec<u8> {
    let mut s = Shader::new(false);
    s.inputs = vec![SigElement {
        name: "SV_VertexID".into(),
        index: 0,
        kind: 1,
        comp: 5,
        interp: 0,
        row: Some(0),
        col: 0,
        cols: 1,
        usage: 1,
        half: false,
    }];
    s.outputs = outputs.iter().map(|(e, _)| e.clone()).collect();
    let handle = s.root_srv_handle(SLOT_MESH_RECORDS);
    let entry = s.entry;
    let args = [s.m.i32(0), s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32)];
    let index = s.op(entry, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &args);
    let size = s.m.i32(4 * layout.dwords);
    if !corners {
        let at = s.m.bin(entry, Bin::Mul, index, size);
        let read = Read { block: entry, handle, own: at, primitive: at, corners: [at; 3], number: None };
        store(&mut s, outputs, Some(&read), entry);
        s.m.terminate(entry, Term::Ret);
        return s.finish();
    }
    let (three, two) = (s.m.i32(3), s.m.i32(2));
    let number = s.m.bin(entry, Bin::And, index, three);
    let not_drawn = s.m.i32(NOT_DRAWN);
    let skipped = s.m.cmp(entry, pred::EQ, number, not_drawn);
    let (skip, drawn) = (s.m.new_block(), s.m.new_block());
    s.m.terminate(entry, Term::CondBr(skipped, skip, drawn));
    // A primitive that is not drawn has no record: its corners all lie at one point.
    store(&mut s, outputs, None, skip);
    s.m.terminate(skip, Term::Ret);

    let record = s.m.bin(drawn, Bin::LShr, index, two);
    let primitive = s.m.bin(drawn, Bin::Mul, record, size);
    let ret = s.raw_buffer_load_i32(drawn, handle, primitive, 1, 4, true);
    let head = s.m.extract(drawn, ret, 0);
    let byte = |s: &mut Shader, k: u32| {
        let (by, mask) = (s.m.i32(8 * k), s.m.i32(0xff));
        let v = s.m.bin(drawn, Bin::LShr, head, by);
        s.m.bin(drawn, Bin::And, v, mask)
    };
    let lane = byte(&mut s, 3);
    let first = s.m.bin(drawn, Bin::Sub, record, lane);
    let at = [0, 1, 2].map(|k| {
        let v = byte(&mut s, k);
        let v = s.m.bin(drawn, Bin::Add, first, v);
        s.m.bin(drawn, Bin::Mul, v, size)
    });
    let mut own = at[2];
    for k in [1u32, 0] {
        let is = s.m.i32(k);
        let is = s.m.cmp(drawn, pred::EQ, number, is);
        own = s.m.select(drawn, is, at[k as usize], own);
    }
    let read = Read { block: drawn, handle, own, primitive, corners: at, number: Some(number) };
    store(&mut s, outputs, Some(&read), drawn);
    s.m.terminate(drawn, Term::Ret);
    s.finish()
}

/// The records a vertex reads: byte offsets of its own vertex's, of its primitive's and of the
/// primitive's three corners', and its corner's number.
struct Read {
    block: usize,
    handle: V,
    own: V,
    primitive: V,
    corners: [V; 3],
    number: Option<V>,
}

/// Stores every output in `block`: as read, or zeros.
fn store(s: &mut Shader, outputs: &[(SigElement, Src)], read: Option<&Read>, block: usize) {
    for (id, (e, src)) in outputs.iter().enumerate() {
        let float = e.comp == 9;
        let zero = if float { s.m.f32(0) } else { s.m.i32(0) };
        let mut values = [zero; 4];
        let wanted = (1u8 << e.cols) - 1;
        if let Some(r) = read {
            let from = match *src {
                Src::Vertex { k: None, at, written } => Some((r.own, at, written)),
                Src::Vertex { k: Some(k), at, written } => Some((r.corners[k as usize], at, written)),
                Src::Primitive { at, written } => Some((r.primitive, at, written)),
                Src::Weights => {
                    let number = r.number.expect("indices of corners");
                    let one = s.m.f32(1f32.to_bits());
                    for (c, v) in values.iter_mut().enumerate().take(usize::from(e.cols)) {
                        let is = s.m.i32(c as u32);
                        let is = s.m.cmp(block, pred::EQ, number, is);
                        *v = s.m.select(block, is, one, zero);
                    }
                    None
                }
                Src::Zero => None,
            };
            // (a column the mesh program never writes reads zero, not what the buffer held)
            if let Some((record, at, written)) = from.filter(|f| f.2 & wanted != 0) {
                let written = written & wanted;
                let count = 8 - written.leading_zeros();
                let by = s.m.i32(4 * at);
                let at = s.m.bin(r.block, Bin::Add, record, by);
                let ret = s.raw_buffer_load_i32(r.block, r.handle, at, ((1u32 << count) - 1) as u8, 4, true);
                for c in (0..count).filter(|c| written >> c & 1 != 0) {
                    let x = s.m.extract(block, ret, c);
                    values[c as usize] = if float { s.m.cast(block, Cast::Bitcast, x, s.t.f32) } else { x };
                }
            }
        }
        let name = if float { "storeOutput.f32" } else { "storeOutput.i32" };
        for c in 0..e.cols {
            let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(c), values[usize::from(c)]];
            s.op(block, name, Attr::NoUnwind, s.t.void, 5, &args);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::container::SigElement;
    use super::super::mesh_cs::{Layout, mesh_shape};
    use super::super::mesh_programs::{self, KINDS, Kind, LANES, PRIMITIVES, Pixel, generated, pixel, validate};
    use super::super::shader::recording;
    use super::super::{HostShader, USER_GROUP_BASE, USER_MESH_OUTPUT};
    use super::{Src, inputs_of, mesh_vertex_stage};
    use crate::dxbc::{Container, FourCC};
    use crate::native::{HwStage, RootType};

    /// The program translated, and the operations it was made of.
    fn mesh(kind: Kind, emulated: bool) -> (HostShader, Vec<String>) {
        recording(|| mesh_programs::mesh(kind, emulated))
    }

    /// The kind of shader a program is (`D3D_SHADER_VERSION_TYPE`).
    fn version(s: &HostShader) -> u32 {
        let c = Container::parse(&s.dxil).expect("container");
        crate::dxbc::u32_at(c.part(FourCC::DXIL).expect("DXIL").data, 0).expect("version") >> 16
    }

    fn signature(dxil: &[u8], part: FourCC) -> Vec<SigElement> {
        let c = Container::parse(dxil).expect("container");
        super::super::signature(c.part(part).expect("signature part").data).expect("signature")
    }

    /// The emulated form of every test program is a compute program with the console's thread
    /// group that keeps its outputs' places, calls no mesh operation and asks the host for
    /// the two buffers and two dwords; with the switch off nothing of that shows.
    #[test]
    fn a_mesh_program_becomes_a_compute_program_only_where_mesh_shaders_are_emulated() {
        let mesh_ops = ["setMeshOutputCounts", "emitIndices", "storeVertexOutput.f32", "storePrimitiveOutput.f32"];
        for kind in KINDS {
            let (native, ops) = mesh(kind, false);
            assert_eq!(version(&native), 13, "{kind:?}: a mesh shader");
            for op in &mesh_ops[..if kind.per_primitive { 4 } else { 3 }] {
                assert!(ops.iter().any(|o| o == op), "{kind:?}: {op} natively");
            }
            let dynamic = ops.iter().filter(|o| *o == "binary.i32").count() >= 2;
            assert_eq!(dynamic, kind.dynamic, "{kind:?}: the program tests the allocation it names");
            assert!(native.root_uavs.is_empty() && mesh_shape(&native.dxil).is_none());
            assert!(!native.user_data.iter().any(|u| u.root == RootType::Other(USER_GROUP_BASE)));

            let (emulated, ops) = mesh(kind, true);
            assert_eq!(version(&emulated), 5, "{kind:?}: a compute shader");
            assert!(!ops.iter().any(|o| mesh_ops.contains(&o.as_str())), "{kind:?}: {ops:?}");
            assert_eq!(emulated.root_uavs, [247, 246]);
            for root in [USER_GROUP_BASE, USER_MESH_OUTPUT] {
                assert!(emulated.user_data.iter().any(|u| u.root == RootType::Other(root)), "{kind:?}: {root:#x}");
            }
            let shape = mesh_shape(&emulated.dxil).expect("a shape");
            let dwords = 1 + 8 + if kind.per_primitive { 4 } else { 0 };
            assert_eq!((shape.records, shape.record_bytes, shape.primitives), (LANES, 4 * dwords, PRIMITIVES));
            assert_eq!(shape.record_bytes_of(3), u64::from(3 * LANES * 4 * dwords));
            assert_eq!(shape.indices_of(3), u64::from(3 * PRIMITIVES * 3));
            for part in [FourCC::ISG1, FourCC::OSG1] {
                assert!(signature(&emulated.dxil, part).is_empty(), "a compute shader has no signature");
            }
        }
    }

    /// What a pixel program does not read of the clip and cull distances keeps the mesh program's
    /// packing: together they may take two rows. What does not fit is refused, not emitted.
    #[test]
    fn clip_and_cull_distances_keep_the_two_rows_they_have() {
        let element = |kind: u8, index: u32, row: u32, col: u8, cols: u8| SigElement {
            name: ["SV_Position", "SV_ClipDistance", "SV_CullDistance", "COLOR"][match kind {
                3 => 0,
                6 => 1,
                7 => 2,
                _ => 3,
            }]
            .into(),
            index,
            kind,
            comp: 9,
            interp: 0,
            row: Some(row),
            col,
            cols,
            usage: (1 << cols) - 1,
            half: false,
        };
        let layout = |elements: &[SigElement]| {
            let mut layout = Layout::read(&mesh(KINDS[0], true).0.dxil).expect("a layout");
            let mut at = 1;
            layout.vertex = elements
                .iter()
                .map(|e| {
                    let field = super::Field { element: e.clone(), at };
                    at += u32::from(e.cols);
                    field
                })
                .collect();
            layout.dwords = at;
            layout
        };
        let read = |e: SigElement| (SigElement { interp: 2, ..e }, Src::Zero);
        let placed = |layout: &Layout, read: Vec<(SigElement, Src)>| {
            super::with_rasterizer_outputs(layout, read)
                .map(|all| all.iter().map(|(e, _)| (e.kind, e.index, e.row.expect("a row"), e.col)).collect::<Vec<_>>())
        };
        // A position, four clip distances, two more and one that culls; none is read.
        let many = layout(&[
            element(3, 0, 0, 0, 4),
            element(0, 0, 1, 0, 4),
            element(6, 0, 2, 0, 4),
            element(6, 1, 3, 0, 2),
            element(7, 0, 3, 2, 1),
        ]);
        let color = || read(element(0, 0, 0, 0, 4));
        assert_eq!(
            placed(&many, vec![color()]).expect("placed"),
            [(0, 0, 0, 0), (3, 0, 1, 0), (6, 0, 2, 0), (6, 1, 3, 0), (7, 0, 3, 2)]
        );
        // Three of one column in one row.
        let scalars = layout(&[
            element(3, 0, 0, 0, 4),
            element(6, 0, 1, 0, 1),
            element(6, 1, 1, 1, 1),
            element(6, 2, 1, 2, 1),
        ]);
        assert_eq!(
            placed(&scalars, Vec::new()).expect("placed"),
            [(3, 0, 0, 0), (6, 0, 1, 0), (6, 1, 1, 1), (6, 2, 1, 2)]
        );
        // The pixel program reads one: the others stay beside it.
        assert_eq!(
            placed(&many, vec![color(), read(element(6, 1, 5, 0, 2))]).expect("placed"),
            [(0, 0, 0, 0), (6, 1, 5, 0), (3, 0, 6, 0), (6, 0, 4, 0), (7, 0, 5, 2)]
        );
        // No room there, and no row left.
        assert!(placed(&many, vec![read(element(0, 0, 4, 0, 4)), read(element(6, 1, 5, 0, 2))]).is_err());
        assert!(placed(&many, vec![read(element(0, 0, 29, 0, 4))]).is_err());
        assert!(placed(&layout(&[element(0, 0, 0, 0, 4)]), Vec::new()).is_err(), "no position");
        // The stage emitted from it is one the compiler's validator takes.
        for of in [&many, &scalars] {
            let outputs = super::with_rasterizer_outputs(of, Vec::new()).expect("placed");
            validate(&super::emit(of, &outputs, false));
        }
    }

    /// The programs the tests of the recording draw and dispatch with ([`validate`] is part of
    /// making each).
    #[test]
    fn the_other_test_programs_are_valid() {
        for emulated in [false, true] {
            assert_eq!(mesh_shape(&mesh_programs::reading_mesh(KINDS[0], emulated).dxil).is_some(), emulated);
        }
        assert_eq!(version(&mesh_programs::plain_vertex()), 1);
        assert_eq!(version(&mesh_programs::writer()), 5);
    }

    /// Off, the translation is the one of a translator without the emulation: nothing it
    /// holds (thread state included) survives an emulated program before it.
    #[test]
    fn a_program_translated_after_an_emulated_one_is_the_same_as_before_it() {
        for kind in KINDS {
            let before = mesh(kind, false).0;
            mesh(kind, true);
            assert_eq!(before.dxil, mesh(kind, false).0.dxil, "{kind:?}");
            assert_eq!(before.user_data, mesh(kind, false).0.user_data, "{kind:?}");
        }
    }

    #[test]
    fn the_records_layout_reads_back_as_written() {
        let kind = Kind { per_primitive: true, ..Kind::default() };
        let layout = Layout::read(&mesh(kind, true).0.dxil).expect("a layout");
        let named = |fields: &[super::Field]| {
            fields
                .iter()
                .map(|f| (f.element.name.clone(), f.element.kind, f.element.row, f.element.usage, f.at))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            named(&layout.vertex),
            [("SV_Position".to_owned(), 3, Some(0), 15, 1), ("COLOR".to_owned(), 0, Some(1), 15, 5)]
        );
        assert_eq!(named(&layout.primitive), [("FACET".to_owned(), 0, Some(2), 15, 9)]);
        assert!(Layout::read(&mesh(kind, false).0.dxil).is_err(), "a mesh shader has none");
        // cut short anywhere, it is refused and nothing is read past its end
        let dxil = mesh(kind, true).0.dxil;
        let part = Container::parse(&dxil).expect("container").part(FourCC(*b"PRIV")).expect("PRIV").data.to_vec();
        for len in 0..part.len() - 4 {
            let cut = super::super::container::build(&[(b"PRIV", &part[..len])]);
            assert!(Layout::read(&cut).is_err(), "cut to {len} bytes");
        }
    }

    #[test]
    fn the_vertex_stage_writes_every_pixel_input_where_the_pixel_program_reads_it() {
        let kind = Kind { per_primitive: true, ..Kind::default() };
        let cs = mesh(kind, true).0.dxil;
        for (ps, corners) in [(Pixel::Colour, false), (Pixel::Facet, true), (Pixel::Weighed, true)] {
            let ps_dxil = pixel(ps).dxil;
            let made = mesh_vertex_stage(&cs, Some(&ps_dxil)).expect("vertex stage");
            validate(&made.dxil);
            assert_eq!(made.corners, corners, "{ps:?}");
            let outputs = signature(&made.dxil, FourCC::OSG1);
            for wanted in signature(&ps_dxil, FourCC::ISG1) {
                assert!(
                    outputs.iter().any(|o| (&o.name, o.kind, o.row, o.cols) == (&wanted.name, wanted.kind, wanted.row, wanted.cols)),
                    "{ps:?}: no output for {}",
                    wanted.name
                );
            }
            let layout = Layout::read(&cs).expect("layout");
            let sources = inputs_of(&layout, &ps_dxil).expect("sources");
            assert!(!sources.iter().any(|(_, src)| *src == Src::Zero), "{ps:?}: every input has a source");
        }
        // depth alone: the position and nothing else
        let depth = mesh_vertex_stage(&cs, None).expect("vertex stage");
        assert!(!depth.corners);
        let outputs = signature(&depth.dxil, FourCC::OSG1);
        assert_eq!(outputs.iter().map(|o| o.kind).collect::<Vec<_>>(), [3]);
    }

    /// The geometry stage of emulated barycentrics links behind the vertex stage as behind a
    /// title's vertex shader (a pipeline does not need it: the vertex stage writes them).
    #[test]
    fn the_barycentric_geometry_stage_links_behind_the_vertex_stage() {
        let cs = mesh(Kind::default(), true).0.dxil;
        let ps = pixel(Pixel::Weighed).dxil;
        let vs = mesh_vertex_stage(&cs, Some(&pixel(Pixel::Colour).dxil)).expect("vertex stage").dxil;
        let gs = super::super::barycentric_gs(&vs, &ps).expect("geometry stage");
        validate(&gs);
        let outputs = signature(&gs, FourCC::OSG1);
        for wanted in signature(&ps, FourCC::ISG1) {
            assert!(outputs.iter().any(|o| o.name == wanted.name && o.row == wanted.row), "{}", wanted.name);
        }
    }

    /// Pictures: every program drawn natively and through the emulation on one device.
    #[cfg(windows)]
    mod gpu {
        use std::mem::ManuallyDrop;

        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        use windows::core::Interface;

        use super::super::super::barycentric_gs;
        use super::super::super::host::{GPU_TEST_LOCK, Host};
        use super::super::super::mesh_cs::mesh_shape;
        use super::super::super::{USER_GROUP_BASE, USER_MESH_OUTPUT};
        use super::*;

        const SIZE: u32 = 64;
        type Picture = Vec<[u32; 4]>;

        /// One mesh draw: its groups and its user data (vertices, primitives, culling, tint).
        #[derive(Debug, Clone, Copy)]
        struct Draw {
            groups: u32,
            user: [u32; 4],
        }

        const fn full(groups: u32) -> Draw {
            Draw { groups, user: [LANES, PRIMITIVES, 0, 0] }
        }

        /// The device the tests run on, or why there is none.
        fn device() -> Result<Host, String> {
            Host::new()
        }

        /// Whether `host` has mesh shaders.
        fn has_mesh_shaders(host: &Host) -> bool {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
            // SAFETY: a valid out pointer of the size given.
            let asked = unsafe {
                host.device.CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS7,
                    (&raw mut options).cast(),
                    size_of_val(&options) as u32,
                )
            };
            asked.is_ok() && options.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED
        }

        fn buffer(host: &Host, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
            let flags = if heap == D3D12_HEAP_TYPE_DEFAULT {
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                D3D12_RESOURCE_FLAG_NONE
            };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: flags,
                ..Default::default()
            };
            let props = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: valid descriptions and out pointer.
            unsafe { host.device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }
                .expect("a buffer");
            made.expect("a buffer")
        }

        fn transition(
            list: &ID3D12GraphicsCommandList,
            resource: &ID3D12Resource,
            before: D3D12_RESOURCE_STATES,
            after: D3D12_RESOURCE_STATES,
        ) {
            // SAFETY: the barrier borrows the resource, which outlives the call.
            unsafe {
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                    Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            pResource: std::mem::transmute_copy(resource),
                            Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                            StateBefore: before,
                            StateAfter: after,
                        }),
                    },
                }]);
            }
        }

        /// `shader`'s user dwords for a draw: the title's three, and the host's.
        fn user_data(shader: &HostShader, draw: Draw, base: u32, corners: bool) -> Vec<u32> {
            let mut data = vec![0; shader.user_data_dwords().max(1) as usize];
            for u in &shader.user_data {
                data[u.index as usize] = match u.root {
                    RootType::Constants => draw.user[u.dword as usize],
                    RootType::Other(USER_GROUP_BASE) => base,
                    RootType::Other(USER_MESH_OUTPUT) => u32::from(corners),
                    other => panic!("a user dword of {other:?}"),
                };
            }
            data
        }

        /// Records with `draw` into a list that has a cleared float target of [`SIZE`] by
        /// [`SIZE`] bound, runs it and reads the target back.
        fn picture(
            host: &Host,
            draw: impl FnOnce(&ID3D12GraphicsCommandList, &mut dyn FnMut()) -> Result<(), String>,
        ) -> Result<Picture, String> {
            let err = |e: windows::core::Error| e.to_string();
            let device = &host.device;
            // SAFETY: plain D3D12 calls on live objects; the list and what it uses outlive the
            // fence wait, and the read-back buffer holds the bytes read.
            unsafe {
                let queue: ID3D12CommandQueue = device
                    .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                        Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                        ..Default::default()
                    })
                    .map_err(err)?;
                let allocator: ID3D12CommandAllocator =
                    device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(err)?;
                let list: ID3D12GraphicsCommandList = device
                    .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
                    .map_err(err)?;
                let format = DXGI_FORMAT_R32G32B32A32_FLOAT;
                let target_desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(SIZE),
                    Height: SIZE,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                    ..Default::default()
                };
                let mut target: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &target_desc,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                        None,
                        &mut target,
                    )
                    .map_err(err)?;
                let target = target.ok_or("no target")?;
                let heap: ID3D12DescriptorHeap = device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                        NumDescriptors: 1,
                        ..Default::default()
                    })
                    .map_err(err)?;
                let rtv = heap.GetCPUDescriptorHandleForHeapStart();
                device.CreateRenderTargetView(&target, None, rtv);
                let mut bind = || {
                    list.OMSetRenderTargets(1, Some(&rtv), false, None);
                    list.RSSetViewports(&[D3D12_VIEWPORT {
                        Width: SIZE as f32,
                        Height: SIZE as f32,
                        MaxDepth: 1.0,
                        ..Default::default()
                    }]);
                    let all = RECT { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 };
                    list.RSSetScissorRects(&[all]);
                };
                bind();
                list.ClearRenderTargetView(rtv, &[0.0; 4], None);
                draw(&list, &mut bind)?;
                let row = SIZE * 16;
                let back = buffer(
                    host,
                    u64::from(row * SIZE),
                    D3D12_HEAP_TYPE_READBACK,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                );
                transition(&list, &target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
                let dst = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&back),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: format,
                                Width: SIZE,
                                Height: SIZE,
                                Depth: 1,
                                RowPitch: row,
                            },
                        },
                    },
                };
                let src = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&target),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
                list.Close().map_err(err)?;
                queue.ExecuteCommandLists(&[Some(list.cast().map_err(err)?)]);
                let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err)?;
                queue.Signal(&fence, 1).map_err(err)?;
                let start = std::time::Instant::now();
                while fence.GetCompletedValue() < 1 {
                    device.GetDeviceRemovedReason().map_err(|e| format!("device removed: {e}"))?;
                    if start.elapsed().as_secs() > 60 {
                        // (the objects must outlive what still runs)
                        std::mem::forget((queue, allocator, list, target, heap, back));
                        return Err("the draw did not complete".to_owned());
                    }
                    std::thread::yield_now();
                }
                let mut p = std::ptr::null_mut();
                back.Map(0, None, Some(&mut p)).map_err(err)?;
                let texels = std::slice::from_raw_parts(p.cast::<[u32; 4]>(), (SIZE * SIZE) as usize).to_vec();
                back.Unmap(0, None);
                Ok(texels)
            }
        }

        /// `draws` of `kind` with a mesh shader.
        fn native(host: &Host, kind: Kind, ps: Pixel, draws: &[Draw]) -> Picture {
            let (ms, ps) = (mesh(kind, false).0, pixel(ps));
            let (root, pso) = host.mesh_pipeline(&ms, &ps).expect("mesh pipeline");
            picture(host, |list, _| {
                let list: ID3D12GraphicsCommandList6 = list.cast().map_err(|e| e.to_string())?;
                // SAFETY: the root constants are as many as the root signature has.
                unsafe {
                    list.SetGraphicsRootSignature(&root);
                    list.SetPipelineState(&pso);
                    for &draw in draws {
                        let user = user_data(&ms, draw, 0, false);
                        list.SetGraphicsRoot32BitConstants(0, user.len() as u32, user.as_ptr().cast(), 0);
                        list.DispatchMesh(draw.groups, 1, 1);
                    }
                }
                Ok(())
            })
            .expect("the native picture")
        }

        /// How the emulation draws.
        #[derive(Debug, Clone, Copy, Default)]
        struct Way {
            /// At most this many groups in one dispatch.
            chunk: Option<u32>,
            /// The barycentrics come from the geometry stage, not from the vertex stage.
            geometry_stage: bool,
        }

        /// `draws` of `kind` through the emulation, each from a region of its own in buffers
        /// that hold wrong triangles and records before.
        fn emulated(host: &Host, kind: Kind, ps: Pixel, draws: &[Draw], way: Way) -> Picture {
            let cs = mesh(kind, true).0;
            let shape = mesh_shape(&cs.dxil).expect("a shape");
            let ps_shader = pixel(ps);
            let for_stage = if way.geometry_stage { pixel(Pixel::Colour) } else { pixel(ps) };
            let stage = mesh_vertex_stage(&cs.dxil, Some(&for_stage.dxil)).expect("vertex stage");
            let vs = generated(HwStage::Vs, stage.dxil, vec![247]);
            let gs = way.geometry_stage.then(|| {
                let gs = barycentric_gs(&vs.dxil, &ps_shader.dxil).expect("geometry stage");
                validate(&gs);
                gs
            });
            let (compute_root, compute) = host.compute_pipeline(&cs).expect("compute pipeline");
            let root = host.root_signature(&vs, &ps_shader).expect("root signature");
            let pso = graphics(host, &root, &vs, gs.as_deref(), &ps_shader);
            let runs: Vec<(Draw, u32, u32)> = draws
                .iter()
                .flat_map(|&d| {
                    let step = way.chunk.unwrap_or(d.groups.max(1));
                    (0..d.groups).step_by(step as usize).map(move |at| (d, at, step.min(d.groups - at)))
                })
                .collect();
            let groups = u64::from(runs.iter().map(|r| r.2).sum::<u32>()).max(1);
            let (record_bytes, index_bytes) = (shape.record_bytes_of(1), shape.indices_of(1) * 4);
            let (record_total, index_total) = (record_bytes * groups, index_bytes * groups);
            let records = buffer(host, record_total, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let indices = buffer(host, index_total, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            // Wrong triangles all over: an index the program leaves out shows, but stays in
            // its group's records.
            let dirt = buffer(
                host,
                record_total.max(index_total),
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            );
            // SAFETY: the mapping holds the dwords written.
            unsafe {
                let mut p = std::ptr::null_mut();
                dirt.Map(0, None, Some(&mut p)).expect("map");
                for k in 0..record_total.max(index_total) / 4 {
                    p.cast::<u32>().add(k as usize).write((k * 7 % 61) as u32 * 4);
                }
                dirt.Unmap(0, None);
            }
            picture(host, |list, bind| {
                // SAFETY: every root view and constant range fits the root signatures, and the
                // regions lie in the buffers.
                unsafe {
                    list.CopyBufferRegion(&indices, 0, &dirt, 0, index_total);
                    transition(list, &indices, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
                    let mut at = 0u64;
                    let mut state = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
                    for &(draw, base, count) in &runs {
                        let record_va = records.GetGPUVirtualAddress() + at * record_bytes;
                        let index_va = indices.GetGPUVirtualAddress() + at * index_bytes;
                        at += u64::from(count);
                        if state != D3D12_RESOURCE_STATE_UNORDERED_ACCESS {
                            transition(list, &records, read, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                            transition(list, &indices, state, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                        }
                        list.SetComputeRootSignature(&compute_root);
                        list.SetPipelineState(&compute);
                        let user = user_data(&cs, draw, base, stage.corners);
                        list.SetComputeRoot32BitConstants(0, user.len() as u32, user.as_ptr().cast(), 0);
                        // (views follow the constants in the order of their slots)
                        list.SetComputeRootUnorderedAccessView(1, index_va);
                        list.SetComputeRootUnorderedAccessView(2, record_va);
                        list.Dispatch(count, 1, 1);
                        transition(list, &records, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, read);
                        state = D3D12_RESOURCE_STATE_INDEX_BUFFER;
                        transition(list, &indices, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, state);
                        bind();
                        list.SetGraphicsRootSignature(&root);
                        list.SetPipelineState(&pso);
                        list.SetGraphicsRootShaderResourceView(2, record_va);
                        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                            BufferLocation: index_va,
                            SizeInBytes: (index_bytes * u64::from(count)) as u32,
                            Format: DXGI_FORMAT_R32_UINT,
                        }));
                        list.DrawIndexedInstanced(shape.indices_of(count) as u32, 1, 0, 0, 0);
                    }
                }
                Ok(())
            })
            .expect("the emulated picture")
        }

        fn graphics(
            host: &Host,
            root: &ID3D12RootSignature,
            vs: &HostShader,
            gs: Option<&[u8]>,
            ps: &HostShader,
        ) -> ID3D12PipelineState {
            let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                // SAFETY: a borrowed pointer the descriptor never releases.
                pRootSignature: unsafe { std::mem::transmute_copy(root) },
                VS: code(&vs.dxil),
                PS: code(&ps.dxil),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            if let Some(gs) = gs {
                desc.GS = code(gs);
            }
            desc.RTVFormats[0] = DXGI_FORMAT_R32G32B32A32_FLOAT;
            for rt in &mut desc.BlendState.RenderTarget {
                rt.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            }
            // SAFETY: the description points at live data.
            unsafe { host.device.CreateGraphicsPipelineState(&desc) }.expect("graphics pipeline")
        }

        fn covered(picture: &Picture) -> usize {
            picture.iter().filter(|t| **t != [0; 4]).count()
        }

        /// The first texels that differ, for a failure's text.
        fn differ(a: &Picture, b: &Picture) -> Vec<String> {
            let texel = |t: [u32; 4]| t.map(f32::from_bits);
            (0..a.len())
                .filter(|&i| a[i] != b[i])
                .take(4)
                .map(|i| format!("({}, {}): {:?} and {:?}", i as u32 % SIZE, i as u32 / SIZE, texel(a[i]), texel(b[i])))
                .collect()
        }

        /// A short name of a picture's bits, to compare runs on different devices.
        fn name(picture: &Picture) -> String {
            let bytes: Vec<u8> = picture.iter().flatten().flat_map(|d| d.to_le_bytes()).collect();
            blake3::hash(&bytes).to_hex()[..16].to_owned()
        }

        /// Every program draws the same texels, bit for bit, natively and through the
        /// emulation. Without mesh shaders on the device the emulated pictures are still
        /// drawn, checked for what they cover, and named.
        #[test]
        fn a_mesh_program_draws_the_same_picture_natively_and_emulated() {
            let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let host = match device() {
                Ok(host) => host,
                Err(e) => {
                    eprintln!("no SM 6.6 device ({e}); skipped");
                    return;
                }
            };
            let natively = has_mesh_shaders(&host);
            if !natively {
                eprintln!("no mesh shaders on the device: nothing to compare with");
            }
            let kind = |dynamic, shrink, per_primitive, shared_memory| Kind { dynamic, shrink, per_primitive, shared_memory };
            let draw = |groups, user| Draw { groups, user };
            let whole = Way::default();
            let few = [LANES, 7, 0, 100f32.to_bits()];
            let none = [LANES, 0, 0, 200f32.to_bits()];
            let culls = [LANES, PRIMITIVES, 0x8000_0000, 300f32.to_bits()];
            // (the cells of the grid each scene touches)
            let scenes: [(&str, Kind, Pixel, Vec<Draw>, Way, usize); 14] = [
                ("fixed counts", kind(false, false, false, false), Pixel::Colour, vec![full(1)], whole, 16),
                ("four groups", kind(false, false, false, false), Pixel::Colour, vec![full(4)], whole, 64),
                ("dynamic counts", kind(true, false, false, false), Pixel::Colour, vec![draw(2, few)], whole, 8),
                ("counts by group", kind(true, true, false, false), Pixel::Colour, vec![full(4)], whole, 30),
                ("no primitives", kind(true, false, false, false), Pixel::Colour, vec![draw(4, none)], whole, 0),
                ("culled primitives", kind(false, false, false, false), Pixel::Colour, vec![draw(4, culls)], whole, 64),
                ("per primitive", kind(false, false, true, false), Pixel::Facet, vec![full(3)], whole, 48),
                (
                    "per primitive, dynamic and culled",
                    kind(true, true, true, false),
                    Pixel::Facet,
                    vec![draw(4, culls)],
                    whole,
                    30,
                ),
                ("per primitive, not read", kind(false, false, true, false), Pixel::Colour, vec![full(3)], whole, 48),
                ("shared memory", kind(true, false, false, true), Pixel::Colour, vec![full(4)], whole, 64),
                ("many groups", kind(true, false, false, false), Pixel::Colour, vec![full(301)], whole, 64),
                (
                    "many groups in pieces",
                    kind(true, false, false, false),
                    Pixel::Colour,
                    vec![full(301)],
                    Way { chunk: Some(64), ..whole },
                    64,
                ),
                (
                    "several draws",
                    kind(true, false, false, false),
                    Pixel::Colour,
                    vec![full(4), draw(4, few), draw(2, none), draw(2, culls), draw(0, few), draw(1, few)],
                    whole,
                    64,
                ),
                (
                    "several draws, per primitive",
                    kind(true, false, true, false),
                    Pixel::Facet,
                    vec![full(4), draw(4, few), draw(2, none), draw(2, culls)],
                    Way { chunk: Some(2), ..whole },
                    64,
                ),
            ];
            for (what, kind, ps, draws, way, cells) in scenes {
                let got = emulated(&host, kind, ps, &draws, way);
                let texels = covered(&got);
                eprintln!("{what}: {texels} texels, picture {}", name(&got));
                // a cell is 8 by 8 texels, of which a quad covers 7 by 7
                assert!(texels <= cells * 49, "{what}: {texels} texels of {cells} cells");
                assert!(texels >= cells * 49 / 2, "{what}: {texels} texels of {cells} cells");
                if draws.len() > 1 {
                    // the tints of the draws whose texels stay visible
                    let has = |tint: f32| got.iter().any(|t| (tint..tint + 70.0).contains(&f32::from_bits(t[2])));
                    assert!(has(0.0) && has(100.0) && has(300.0), "{what}: every draw shows");
                    assert!(!has(200.0), "{what}: a draw of no primitives shows");
                }
                if natively {
                    let want = native(&host, kind, ps, &draws);
                    assert!(got == want, "{what}: emulated and native differ at {:?}", differ(&got, &want));
                }
            }
        }

        /// The colour weighed with emulated barycentrics is the one the rasterizer
        /// interpolates, with the weights from the vertex stage and from the geometry stage.
        #[test]
        fn emulated_barycentrics_behind_an_emulated_mesh_program_weigh_as_the_rasterizer() {
            let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let host = match device() {
                Ok(host) => host,
                Err(e) => {
                    eprintln!("no SM 6.6 device ({e}); skipped");
                    return;
                }
            };
            let kind = Kind { dynamic: true, ..Kind::default() };
            let draws = [Draw { groups: 4, user: [LANES, PRIMITIVES, 0x8000_0000, 0] }];
            let want = if has_mesh_shaders(&host) {
                native(&host, kind, Pixel::Colour, &draws)
            } else {
                eprintln!("no mesh shaders on the device: compared with the emulated colour");
                emulated(&host, kind, Pixel::Colour, &draws, Way::default())
            };
            for geometry_stage in [false, true] {
                let way = Way { geometry_stage, ..Way::default() };
                let got = emulated(&host, kind, Pixel::Weighed, &draws, way);
                assert_eq!(covered(&got), covered(&want), "geometry stage {geometry_stage}");
                for (i, (g, w)) in got.iter().zip(&want).enumerate() {
                    for (g, w) in g.map(f32::from_bits).into_iter().zip(w.map(f32::from_bits)) {
                        assert!(
                            (g - w).abs() <= 1e-4 * w.abs().max(1.0),
                            "geometry stage {geometry_stage}, texel {i}: {g} and {w}"
                        );
                    }
                }
            }
        }
    }
}
