//! A host with mesh shaders gets the translations it got before there was an emulation of them.
//!
//! The shader cache's key leaves out the code `when_mesh_emulated` and `mesh_emulation_items`
//! hold (`src_hash.rs` `GATED`). So a change of what that code does to a translation made with
//! the switch off would keep the key, and a cache would go on serving what the translator no
//! longer makes. Here: under the core digest the table below was made at, by a translator
//! without any gated code, programs of all four stages still translate to those bytes.

use super::by_hash::{Lowering, enter_lowering};
use super::mesh_programs::{self as programs, KINDS, Pixel, element, emulating, lowered, unordered};
use crate::native::{
    ComputeIo, HwStage, NativeProgram, PsInput, ResourceType, RootParam, RootType, StageIo, Usage, UsedResource,
    VsInput, VsOutput,
};

/// The digest of the core sources ([`crate::sources_digest`]) of the translator that made
/// [`BYTES`]. Under another digest every key is another too, and other bytes are no leak: the
/// test then prints the two tables to put here.
const CORE: &str = "7770716ca995547e5ff4dbfd3b6f0bd41ce13c26d539a659846bad5e0ebc93a2";
/// Each program and the BLAKE3 of its DXIL.
const BYTES: &[(&str, &str)] = &[
    ("mesh 0", "da2d6fb61900b593e446df00e42093506710e02a596e51fd57b4950f4af01f4e"),
    ("mesh 1", "6cdfaa6fef71f76394aeb5ac6efe0d0553be571d153d80a4d5ceb55561e692a2"),
    ("mesh 2", "44759f6f5ac2d070ce043ada3604f809dead43c66b2480b815c01cfe218510b7"),
    ("mesh 3", "4b58aa1d9760add3b9fb268044af41ac7fc739b1c57f46041081dbb70e101f3b"),
    ("mesh 4", "3e6f3253119d506de0086ac96e975e0aabbb559f6e218b6cac80a40bad8631a2"),
    ("mesh 5", "cdcfcd6d59dbe200f44c58dc10d382a35d47410a0a67fbb935cf252fcc67d0b7"),
    ("vertex", "9f9c2c23a45df3a6db7937da8e16b5560c72ce95dbd7481e27f8eb13ef10fbb8"),
    ("pixel", "fa1ccb98fc1e1c002b12c5e7d97af88868900fe663c7df6ddd6bd445409f1671"),
    ("compute", "49f537da43d87ff7b5b5d0010c5a42d26f5bdf580e59495428a750f0c7cfddee"),
    ("Colour", "b47ff9c920fbef3317866bf85f78035def787ff46508a8813509560e9c1f774f"),
    ("Facet", "e0612d0f51d169c93406025e9a2bb0b6223e21cde1d71a93a030c8ed802c1b48"),
    ("Weighed", "aa80650a0c7782a16546fb3fe139cd36cf04c0e6482de243bb01e1ad73048bff"),
];

const S_ENDPGM: u32 = 0xBF81_0000;

