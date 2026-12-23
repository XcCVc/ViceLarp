//! A mesh program as a compute program, for a graphics card without mesh shaders
//! (`mesh_emulated`): the same program with the same thread group, whose mesh outputs are
//! stores to two raw buffers of the host's. A draw is then a dispatch of it, followed by an
//! indexed draw whose vertex stage reads the buffers (`mesh_vs.rs`).
//!
//! A mesh lane writes its own vertex and its own primitive and no others (lane n: vertex n,
//! primitive n), so a group fills at most one of each a lane, and what the declared maxima
//! have past the lanes is never written. The buffers hold, for the groups of a dispatch in
//! their order (`g` a group's number in the dispatch, x alone):
//!
//! * [`SLOT_MESH_RECORDS`]: [`MeshShape::records`] records a group, record
//!   `g * records + n` the one of lane n: the corners of primitive n (a dword:
//!   the three vertices' numbers in the group and n, eight bits each), then the columns of
//!   vertex n's outputs and of primitive n's, each a dword, in the order of the signatures.
//! * [`SLOT_MESH_INDICES`]: a list of 32-bit indices, three for each of the
//!   [`MeshShape::primitives`] primitives a group. The host draws all of them; a primitive
//!   the program culls, or does not allocate, has three equal ones.
//!
//! The lowest bit of the host's dword [`USER_MESH_OUTPUT`] says what an index is. 0: the
//! number of the corner's vertex record, which corners of several primitives share, so the
//! card runs the vertex stage once for them. 1: the primitive's record number times 4 plus the
//! corner's (0 to 2; 3 throughout in a primitive that is not drawn), for a vertex stage that
//! writes what differs by primitive or by corner.
//!
//! The bits above it, unless they are 0, are the number of the dword of the record buffer
//! where the dispatch's header lies: the number of its first record, then of its first index,
//! both counted from where the buffers begin. So the card itself may choose the place of a
//! dispatch whose groups the host does not know. Without a header both are 0.
//!
//! The container keeps what the vertex stage needs to know of the records in a private part
//! ([`Layout`]).
//!
//! Every use in the translator's core sources is behind `when_mesh_emulated!`.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use super::bitcode::{Attr, Bin, Cast, V, pred};
use super::container::SigElement;
use super::shader::Shader;
use crate::ShaderError;
use crate::dxbc::{Container, FourCC, u32_at};

/// The root UAV `u<SLOT_MESH_RECORDS>` in `ROOT_CBV_SPACE` of a mesh program translated to
/// compute, and the root SRV of the same number of the vertex stage that reads what it
/// stored: the records of one dispatch, from the first one on.
pub const SLOT_MESH_RECORDS: u8 = 247;
/// The root UAV `u<SLOT_MESH_INDICES>` of such a program: the dispatch's index list.
pub const SLOT_MESH_INDICES: u8 = 246;
/// `RootType::Other` code of a user-data dword the host sets for such a program: what its
/// indices are, and where its header is (the module's text).
pub const USER_MESH_OUTPUT: u32 = 0x10b;

/// The corner number of every index of a primitive that is not drawn, where indices name
/// corners.
pub(super) const NOT_DRAWN: u32 = 3;

static EMULATED: AtomicBool = AtomicBool::new(false);

