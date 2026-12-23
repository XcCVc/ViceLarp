//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

/// `eprintln!` for this crate without the standard one's panic when the
/// write fails (a closed pipe, a full disk): this crate runs in the
/// title's process, where that panic ends the game. As `larp_core::out`,
/// which this crate does not depend on. Defined before the modules.
/// (Tests keep the standard one, whose lines the test harness captures.)
#[cfg(not(test))]
#[allow(unused_macros)]
macro_rules! eprintln {
    ($($line:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stderr().lock(), $($line)*);
    }};
}

/// Runs its body only while mesh shaders are emulated ([`emit::mesh_emulated`]: a graphics card
/// without them). The shader cache's key leaves these out (`src_hash.rs` `GATED`), so nothing
/// that runs without that switch may go in here; the emulation's own translations are keyed by
/// them too ([`mesh_emulation_digest`]). Always with braces: other forms stay in the key.
macro_rules! when_mesh_emulated {
    ($($body:tt)*) => {
        if $crate::emit::mesh_emulated() {
            $($body)*
        }
    };
}

/// Items only [`when_mesh_emulated`] bodies and the host's mesh fallback name; no part of the
/// shader cache's key either.
macro_rules! mesh_emulation_items {
    ($($item:item)*) => { $($item)* };
}

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub(crate) mod scope;
pub mod spill;
pub mod structure;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// Subsystem sources included per-program via [`emit::rules_for`] rather than
/// hashing them into every shader's global key (`emit/rayquery.rs` and
/// `emit/sites/plan.rs` for inline ray-query sites, `emit/alike.rs` for
/// `by_hash::ALIKE`, `emit/own_bits.rs` for wave64 CS > 32 threads on wave32
/// hosts, `emit/bitcode/pairs.rs` for `Rule::LanePairs` and for a one-wave
/// wave64 CS with a loop on wave32 hosts, `emit/intersect.rs`
/// for BVH ray-intersection opcodes, `emit/lower/perm.rs` for `v_perm_b32` /
/// `v_movrel*`, and `emit/counted.rs` for shaders with backward branches).
pub(crate) const SCOPED_ALIKE: &str = include_str!("emit/alike.rs");
pub(crate) const SCOPED_OWN_BITS: &str = include_str!("emit/own_bits.rs");
pub(crate) const SCOPED_RAYQUERY: &str = include_str!("emit/rayquery.rs");
pub(crate) const SCOPED_SITES_PLAN: &str = include_str!("emit/sites/plan.rs");
pub(crate) const SCOPED_PAIRS: &str = include_str!("emit/bitcode/pairs.rs");
pub(crate) const SCOPED_INTERSECT: &str = include_str!("emit/intersect.rs");
pub(crate) const SCOPED_PERM: &str = include_str!("emit/lower/perm.rs");
pub(crate) const SCOPED_COUNTED: &str = include_str!("emit/counted.rs");
const RECT_SOURCE: &str = include_str!("emit/rect.rs");

/// The digests `build.rs` made of [`sources`] and of each of [`scoped_sources`]
/// without comments, doc comments and `#[cfg(test)]` items (`src_hash.rs`).
pub(crate) mod source_digests {
    include!(concat!(env!("OUT_DIR"), "/source_digests.rs"));
}

/// The digest of [`sources`] in their order, without comments, doc comments and
/// `#[cfg(test)]` items: by it translations kept on disk tell whether this
/// translator made them (`larp-gpu` `shader_cache`). A rebuild that changed only
/// those parts keeps them, where keying the files' bytes translated every program
/// again after a comment edit (larp-amd 3be4257: some 24,000 programs, about 5
/// minutes).
pub fn sources_digest() -> &'static [u8; 32] {
    &source_digests::CORE
}

/// The digests of [`scoped_sources`], in their order, as [`emit::rules_for`] keys
/// them (see [`sources_digest`]).
pub fn scoped_digests() -> &'static [[u8; 32]] {
    &source_digests::SCOPED_ALL
}

