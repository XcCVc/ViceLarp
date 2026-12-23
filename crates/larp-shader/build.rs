//! `source_digests.rs` in `OUT_DIR`: the digests of the translator's sources as the shader
//! cache keys on them (`src_hash.rs`), without comments, doc comments and `#[cfg(test)]` items:
//! [`CORE`] in order (`larp_shader::sources_digest`, the translator part of every key) and each
//! of [`SCOPED`] (the per-program keys of `emit::rules_for`). A comment or test edit then keeps
//! the translations on disk. And [`MESH_EMULATION`]'s, of the code the others leave out
//! (`larp_shader::mesh_emulation_digest`). The lists name the files of `larp_shader::sources`,
//! `scoped_sources` and `mesh_emulation_sources` in their order: `tests/source_digests.rs` fails
//! where they part.

#[path = "src_hash.rs"]
mod src_hash;

use std::fmt::Write as _;
use std::path::Path;

/// `larp_shader::sources`, in its order.
const CORE: &[&str] = &[
    "bvh.rs",
    "dxbc.rs",
    "dxil.rs",
    "emit/bitcode.rs",
    "emit/bitcode/opt.rs",
    "emit/bitcode/opt/guarded_facts.rs",
    "emit/by_hash.rs",
    "emit/container.rs",
    "emit/halves.rs",
    "emit/lower.rs",
    "emit/lower/dot.rs",
    "emit/made.rs",
    "emit/mod.rs",
    "emit/sampler.rs",
    "emit/shader.rs",
    "emit/sites.rs",
    "emit/threading.rs",
    "emit/wave.rs",
    "gfx10/fields.rs",
    "gfx10/mod.rs",
    "gfx10/opcodes.rs",
    "gfx10/sp3.rs",
    "io.rs",
    "ir.rs",
    "lib.rs",
    "native.rs",
    "resource.rs",
    "scope.rs",
    "spill.rs",
    "structure.rs",
];

/// `larp_shader::scoped_sources`, in its order, with the constant each digest is named by.
const SCOPED: &[(&str, &str)] = &[
    ("SCOPED_ALIKE", "emit/alike.rs"),
    ("SCOPED_OWN_BITS", "emit/own_bits.rs"),
    ("SCOPED_RAYQUERY", "emit/rayquery.rs"),
    ("SCOPED_SITES_PLAN", "emit/sites/plan.rs"),
    ("SCOPED_PAIRS", "emit/bitcode/pairs.rs"),
    ("SCOPED_INTERSECT", "emit/intersect.rs"),
    ("SCOPED_PERM", "emit/lower/perm.rs"),
    ("SCOPED_COUNTED", "emit/counted.rs"),
];

/// `larp_shader::mesh_emulation_sources`, in its order.
const MESH_EMULATION: &[&str] = &["emit/mesh_cs.rs", "emit/mesh_vs.rs", "emit/bitcode/idle.rs"];

fn read(src: &Path, file: &str) -> String {
    std::fs::read_to_string(src.join(file)).unwrap_or_else(|e| panic!("larp-shader source src/{file}: {e}"))
}

fn array(out: &mut String, name: &str, digest: &[u8; 32]) {
    let _ = writeln!(out, "pub(crate) const {name}: [u8; 32] = {digest:?};");
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=src_hash.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let core: Vec<String> = CORE.iter().map(|f| read(&src, f)).collect();
    let mut out = String::new();
    array(&mut out, "CORE", &src_hash::digest_all(core.iter().map(String::as_str)));
    let gated: Vec<String> = MESH_EMULATION.iter().map(|f| read(&src, f)).collect();
    let gated = core.iter().chain(&gated).map(String::as_str);
    array(&mut out, "MESH_EMULATION", &src_hash::digest_gated(gated));
    for (name, file) in SCOPED {
        array(&mut out, name, &src_hash::digest_one(&read(&src, file)));
    }
    let _ = writeln!(out, "pub(crate) const SCOPED_ALL: [[u8; 32]; {}] = [", SCOPED.len());
    for (name, _) in SCOPED {
        let _ = writeln!(out, "    {name},");
    }
    let _ = writeln!(out, "];");
    let dest = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("source_digests.rs");
    std::fs::write(dest, out).expect("source_digests.rs written");
}
