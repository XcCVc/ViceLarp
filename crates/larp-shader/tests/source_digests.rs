//! The digests the shader cache keys on (`larp_shader::sources_digest`, `scoped_digests`,
//! made by `build.rs` with `src_hash.rs`): the build's lists are the files of `sources()` and
//! `scoped_sources()` in their order, every keyed file parses, and the canonical form drops
//! comments, doc comments, layout and `#[cfg(test)]` items but nothing a translation reads.
//! What only the mesh shader emulation runs (`src_hash::GATED`) is left out as well, and is in
//! `mesh_emulation_digest`, which only the keys made with the emulation on take.

#[path = "../src_hash.rs"]
mod src_hash;

use src_hash::canonical;

fn same(a: &str, b: &str) -> bool {
    canonical(a).expect("a parses") == canonical(b).expect("b parses")
}

#[test]
fn the_core_digest_is_that_of_sources_in_their_order() {
    assert_eq!(
        &src_hash::digest_all(larp_shader::sources().iter().copied()),
        larp_shader::sources_digest(),
        "build.rs's CORE list and lib.rs's sources() name different files or another order"
    );
}

#[test]
fn each_scoped_digest_is_that_of_its_source() {
    let texts = larp_shader::scoped_sources();
    let digests = larp_shader::scoped_digests();
    assert_eq!(texts.len(), digests.len(), "build.rs's SCOPED list and scoped_sources() differ in length");
    for (i, (text, digest)) in texts.iter().zip(digests).enumerate() {
        assert_eq!(&src_hash::digest_one(text), digest, "scoped source {i}: build.rs and scoped_sources() part");
    }
}

#[test]
fn the_emulation_digest_is_that_of_the_core_and_its_own_sources_with_the_gated_code() {
    let texts = larp_shader::sources().iter().chain(larp_shader::mesh_emulation_sources()).copied();
    assert_eq!(&src_hash::digest_gated(texts), larp_shader::mesh_emulation_digest());
}

/// The keys of a host with mesh shaders are those of a translator without the emulation: the
/// gated code, whatever it holds, does not reach the digest they take, and does reach the
/// emulation's own.
#[test]
fn gated_code_counts_in_the_emulation_digest_alone() {
    let plain = "fn f(x: u32) -> u32 { x + 1 }";
    let gated = [
        "fn f(x: u32) -> u32 { when_mesh_emulated! { return x; } x + 1 }",
        "fn f(x: u32) -> u32 { when_mesh_emulated! { if x > 2 { return 7; } } x + 1 }",
        "mesh_emulation_items! { mod a; pub fn b() {} } fn f(x: u32) -> u32 { x + 1 }",
        "macro_rules! when_mesh_emulated { ($($t:tt)*) => { $($t)* } } fn f(x: u32) -> u32 { x + 1 }",
    ];
    let mut digests = vec![src_hash::digest_gated([plain])];
    for text in gated {
        assert!(same(plain, text), "{text}");
        assert_eq!(src_hash::digest_all([plain]), src_hash::digest_all([text]), "{text}");
        digests.push(src_hash::digest_gated([text]));
    }
    digests.sort_unstable();
    digests.dedup();
    assert_eq!(digests.len(), gated.len() + 1, "each change of gated code gives another digest");
    // only those names, and only as macros
    assert!(!same(plain, "fn f(x: u32) -> u32 { when_other! { return x; } x + 1 }"));
    assert!(!same("fn f() { g(); }", "fn f() { when_mesh_emulated(); g(); }"));
}

/// `src/lib.rs`'s macros run gated code only behind the switch.
#[test]
fn gated_statements_run_only_where_mesh_shaders_are_emulated() {
    let lib = larp_shader::sources().iter().find(|s| s.contains("macro_rules! when_mesh_emulated")).expect("lib.rs");
    let at = lib.find("macro_rules! when_mesh_emulated").expect("the macro");
    let body: String = lib[at..].split("\n}").next().expect("its end").split_whitespace().collect();
    assert!(body.contains("if$crate::emit::mesh_emulated(){$($body)*}"), "{body}");
}