/// The translator's core sources (their key is [`sources_digest`]): a rebuild
/// that changed no file here keeps the translations on disk (the fork larp-amd,
/// 4436f8f1).
///
/// Excluded here (all verified in `tests/sources.rs`):
/// - Data files of rules by hash (`emit/by_hash/*.rs`, `emit/sites/table.rs`):
///   keyed per program via [`emit::rules_for`].
/// - Scoped subsystem implementations ([`scoped_sources`]): keyed per matching
///   program inside [`emit::rules_for`].
/// - Auxiliary/test/non-translator sources ([`aux_sources`]): never executed
///   by [`emit::translate`] or [`emit::translate_quad_masked`].
pub fn sources() -> &'static [&'static str] {
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/bitcode/opt/guarded_facts.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/container.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/lower.rs"),
        include_str!("emit/lower/dot.rs"),
        include_str!("emit/made.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("scope.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
    ]
}

/// Optional translation subsystems hashed per-program in [`emit::rules_for`]
/// rather than globally in [`sources`].
pub fn scoped_sources() -> &'static [&'static str] {
    &[
        SCOPED_ALIKE,
        SCOPED_OWN_BITS,
        SCOPED_RAYQUERY,
        SCOPED_SITES_PLAN,
        SCOPED_PAIRS,
        SCOPED_INTERSECT,
        SCOPED_PERM,
        SCOPED_COUNTED,
    ]
}

/// Crate source files outside shader translation (`emit::translate` /
/// `emit::translate_quad_masked`): offline tests, host D3D12 test runner,
/// DXIL validator wrapper, the synthetic geometry shaders `rect_list_gs` and
/// `barycentric_gs`, the translations of `emit/partial_wave_tests.rs`, and
/// `ir.rs`'s tests (`ir/tests.rs`, compiled by tests only).
pub fn aux_sources() -> &'static [&'static str] {
    &[
        include_str!("emit/bary_gs.rs"),
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/partial_wave_tests.rs"),
        RECT_SOURCE,
        include_str!("emit/tail_tests.rs"),
        include_str!("emit/validator.rs"),
        include_str!("ir/tests.rs"),
    ]
}

mesh_emulation_items! {
    /// The sources of the mesh emulation alone: a mesh program as a compute program
    /// (`emit/mesh_cs.rs`) and the vertex stage that reads what it stored (`emit/mesh_vs.rs`);
    /// and compute programs on such a card's waves of 64 lanes (`emit/bitcode/idle.rs`).
    pub fn mesh_emulation_sources() -> &'static [&'static str] {
        &[
            include_str!("emit/mesh_cs.rs"),
            include_str!("emit/mesh_vs.rs"),
            include_str!("emit/bitcode/idle.rs"),
        ]
    }

    /// The emulation's sources no translation runs: the programs its tests draw, and the test
    /// that the other programs keep their bytes. Listed here, not in [`aux_sources`], whose list
    /// is part of every key.
    pub fn mesh_emulation_test_sources() -> &'static [&'static str] {
        &[include_str!("emit/mesh_programs.rs"), include_str!("emit/mesh_same_bytes_tests.rs")]
    }

    /// The digest of the core sources with the code [`when_mesh_emulated`] holds, and of
    /// [`mesh_emulation_sources`]: the part of a translation's key only that mode has.
    pub fn mesh_emulation_digest() -> &'static [u8; 32] {
        &source_digests::MESH_EMULATION
    }
}

/// The synthetic rectangle-list geometry shader's source (`emit/rect.rs`):
/// pipeline creation adds it to a pipeline drawing rectangles, so the warm
/// manifest keys only those pipelines by it (`larp-gpu`
/// `pipeline::manifest::entry_scope`). The translator's other inputs reach
/// the warm manifest through [`sources`] and, per program,
/// [`emit::rules_for`].
pub fn rect_source() -> &'static str {
    RECT_SOURCE
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with.
pub const SWITCHES: &[&str] = &[
    "LARP_BVH_FENCES",
    "LARP_COHERENT_VIEWS",
    "LARP_DEFER_DISCARDS",
    "LARP_GROUP_SYNC",
    "LARP_HEAP_FIRST_LANE",
    "LARP_HOST_WAVE",
    "LARP_JOIN_EDGES",
    "LARP_LOOP_EXIT",
    "LARP_LOOP_REPORT",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_PS_KEEP_WATERFALL",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_SHADER_OPT",
];