fn native(stage: HwStage, layout: Vec<RootParam>, used: Vec<UsedResource>, io: StageIo, code: &[u32]) -> NativeProgram {
    NativeProgram {
        stage,
        wave64: false,
        vgprs: 16,
        layout,
        used,
        io,
        code: code.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

fn parameter(root: RootType, sgprs: u32, user_data: u8, slot: u8) -> RootParam {
    RootParam { root, table_offset_dwords: 0, sgprs, base_register: 0, user_data, slot }
}

/// Position and colour from the vertex, a root constant added to the colour's first channel.
fn vertex() -> Vec<u8> {
    let input = |row, vgpr| VsInput { usage: Usage::Generic, row, mask: 0xF, vgpr };
    let io = StageIo::Vs {
        inputs: vec![input(0, 4), input(1, 8)],
        outputs: vec![VsOutput { usage: Usage::Generic, row: 1, param: 0, fp16: false, pack2: false }],
    };
    let code = [
        0x0600_0000 | 8 << 17 | 8 << 9, // v_add_f32 v8, s0, v8
        0xF800_08CF,                        // exp pos0 v4, v5, v6, v7 done
        0x0706_0504,
        0xF800_020F, // exp param0 v8, v9, v10, v11
        0x0B0A_0908,
        S_ENDPGM,
    ];
    let n = native(HwStage::Vs, vec![parameter(RootType::Constants, 4, 0, 0)], Vec::new(), io, &code);
    lowered(
        &n,
        vec![element("POSITION", 0, 0, 0), element("COLOR", 0, 0, 1)],
        vec![element("SV_Position", 3, 4, 0), element("COLOR", 0, 2, 1)],
        Vec::new(),
        0,
    )
    .dxil
}

/// The interpolated colour, where its first channel is not negative.
fn pixel() -> Vec<u8> {
    let interp = |op: u32, vdst: u32, vsrc: u32, chan: u32| 0xC800_0000 | vdst << 18 | op << 16 | chan << 8 | vsrc;
    let io = StageIo::Ps {
        inputs: vec![PsInput {
            usage: Usage::Generic,
            row: 1,
            mask: 0xF,
            attr: 0,
            flat: false,
            fp16: false,
            pack2: false,
            row2: 0,
        }],
        input_addr: 1 << 1,
        db_shader_control: 0,
        cb_shader_mask: 0xF,
        patches: Vec::new(),
    };
    let mut code: Vec<u32> = (0..4).flat_map(|c| [interp(0, 2 + c, 0, c), interp(1, 2 + c, 1, c)]).collect();
    code.push(0x7C00_0000 | 0x13 << 17 | 2 << 9 | 128); // v_cmpx_le_f32 0, v2
    code.extend([0xF800_180F, 0x0504_0302, S_ENDPGM]); // exp mrt0 v2, v3, v4, v5 done vm
    let n = native(HwStage::Ps, Vec::new(), Vec::new(), io, &code);
    let target = super::container::SigElement { usage: 15, ..element("SV_Target", 16, 0, 0) };
    lowered(&n, vec![element("SV_Position", 3, 4, 0), element("COLOR", 0, 2, 1)], vec![target], Vec::new(), 0).dxil
}

/// Each lane's number through shared memory, a barrier, then stored to a raw buffer.
fn compute() -> Vec<u8> {
    let code = [
        0xBE85_0380,              // s_mov_b32 s5, 0
        0x3D << 26 | 0x02 << 18 | 8 << 6 | 4 >> 1, // s_load_dwordx4 s[8:11], s[4:5], 0
        125 << 25,
        0x3400_0000 | 2 << 17 | 130,  // v_lshlrev_b32 v2, 2, v0
        0xD834_0000,                  // ds_write_b32 v2, v0
        2,
        0xBF8A_0000,                  // s_barrier
        0xD8D8_0000,                  // ds_read_b32 v1, v2
        1 << 24 | 2,
        0x38 << 26 | 0x1C << 18 | 1 << 12, // buffer_store_dword v1, v2, s[8:11], 0 offen
        0x80 << 24 | 2 << 16 | 1 << 8 | 2,
        S_ENDPGM,
    ];
    let (layout, table) = stored_to();
    let io = StageIo::Cs(ComputeIo { rsrc2: 5 << 1 | 1 << 15, threads: [64, 1, 1] });
    lowered(&native(HwStage::Cs, layout, vec![table], io, &code), Vec::new(), Vec::new(), Vec::new(), 0).dxil
}

/// Four root constants and a table whose first entry is a raw buffer the program writes.
fn stored_to() -> (Vec<RootParam>, UsedResource) {
    let table = UsedResource {
        kind: ResourceType::Uav,
        root: RootType::Table,
        table_offset_dwords: 0,
        lower_bound: 0,
        stride: 0,
        dwords: 4,
        user_data: 4,
        slot: 1,
    };
    (vec![parameter(RootType::Constants, 4, 0, 0), parameter(RootType::Table, 1, 4, 1)], table)
}

/// A pixel program that stores a root constant to a raw buffer, its views rasterizer ordered on
/// the console or not.
fn storing_pixel(ordered: bool) -> Vec<u8> {
    let _lowering = enter_lowering(Lowering { ordered_views: ordered, ..Lowering::default() });
    let code = [
        0xBE85_0380,                               // s_mov_b32 s5, 0
        0x3D << 26 | 0x02 << 18 | 8 << 6 | 4 >> 1, // s_load_dwordx4 s[8:11], s[4:5], 0
        125 << 25,
        0x7E00_0200 | 2 << 17,                     // v_mov_b32 v2, s0
        0x38 << 26 | 0x1C << 18,                   // buffer_store_dword v2, s[8:11], 0
        0x80 << 24 | 2 << 16 | 2 << 8,
        0xF800_180F,                               // exp mrt0 v2, v2, v2, v2 done vm
        0x0202_0202,
        S_ENDPGM,
    ];
    let (layout, table) = stored_to();
    let io = StageIo::Ps {
        inputs: Vec::new(),
        input_addr: 1 << 1,
        db_shader_control: 0,
        cb_shader_mask: 0xF,
        patches: Vec::new(),
    };
    let target = super::container::SigElement { usage: 15, ..element("SV_Target", 16, 0, 0) };
    let n = native(HwStage::Ps, layout, vec![table], io, &code);
    lowered(&n, vec![element("SV_Position", 3, 4, 0)], vec![target], Vec::new(), 0).dxil
}

/// Every program's name and bytes, with the switch off.
fn all() -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> =
        KINDS.iter().enumerate().map(|(i, &kind)| (format!("mesh {i}"), programs::mesh(kind, false).dxil)).collect();
    all.extend([
        ("vertex".into(), emulating(false, vertex)),
        ("pixel".into(), emulating(false, pixel)),
        ("compute".into(), emulating(false, compute)),
    ]);
    for kind in [Pixel::Colour, Pixel::Facet, Pixel::Weighed] {
        all.push((format!("{kind:?}"), emulating(false, || programs::pixel(kind)).dxil));
    }
    all
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_host_with_mesh_shaders_gets_the_bytes_of_a_translator_without_the_emulation() {
    let made: Vec<(String, String)> =
        all().iter().map(|(name, dxil)| (name.clone(), hex(blake3::hash(dxil).as_bytes()))).collect();
    let core = hex(crate::sources_digest());
    if core != CORE {
        println!("the translator is another than the table's, whose bytes are not compared; its table:");
        println!("const CORE: &str = \"{core}\";");
        for (name, digest) in &made {
            println!("    (\"{name}\", \"{digest}\"),");
        }
        return;
    }
    let table: Vec<(String, String)> = BYTES.iter().map(|&(a, b)| (a.into(), b.into())).collect();
    assert_eq!(made, table);
}

/// Whatever was translated with the switch on before, on the same thread, leaves nothing behind.
#[test]
fn the_bytes_are_the_same_after_translations_with_the_emulation() {
    let before = all();
    for kind in KINDS {
        assert_ne!(programs::mesh(kind, true).dxil, programs::mesh(kind, false).dxil);
    }
    assert!(before == all());
}

/// A program of ordered views declares them on every host but one that has neither mesh shaders
/// nor such views, whatever the switch says elsewhere; there it is the program without the rule.
#[test]
fn ordered_views_are_left_out_only_where_the_emulated_host_has_none() {
    let made = |emulated: bool, without: bool, ordered: bool| {
        emulating(emulated, || unordered(without, || storing_pixel(ordered)))
    };
    let (ordered, plain) = (made(false, false, true), made(false, false, false));
    assert!(ordered != plain);
    assert!(made(false, true, true) == ordered, "with mesh shaders the switch says nothing");
    assert!(made(true, false, true) == ordered, "an emulated host that has them");
    assert!(made(true, true, true) == plain);
    assert!(made(true, true, false) == plain);
}