#[cfg(any(test, feature = "host"))]
thread_local! {
    /// For tests on this thread: whether mesh programs become compute programs, whatever
    /// [`set_emulate_mesh`] said.
    pub(crate) static TEST_EMULATE_MESH: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// The same for [`set_views_unordered`].
    pub(crate) static TEST_VIEWS_UNORDERED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// The same for [`set_waves_of_64_only`].
    pub(crate) static TEST_WAVES_OF_64_ONLY: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Tells the translator that the host has no mesh shaders: mesh programs translated from now
/// on are compute programs that store what they would have output.
pub fn set_emulate_mesh(on: bool) {
    EMULATED.store(on, Ordering::Relaxed);
}

/// Whether mesh programs are translated to compute programs ([`set_emulate_mesh`]).
pub fn mesh_emulated() -> bool {
    #[cfg(any(test, feature = "host"))]
    if let Some(on) = TEST_EMULATE_MESH.get() {
        return on;
    }
    EMULATED.load(Ordering::Relaxed)
}

static VIEWS_UNORDERED: AtomicBool = AtomicBool::new(false);

/// Tells the translator that a host without mesh shaders has no rasterizer ordered views
/// either: it would refuse the pipelines of programs that declare some
/// (`by_hash::ORDERED_VIEWS`), so none does. Their overlapping fragments then come in any order.
pub fn set_views_unordered(on: bool) {
    VIEWS_UNORDERED.store(on, Ordering::Relaxed);
}

/// What [`set_views_unordered`] said; counts only while [`mesh_emulated`].
pub fn views_unordered() -> bool {
    #[cfg(any(test, feature = "host"))]
    if let Some(on) = TEST_VIEWS_UNORDERED.get() {
        return on;
    }
    VIEWS_UNORDERED.load(Ordering::Relaxed)
}

static WAVES_OF_64_ONLY: AtomicBool = AtomicBool::new(false);

/// Tells the translator that a host without mesh shaders runs waves of 64 lanes and no others
/// (AMD's cards before RDNA): it would refuse the pipelines of compute programs that declare
/// `WaveSize(32)`, so those run in the lower half of a wave (`bitcode/idle.rs`).
pub fn set_waves_of_64_only(on: bool) {
    WAVES_OF_64_ONLY.store(on, Ordering::Relaxed);
}

/// What [`set_waves_of_64_only`] said; counts only while [`mesh_emulated`].
pub fn waves_of_64_only() -> bool {
    #[cfg(any(test, feature = "host"))]
    if let Some(on) = TEST_WAVES_OF_64_ONLY.get() {
        return on;
    }
    WAVES_OF_64_ONLY.load(Ordering::Relaxed)
}

/// What a group of such a program stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshShape {
    /// Records a group.
    pub records: u32,
    /// Bytes of a record.
    pub record_bytes: u32,
    /// Primitives a group, each three indices of four bytes.
    pub primitives: u32,
}

impl MeshShape {
    /// The bytes of the records of `groups` groups.
    pub fn record_bytes_of(&self, groups: u32) -> u64 {
        u64::from(groups) * u64::from(self.records) * u64::from(self.record_bytes)
    }

    /// The indices of `groups` groups.
    pub fn indices_of(&self, groups: u32) -> u64 {
        u64::from(groups) * u64::from(self.primitives) * 3
    }
}

/// Where the columns of an output lie in a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Field {
    pub element: SigElement,
    /// The dword of its first column.
    pub at: u32,
}

/// What the vertex stage reads of a translated mesh program: its records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Layout {
    pub records: u32,
    pub primitives: u32,
    /// Dwords of a record.
    pub dwords: u32,
    pub vertex: Vec<Field>,
    pub primitive: Vec<Field>,
}

/// The dwords of the corners before a record's outputs.
const HEAD: u32 = 1;
/// The private part's first dword: this layout's mark and version.
const MARK: u32 = 0x4d43_5301;
/// A container's private data: D3D12 leaves it alone.
pub(super) const PRIVATE: &[u8; 4] = b"PRIV";

impl Layout {
    fn new(records: u32, primitives: u32, vertex: &[SigElement], primitive: &[SigElement]) -> Self {
        let mut at = HEAD;
        let mut fields = |els: &[SigElement]| {
            els.iter()
                .map(|e| {
                    let field = Field { element: e.clone(), at };
                    at += u32::from(e.cols);
                    field
                })
                .collect::<Vec<_>>()
        };
        let (vertex, primitive) = (fields(vertex), fields(primitive));
        Layout { records, primitives, dwords: at, vertex, primitive }
    }