#[test]
fn every_keyed_file_parses() {
    for (i, text) in larp_shader::sources().iter().chain(larp_shader::scoped_sources()).enumerate() {
        if let Err(e) = canonical(text) {
            panic!("keyed source {i} does not parse, so any byte of it changes the key: {e}");
        }
    }
}

#[test]
fn comments_doc_comments_and_layout_do_not_count() {
    let plain = "fn f(x: u32) -> u32 { x + 1 }";
    assert!(same(plain, "// a line\nfn f(x: u32) -> u32 {\n    x + 1 // why\n}\n"));
    assert!(same(plain, "/// What f does.\nfn f(x: u32)\n  -> u32 { /* a /* nested */ note */ x + 1 }"));
    assert!(same(&format!("//! The module.\n{plain}"), plain));
    assert!(same("#[doc = \"said\"] fn f(x: u32) -> u32 { x + 1 }", plain));
}

#[test]
fn code_and_what_strings_hold_count() {
    let plain = "fn f(x: u32) -> u32 { x + 1 }";
    assert!(!same(plain, "fn f(x: u32) -> u32 { x + 2 }"));
    assert!(!same(plain, "fn f(x: u32) -> u32 { x - 1 }"));
    assert!(!same(plain, "fn f(x: u32) -> u32 { x + 1; x }"));
    // A comment's marks inside a string are the string's.
    assert!(!same(r#"const S: &str = "a // b";"#, r#"const S: &str = "a // c";"#));
    assert!(!same(r#"const S: &str = "/* a */";"#, r#"const S: &str = "";"#));
    assert!(!same("const S: &str = r#\"// a\"#;", "const S: &str = r#\"// b\"#;"));
    assert!(!same("const C: char = '/';", "const C: char = '*';"));
    assert!(!same("fn f(a: i32) -> i32 { a - -1 }", "fn f(a: i32) -> i32 { a - 1 }"));
}

#[test]
fn test_items_do_not_count_other_conditions_do() {
    let plain = "fn f() -> u32 { 1 }";
    assert!(same(plain, "fn f() -> u32 { 1 }\n#[cfg(test)]\nmod tests { #[test] fn t() { assert_eq!(super::f(), 1); } }"));
    assert!(same(plain, "fn f() -> u32 { 1 }\n#[cfg(test)]\nfn only_in_tests() -> u32 { 2 }"));
    assert!(same(
        "struct S; impl S { fn f() {} }",
        "struct S; impl S { fn f() {} #[cfg(test)] fn g() {} }"
    ));
    assert!(same(
        "trait T { fn f(); }",
        "trait T { fn f(); #[cfg(test)] fn g() {} }"
    ));
    assert!(same(
        "mod m { pub fn f() {} }",
        "mod m { pub fn f() {} #[cfg(test)] mod t {} }"
    ));
    // Only exactly `cfg(test)`: an item under another condition may be built for a run.
    assert!(!same(plain, "fn f() -> u32 { 1 }\n#[cfg(not(test))]\nfn g() {}"));
    assert!(!same(plain, "fn f() -> u32 { 1 }\n#[cfg(any(test, windows))]\nfn g() {}"));
    assert!(!same(plain, "fn f() -> u32 { 1 }\n#[cfg(windows)]\nfn g() {}"));
    // A test-only thread local beside code keeps the code in the key.
    assert!(!same(
        "fn f() -> u32 { 1 }\n#[cfg(test)]\nfn g() {}",
        "fn f() -> u32 { 2 }\n#[cfg(test)]\nfn g() {}"
    ));
}

#[test]
fn a_file_that_does_not_parse_counts_byte_for_byte() {
    assert!(canonical("fn f( {").is_err());
    assert_ne!(src_hash::digest_one("fn f( {"), src_hash::digest_one("fn f( { "));
}
