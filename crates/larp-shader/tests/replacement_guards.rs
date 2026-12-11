//! Guards against undefined or non-finite values in hand-kept replacement shaders
//! (`shaders/replace`), read from their sources: the host compiles them with dxc at build time,
//! so these tests check the text and the arithmetic of each guard, not the compiled program.

use std::path::PathBuf;

fn source(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../shaders/replace")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// 0873f80d (CS_RaytraceShadows_Mixed): t min is clamped to +0 where negative, before the
/// ordering test and the three traces, the way the translator's queries clamp it, and a NaN
/// t min stays NaN so that the ordering test still skips its ray.
#[test]
fn raytrace_shadows_mixed_clamps_a_negative_t_min() {
    let s = source("0873f80dd84a3c5c.compute.hlsl");
    assert!(s.contains("float _1148 = (_883 == 0.0f) ? 0.0f : ((_1145 < 0.0f) ? 0.0f : _1145);"));
    // Every ray takes the clamped value, and each trace still sits behind the ordering test.
    assert_eq!(s.matches("RayDesc _").count(), 3);
    assert_eq!(
        s.matches(", _1148, float3(_1177, _1178, _1179), _1149};")
            .count(),
        3
    );
    assert_eq!(s.matches("(_1148 <= _1149)").count(), 2);

    // The clamp as the HLSL writes it, and the test that follows it.
    let clamp = |t: f32| if t < 0.0 { 0.0 } else { t };
    let traced = |t: f32, tmax: f32| clamp(t) <= tmax;
    assert_eq!(clamp(-0.25).to_bits(), 0.0_f32.to_bits());
    assert_eq!(clamp(f32::NEG_INFINITY).to_bits(), 0.0_f32.to_bits());
    assert_eq!(clamp(0.125), 0.125);
    assert!(clamp(-0.0) >= 0.0, "-0 meets D3D12's TMin >= 0");
    assert!(clamp(f32::NAN).is_nan());
    assert!(!traced(f32::NAN, 100.0), "a NaN t min is still not traced");
    assert!(traced(-1.0, 100.0));
    assert!(
        !traced(-1.0, -0.5),
        "t max below 0 is not traced once t min is 0"
    );
}

/// The water volumetrics (6871d6e4, a10179ab, 926c46ba): non-finite samples stay out of the
/// sums, the slices and the outputs, and nothing that changes a finite result is there (the
/// rest of larpcity/larp #637 as Androtim/MiniXS carries it).
#[test]
fn water_volumetrics_keep_non_finite_values_out() {
    for (name, sums) in [
        ("6871d6e4b3ac9a10.compute.hlsl", "Sums group_sums("),
        ("a10179ab7eda0dc3.compute.hlsl", "Sums group_sums("),
        ("926c46bab3b86bd6.compute.hlsl", "Sums meet_sums("),
    ] {
        let s = source(name);
        let (_, body) = s
            .split_once(sums)
            .unwrap_or_else(|| panic!("{name}: {sums}"));
        let body = &body[..body.find("\n}").expect("end of the sums")];
        assert!(
            body.contains("bool ok = act && all(isfinite("),
            "{name}: the sums' lanes"
        );
        assert_eq!(
            body.matches("WaveActiveSum(ok ? ").count(),
            6,
            "{name}: the six sums"
        );
        assert!(
            body.contains("WaveActiveCountBits(ok)"),
            "{name}: the count"
        );
        assert!(!body.contains("(act ? "), "{name}: a sum still over act");

        let (_, slices) = s.split_once("void store_slices(").expect("store_slices");
        let slices = &slices[..slices.find("\n}").expect("end of store_slices")];
        assert!(
            slices.contains("int z = max(lo, 0);"),
            "{name}: the first slice"
        );
        assert!(
            slices.contains("aS = select(isfinite(aS), aS, 0.0f);"),
            "{name}"
        );
        assert!(
            slices.contains("aT = select(isfinite(aT), aT, 1.0f);"),
            "{name}"
        );
        assert!(!slices.contains("int z = lo;"), "{name}");

        assert!(
            s.contains("fogt = log2(max(fogt, 0.0f));"),
            "{name}: the fog term's log2"
        );
        assert!(
            s.contains("x = log2(max(x, 1e-30f));"),
            "{name}: the slice's log2"
        );
        assert!(
            s.contains("if (all(isfinite(n"),
            "{name}: a light's in-scatter"
        );

        // Not taken: what changes a finite result, or needs a cube-array view the layer does not make.
        for not in [
            "1e-12f",
            "saturate(T",
            "saturate(tv",
            "max(D, 0.0f)",
            "max(dI, 0.0f)",
            "max(dP, 0.0f)",
            "max(dA, 0.0f)",
            "max(K.dist, 0.0f)",
            "max(s_out, 0.0f)",
            "lw = mn <= mx",
            "TextureCubeArray",
        ] {
            assert!(!s.contains(not), "{name}: {not}");
        }
    }

    // store_slices' loop from max(lo, 0) to top stores the slices 0..=top that the loop from lo
    // stores in the volume: a slice below 0 is out of it, and its store is dropped either way.
    let in_volume =
        |lo: i32, top: i32| -> Vec<i32> { (lo..=top).filter(|z| (0..68).contains(z)).collect() };
    let stored = |lo: i32, top: i32| -> Vec<i32> { (lo.max(0)..=top).collect() };
    for (lo, top) in [(-5, 3), (0, 67), (4, 4), (2, 1), (-3, -1), (66, 67)] {
        assert_eq!(stored(lo, top), in_volume(lo, top), "lo {lo}, top {top}");
    }
}

/// The ray-tracing replacements' candidate loops (larp-amd PR 873): each ends its query after
/// 4095 candidates, before that candidate's body and ahead of the console's own stop, as a
/// finished walk (Abort() and leave, no cap flag). A console pass is a node visit and a host pass
/// a candidate, so the console's stop (0xffff, or the title's constant) let one ray run on long
/// enough to hang the GPU (3592426e3e9142d8 in flight in device removals on RDNA4).
#[test]
fn ray_tracing_candidate_loops_stop_after_4095_candidates() {
    const STOPPED: [&str; 20] = [
        "08e50a381bf0a55d",
        "0f9382de73901605",
        "0fa0a1fcb90a8d21",
        "306e8053bb5c7b83",
        "3592426e3e9142d8",
        "36f04a4ed0ad1d9b",
        "381ef16494cc782d",
        "3adb6fc86da11a5b",
        "3d121c93c7f9a057",
        "41d9434155880e8a",
        "6d7fe7745ab9c6d8",
        "8e5d070d8d4793ea",
        "9ac4b1d124bf5473",
        "a74a0746279f960d",
        "aeb93e0888250bd3",
        "b58eb3ca6ee46427",
        "ca91c1392fd098a4",
        "d5f6125b52723fc9",
        "f22a76fcb967ee59",
        "f76abe011ea678b3",
    ];
    for hash in STOPPED {
        let name = format!("{hash}.compute.hlsl");
        let s = source(&name);
        // The code without its comments (they name Proceed() too).
        let code = s
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        let loops: Vec<usize> = code.match_indices(".Proceed()").map(|(i, _)| i).collect();
        assert!(!loops.is_empty(), "{name}: no candidate loop");
        assert_eq!(
            code.matches(">= 4095u)").count(),
            loops.len(),
            "{name}: one host stop per candidate loop"
        );
        for (n, &at) in loops.iter().enumerate() {
            let query = code[..at]
                .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()
                .unwrap_or("");
            assert!(!query.is_empty(), "{name}: loop {n}: its query");
            let body = &code[at..loops.get(n + 1).copied().unwrap_or(code.len())];
            let stop = body
                .find(">= 4095u)")
                .unwrap_or_else(|| panic!("{name}: loop {n} ({query}) has no host stop"));
            assert!(
                !body[..stop].contains("Candidate"),
                "{name}: loop {n}: a candidate is read before the host stop"
            );
            assert!(
                !body[..stop].contains(".Abort()"),
                "{name}: loop {n}: another stop comes first"
            );
            let block = &body[stop..];
            let block: String = block[..block.find('}').expect("the stop's block")]
                .split_whitespace()
                .collect();
            let exit = block
                .strip_prefix(&format!(">=4095u){{{query}.Abort();"))
                .and_then(|b| b.strip_suffix("break;"))
                .unwrap_or_else(|| {
                    panic!("{name}: loop {n}: the host stop ends its own query and leaves: {block}")
                });
            assert!(
                !exit.contains("cap"),
                "{name}: loop {n}: the host stop sets a cap flag: {exit}"
            );
            // Anything else it sets, it sets as the loop's exit where Proceed() is done.
            if !exit.is_empty() {
                let before: String = body[..stop].split_whitespace().collect();
                assert!(
                    before.contains(&format!("{{{exit}break;}}")),
                    "{name}: loop {n}: the host stop leaves another way than a finished walk: {exit}"
                );
            }
        }
    }

    // The stop as the loops make it, the count raised before the test (siteN_count) or after
    // the body (rqN_n): no ray runs the body of more than 4095 candidates, and a ray with fewer
    // candidates runs them all.
    let raised_first = |candidates: u32| (1..=candidates).take_while(|&count| count < 4095).count();
    let raised_after = |candidates: u32| (0..candidates).take_while(|&count| count < 4095).count();
    for walk in [raised_first, raised_after] {
        assert_eq!(walk(10), 10);
        assert_eq!(walk(4094), 4094);
        assert!(walk(u32::MAX) <= 4095);
    }
}