    fn write(&self) -> Vec<u8> {
        let mut words = vec![
            MARK,
            self.records,
            self.primitives,
            self.dwords,
            self.vertex.len() as u32,
            self.primitive.len() as u32,
        ];
        for f in self.vertex.iter().chain(&self.primitive) {
            let e = &f.element;
            words.extend([
                f.at,
                e.index,
                u32::from_le_bytes([e.kind, e.comp, e.col, e.cols]),
                u32::from(e.usage),
                e.row.unwrap_or(u32::MAX),
                e.name.len() as u32,
            ]);
            let mut name = e.name.as_bytes().to_vec();
            name.resize(name.len().next_multiple_of(4), 0);
            words.extend(name.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)));
        }
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    /// The layout a translated mesh program's container keeps.
    pub(super) fn read(dxil: &[u8]) -> Result<Self, ShaderError> {
        let c = Container::parse(dxil)?;
        let part = c
            .part(FourCC(*PRIVATE))
            .ok_or(ShaderError::Malformed("not a mesh program translated to compute"))?
            .data;
        if u32_at(part, 0)? != MARK {
            return Err(ShaderError::Malformed("a mesh program's records of another build"));
        }
        let mut at = 24;
        let mut fields = |count: u32| -> Result<Vec<Field>, ShaderError> {
            (0..count)
                .map(|_| {
                    let word = |k: usize| u32_at(part, at + 4 * k);
                    let [kind, comp, col, cols] = word(2)?.to_le_bytes();
                    let len = word(5)? as usize;
                    let name = part
                        .get(at + 24..)
                        .and_then(|rest| rest.get(..len))
                        .ok_or(ShaderError::Malformed("a mesh output's name out of bounds"))?;
                    let row = word(4)?;
                    let field = Field {
                        element: SigElement {
                            name: String::from_utf8_lossy(name).into_owned(),
                            index: word(1)?,
                            kind,
                            comp,
                            interp: 0,
                            row: (row != u32::MAX).then_some(row),
                            col,
                            cols,
                            usage: word(3)? as u8,
                            half: false,
                        },
                        at: word(0)?,
                    };
                    at += 24 + len.next_multiple_of(4);
                    Ok(field)
                })
                .collect()
        };
        let (vertex, primitive) = (fields(u32_at(part, 16)?)?, fields(u32_at(part, 20)?)?);
        Ok(Layout {
            records: u32_at(part, 4)?,
            primitives: u32_at(part, 8)?,
            dwords: u32_at(part, 12)?,
            vertex,
            primitive,
        })
    }
}

/// What a group of the translated mesh program `dxil` stores; `None` for any other program.
pub fn mesh_shape(dxil: &[u8]) -> Option<MeshShape> {
    let l = Layout::read(dxil).ok()?;
    Some(MeshShape { records: l.records, record_bytes: 4 * l.dwords, primitives: l.primitives })
}

/// A program between [`begin`] and [`finish`].
struct Program {
    layout: Layout,
    records: V,
    indices: V,
    /// This lane's number in the group.
    lane: V,
    /// The number of the group's first record, and of this lane's.
    first: V,
    record: V,
    /// The byte offsets of this lane's record and of its primitive's indices.
    record_at: V,
    indices_at: V,
    /// Whether indices name corners ([`USER_MESH_OUTPUT`]).
    corners: V,
    /// The columns of the export being lowered, by their dword in the record.
    pending: Vec<(u32, V)>,
}

thread_local! {
    static PROGRAM: RefCell<Option<Program>> = const { RefCell::new(None) };
    /// The private part of the program finished last ([`finish`]).
    static PART: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// Makes the mesh program `s` (its signatures and `Shader::mesh` set, the maxima no larger
/// than the lanes) one that stores: what every store needs, in the entry block. `lane` is the
/// lane's number in the group, `output` the host's dword [`USER_MESH_OUTPUT`].
pub(super) fn begin(s: &mut Shader, lane: V, output: V) {
    let mesh = s.mesh.expect("a mesh program");
    let layout = Layout::new(
        mesh.max_vertices.max(mesh.max_primitives),
        mesh.max_primitives,
        &s.outputs,
        &s.prims,
    );
    let records = s.root_uav_handle(SLOT_MESH_RECORDS);
    let indices = s.root_uav_handle(SLOT_MESH_INDICES);
    let e = s.entry;
    let x = s.m.i32(0);
    let group = s.op(e, "groupId.i32", Attr::ReadNone, s.t.i32, 94, &[x]);
    let mut scaled = |a: V, by: u32| {
        let by = s.m.i32(by);
        s.m.bin(e, Bin::Mul, a, by)
    };
    let first = scaled(group, layout.records);
    let first_primitive = scaled(group, layout.primitives);
    let (zero, one, two) = (s.m.i32(0), s.m.i32(1), s.m.i32(2));
    let corners = s.m.bin(e, Bin::And, output, one);
    // The header's byte. (Without one the load is of the buffer's first dwords, unused.)
    let header_at = s.m.bin(e, Bin::LShr, output, one);
    let header_at = s.m.bin(e, Bin::Shl, header_at, two);
    let header = s.raw_buffer_load_i32(e, records, header_at, 3, 4, true);
    let has_header = s.m.cmp(e, pred::NE, header_at, zero);
    let [first_record, first_index] = [0, 1].map(|k| {
        let v = s.m.extract(e, header, k);
        s.m.select(e, has_header, v, zero)
    });
    let first = s.m.bin(e, Bin::Add, first, first_record);
    let record = s.m.bin(e, Bin::Add, first, lane);
    let primitive = s.m.bin(e, Bin::Add, first_primitive, lane);
    let (record_size, triangle_size) = (s.m.i32(4 * layout.dwords), s.m.i32(12));
    let record_at = s.m.bin(e, Bin::Mul, record, record_size);
    let indices_at = s.m.bin(e, Bin::Mul, primitive, triangle_size);
    let list_at = s.m.bin(e, Bin::Shl, first_index, two);
    let indices_at = s.m.bin(e, Bin::Add, indices_at, list_at);
    let corners = s.m.cmp(e, pred::NE, corners, zero);
    PROGRAM.replace(Some(Program {
        layout,
        records,
        indices,
        lane,
        first,
        record,
        record_at,
        indices_at,
        corners,
        pending: Vec::new(),
    }));
}

/// The mesh output operation `opcode` of the program being lowered as stores; `None` for
/// every other operation. The vertex and primitive counts store nothing: what is drawn is
/// what [`no_triangle`] was not stored for.
pub(super) fn operation(s: &mut Shader, block: usize, opcode: u32, args: &[V]) -> Option<V> {
    match opcode {
        // SetMeshOutputCounts
        168 => Some(s.m.i32(0)),
        // EmitIndices: the primitive (always the lane's own), then its vertices
        169 => {
            let [a, b, c] = [args[1], args[2], args[3]];
            Some(if a == b && b == c {
                no_triangle(s, block)
            } else {
                triangle(s, block, [a, b, c])
            })
        }
        _ => None,
    }
}

fn with<R>(f: impl FnOnce(&mut Program) -> R) -> R {
    PROGRAM.with_borrow_mut(|p| f(p.as_mut().expect("a mesh program begun")))
}

/// Stores this lane's primitive as one that is not drawn.
pub(super) fn no_triangle(s: &mut Shader, block: usize) -> V {
    let (indices, at, corners) = with(|p| (p.indices, p.indices_at, p.corners));
    let (not_drawn, first) = (s.m.i32(NOT_DRAWN), s.m.i32(0));
    let i = s.m.select(block, corners, not_drawn, first);
    s.mesh_store(block, indices, at, &[i, i, i])
}

/// Stores this lane's primitive: the group's vertices `corners`, all three equal (the
/// lowering's form of a culled primitive) for one that is not drawn.
fn triangle(s: &mut Shader, block: usize, of: [V; 3]) -> V {
    let (records, indices, record_at, indices_at) =
        with(|p| (p.records, p.indices, p.record_at, p.indices_at));
    let (lane, first, record, corners) = with(|p| (p.lane, p.first, p.record, p.corners));
    // the primitive's corners, for a vertex stage that starts from the primitive
    let mut head = of[0];
    for (k, v) in [(1, of[1]), (2, of[2]), (3, lane)] {
        let by = s.m.i32(8 * k);
        let v = s.m.bin(block, Bin::Shl, v, by);
        head = s.m.bin(block, Bin::Or, head, v);
    }
    s.mesh_store(block, records, record_at, &[head]);
    let same = s.m.cmp(block, pred::EQ, of[0], of[1]);
    let same_too = s.m.cmp(block, pred::EQ, of[1], of[2]);
    let culled = s.m.bin(block, Bin::And, same, same_too);
    let two = s.m.i32(2);
    let not_drawn = s.m.i32(NOT_DRAWN);
    let own = s.m.bin(block, Bin::Shl, record, two);
    let mut out = [own; 3];
    for (k, i) in out.iter_mut().enumerate() {
        let vertex = s.m.bin(block, Bin::Add, first, of[k]);
        let number = s.m.i32(k as u32);
        let corner = s.m.bin(block, Bin::Or, own, number);
        let corner = s.m.select(block, culled, not_drawn, corner);
        *i = s.m.select(block, corners, corner, vertex);
    }
    s.mesh_store(block, indices, indices_at, &out)
}

/// Column `col` (from the element's first) of this lane's vertex output `id`, or of its
/// primitive output, of the export being lowered: stored by [`flush`].
pub(super) fn output(s: &mut Shader, block: usize, primitive: bool, id: usize, col: u8, value: V) {
    let value = if s.m.type_of(value) == s.t.f32 {
        s.m.cast(block, Cast::Bitcast, value, s.t.i32)
    } else {
        value
    };
    with(|p| {
        let fields = if primitive { &p.layout.primitive } else { &p.layout.vertex };
        let at = fields[id].at + u32::from(col);
        p.pending.push((at, value));
    });
}

/// Stores the columns [`output`] was given since the last call, neighbours together.
pub(super) fn flush(s: &mut Shader, block: usize) {
    let (records, record_at, mut pending) =
        with(|p| (p.records, p.record_at, std::mem::take(&mut p.pending)));
    // (stable: of two values for one column the later one stays the later store)
    pending.sort_by_key(|&(at, _)| at);
    let mut rest = &pending[..];
    while let Some(&(at, _)) = rest.first() {
        let run = (1..rest.len().min(4))
            .find(|&k| rest[k].0 != at + k as u32)
            .unwrap_or(rest.len().min(4));
        let offset = s.m.i32(4 * at);
        let to = s.m.bin(block, Bin::Add, record_at, offset);
        let values: Vec<V> = rest[..run].iter().map(|&(_, v)| v).collect();
        s.mesh_store(block, records, to, &values);
        rest = &rest[run..];
    }
}

/// Ends the program: from here on `s` is a compute program without signatures, and
/// [`take_part`] gives what its container keeps of the outputs.
pub(super) fn finish(s: &mut Shader) {
    if s.mesh.is_none() {
        return;
    }
    let Some(mut p) = PROGRAM.take() else {
        return;
    };
    for (f, e) in p.layout.vertex.iter_mut().zip(&s.outputs) {
        f.element.usage = e.usage;
    }
    for (f, e) in p.layout.primitive.iter_mut().zip(&s.prims) {
        f.element.usage = e.usage;
    }
    PART.replace(Some(p.layout.write()));
    s.mesh = None;
    s.outputs.clear();
    s.prims.clear();
}

/// The private part of the program [`finish`] ended, once.
pub(super) fn take_part() -> Option<Vec<u8>> {
    PART.take()
}
