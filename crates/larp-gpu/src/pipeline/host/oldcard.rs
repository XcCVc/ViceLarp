//! Host pipelines on a card without mesh shaders that the player lets run
//! (`larp_shader::emit::mesh_emulated`): what of a pipeline's state such a card does not have, and
//! what a pipeline it refuses asked for.
//!
//! Such a card refuses with `E_INVALIDARG` alone, and nobody here has one of each: the line this
//! writes for a refused pipeline is what a report can be read by. Nothing here runs on another
//! card, and [`explain`] on none before a pipeline was refused.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Once, OnceLock};

use larp_shader::dxbc::{Container, FourCC};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::Shader;

/// Refused pipelines [`explain`] writes about, compute and graphics ones each, and how many of
/// the graphics ones it makes again with less.
const SAID: u32 = 48;
const TRIED: u32 = 16;

/// Fills `data` with the device's answer to `feature`; whether it had one.
fn ask<T>(device: &ID3D12Device, feature: D3D12_FEATURE, data: &mut T) -> bool {
    // SAFETY: a plain query into a structure of its size.
    unsafe { device.CheckFeatureSupport(feature, (&raw mut *data).cast(), size_of::<T>() as u32) }.is_ok()
}

/// The title's rasterizer state as the card takes it: without conservative rasterization where
/// the card has none (AMD's before RDNA 2 among them). The title is told of a console's GPU, which has
/// it, and the whole pipeline would be refused. A triangle then covers the pixels whose centre it
/// covers.
pub(super) fn rasterizer(device: &ID3D12Device, mut wanted: D3D12_RASTERIZER_DESC) -> D3D12_RASTERIZER_DESC {
    if wanted.ConservativeRaster == D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF || !larp_shader::emit::mesh_emulated() {
        return wanted;
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    if ask(device, D3D12_FEATURE_D3D12_OPTIONS, &mut options)
        && options.ConservativeRasterizationTier == D3D12_CONSERVATIVE_RASTERIZATION_TIER_NOT_SUPPORTED
    {
        static SAY: Once = Once::new();
        SAY.call_once(|| {
            tracing::warn!("host pipelines: the card has no conservative rasterization: those that ask for it do without");
        });
        wanted.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;
    }
    wanted
}

/// `SFI0`'s bits a card may lack, and what they are.
const FEATURES: [(u64, &str); 15] = [
    (0x1, "doubles"),
    (0x200, "a stencil value from the pixel stage"),
    (0x800, "typed UAV loads of more formats"),
    (0x1000, "rasterizer ordered views"),
    (0x2000, "a target index from the vertex stage"),
    (0x4000, "wave operations"),
    (0x8000, "64-bit integers"),
    (0x2_0000, "barycentrics"),
    (0x4_0000, "native 16-bit types"),
    (0x10_0000, "inline ray queries"),
    (0x40_0000, "64-bit atomics on typed resources"),
    (0x80_0000, "64-bit atomics on group memory"),
    (0x200_0000, "views taken from the heap"),
    (0x400_0000, "samplers taken from the heap"),
    (0x1000_0000, "64-bit atomics on views from the heap"),
];

/// The bits of [`FEATURES`] the device does not have. What it does not answer counts as missing.
fn missing(device: &ID3D12Device) -> u64 {
    let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let mut o1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    let mut o3 = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
    let mut o4 = D3D12_FEATURE_DATA_D3D12_OPTIONS4::default();
    let mut o5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    let mut o9 = D3D12_FEATURE_DATA_D3D12_OPTIONS9::default();
    let mut o11 = D3D12_FEATURE_DATA_D3D12_OPTIONS11::default();
    // (a structure not answered keeps its zeros)
    ask(device, D3D12_FEATURE_D3D12_OPTIONS, &mut o);
    ask(device, D3D12_FEATURE_D3D12_OPTIONS1, &mut o1);
    ask(device, D3D12_FEATURE_D3D12_OPTIONS3, &mut o3);
    ask(device, D3D12_FEATURE_D3D12_OPTIONS4, &mut o4);
    ask(device, D3D12_FEATURE_D3D12_OPTIONS5, &mut o5);
    ask(device, D3D12_FEATURE_D3D12_OPTIONS9, &mut o9);
    ask(device, D3D12_FEATURE_D3D12_OPTIONS11, &mut o11);
    let heap = o.ResourceBindingTier.0 >= D3D12_RESOURCE_BINDING_TIER_3.0;
    let has = [
        (0x1, o.DoublePrecisionFloatShaderOps.as_bool()),
        (0x200, o.PSSpecifiedStencilRefSupported.as_bool()),
        (0x800, o.TypedUAVLoadAdditionalFormats.as_bool()),
        (0x1000, o.ROVsSupported.as_bool()),
        (0x2000, o.VPAndRTArrayIndexFromAnyShaderFeedingRasterizerSupportedWithoutGSEmulation.as_bool()),
        (0x4000, o1.WaveOps.as_bool()),
        (0x8000, o1.Int64ShaderOps.as_bool()),
        (0x2_0000, o3.BarycentricsSupported.as_bool()),
        (0x4_0000, o4.Native16BitShaderOpsSupported.as_bool()),
        (0x10_0000, o5.RaytracingTier.0 >= D3D12_RAYTRACING_TIER_1_1.0),
        (0x40_0000, o9.AtomicInt64OnTypedResourceSupported.as_bool()),
        (0x80_0000, o9.AtomicInt64OnGroupSharedSupported.as_bool()),
        (0x200_0000, heap),
        (0x400_0000, heap),
        (0x1000_0000, o11.AtomicInt64OnDescriptorHeapResourceSupported.as_bool()),
    ];
    has.iter().filter(|h| !h.1).fold(0, |all, h| all | h.0)
}

/// The names of `bits`.
fn named(bits: u64) -> Vec<&'static str> {
    FEATURES.iter().filter(|f| bits & f.0 != 0).map(|f| f.1).collect()
}

fn word(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
}

/// The features a program declares (`SFI0`).
fn features(c: &Container) -> u64 {
    c.part(FourCC::SFI0)
        .and_then(|p| p.data.get(..8))
        .map_or(0, |b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
}

/// The wave size a program declares (`PSV0`), if any.
fn wave_size(c: &Container) -> Option<u32> {
    let psv = c.part(FourCC::PSV0)?.data;
    word(psv, 20).filter(|&least| least != 0 && word(psv, 0).is_some_and(|info| info >= 24))
}

/// A row of a signature.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    name: String,
    index: u32,
    /// `D3D_NAME`.
    system: u32,
    kind: u32,
    register: u32,
    mask: u8,
}

/// The rows of an `ISG1` or `OSG1` part.
fn rows(part: &[u8]) -> Vec<Row> {
    let count = word(part, 0).unwrap_or(0).min(256) as usize;
    let first = word(part, 4).unwrap_or(8) as usize;
    (0..count)
        .map_while(|n| {
            let at = first + 32 * n;
            let name = part.get(word(part, at + 4)? as usize..)?;
            Some(Row {
                name: name.iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect(),
                index: word(part, at + 8)?,
                system: word(part, at + 12)?,
                kind: word(part, at + 16)?,
                register: word(part, at + 20)?,
                mask: *part.get(at + 24)?,
            })
        })
        .collect()
}

/// What of a pixel stage's `inputs` the stage before it, which writes `outputs`, does not give
/// as D3D12 wants it: the same name in the same register, of the same kind, all its channels.
fn unmatched(outputs: &[Row], inputs: &[Row]) -> Vec<String> {
    // Made by the rasterizer: the primitive's number, front or back, the sample, barycentrics.
    const MADE: [u32; 4] = [7, 9, 10, 23];
    inputs
        .iter()
        .filter(|i| !MADE.contains(&i.system))
        .filter_map(|i| {
            let place = |r: &Row| format!("v{} mask {:x} kind {}", r.register, r.mask, r.kind);
            let own = format!("{}{} {}", i.name, i.index, place(i));
            match outputs.iter().find(|o| o.name.eq_ignore_ascii_case(&i.name) && o.index == i.index) {
                None => Some(format!("{own}: not written")),
                Some(o) if o.register != i.register || o.kind != i.kind || i.mask & !o.mask != 0 => {
                    Some(format!("{own}: written as {}", place(o)))
                }
                Some(_) => None,
            }
        })
        .collect()
}

/// What the formats of a graphics pipeline ask for that the card does not do.
fn formats(device: &ID3D12Device, d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut check = |format: DXGI_FORMAT, what: &str, wanted: D3D12_FORMAT_SUPPORT1| {
        let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
        if !ask(device, D3D12_FEATURE_FORMAT_SUPPORT, &mut support) || support.Support1.0 & wanted.0 != wanted.0 {
            wrong.push(format!("format {} {what}", format.0));
        }
        if d.SampleDesc.Count > 1 {
            let mut levels = D3D12_FEATURE_DATA_MULTISAMPLE_QUALITY_LEVELS {
                Format: format,
                SampleCount: d.SampleDesc.Count,
                ..Default::default()
            };
            if !ask(device, D3D12_FEATURE_MULTISAMPLE_QUALITY_LEVELS, &mut levels)
                || levels.NumQualityLevels <= d.SampleDesc.Quality
            {
                wrong.push(format!("format {} with {} samples", format.0, d.SampleDesc.Count));
            }
        }
    };
    for n in 0..d.NumRenderTargets.min(8) as usize {
        let format = d.RTVFormats[n];
        if format == DXGI_FORMAT_UNKNOWN {
            continue;
        }
        check(format, "as a target", D3D12_FORMAT_SUPPORT1_RENDER_TARGET);
        let blend = &d.BlendState.RenderTarget[if d.BlendState.IndependentBlendEnable.as_bool() { n } else { 0 }];
        if blend.BlendEnable.as_bool() {
            check(format, "blended", D3D12_FORMAT_SUPPORT1_BLENDABLE);
        }
    }
    if d.DSVFormat != DXGI_FORMAT_UNKNOWN {
        check(d.DSVFormat, "as depth", D3D12_FORMAT_SUPPORT1_DEPTH_STENCIL);
    }
    wrong
}

/// A graphics pipeline with one thing less.
type Less = fn(&mut D3D12_GRAPHICS_PIPELINE_STATE_DESC);

/// What the pipeline is made again without, one at a time.
const LESS: [(&str, Less); 7] = [
    ("its pixel stage", |d| {
        d.PS = D3D12_SHADER_BYTECODE::default();
        d.NumRenderTargets = 0;
        d.RTVFormats = Default::default();
    }),
    ("its geometry stage", |d| d.GS = D3D12_SHADER_BYTECODE::default()),
    ("blending", |d| d.BlendState = plain_blend()),
    ("its target formats", |d| {
        for format in &mut d.RTVFormats[..d.NumRenderTargets.min(8) as usize] {
            *format = DXGI_FORMAT_R8G8B8A8_UNORM;
        }
        d.BlendState = plain_blend();
    }),
    ("depth", |d| {
        d.DepthStencilState = D3D12_DEPTH_STENCIL_DESC::default();
        d.DSVFormat = DXGI_FORMAT_UNKNOWN;
    }),
    ("its rasterizer state", |d| {
        d.RasterizerState = D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
    }),
    ("its samples", |d| d.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }),
];

fn plain_blend() -> D3D12_BLEND_DESC {
    let mut blend = D3D12_BLEND_DESC::default();
    for target in &mut blend.RenderTarget {
        target.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
    }
    blend
}

/// What a refused pipeline asks for that the card lacks.
#[derive(Debug, Default)]
struct Why {
    /// Of each program: the features it declares and the card does not have.
    lacks: Vec<Vec<&'static str>>,
    /// Of each program: the wave size it declares.
    waves: Vec<Option<u32>>,
    /// Inputs a stage reads and the one before it does not write as they are read.
    links: Vec<String>,
    formats: Vec<String>,
    /// What the pipeline was made without: each alone.
    taken_without: Vec<&'static str>,
}

/// The [`Why`] of a pipeline of `stages`, in their order. `missing`: what the card does not have
/// ([`missing`]). `again`: make a graphics pipeline again with less.
fn why(
    device: &ID3D12Device,
    missing: u64,
    stages: &[&[u8]],
    graphics: Option<&D3D12_GRAPHICS_PIPELINE_STATE_DESC>,
    again: bool,
) -> Why {
    let programs: Vec<Container> = stages.iter().filter_map(|dxil| Container::parse(dxil).ok()).collect();
    let mut why = Why {
        lacks: programs.iter().map(|c| named(features(c) & missing)).collect(),
        waves: programs.iter().map(wave_size).collect(),
        ..Default::default()
    };
    let Some(d) = graphics else {
        return why;
    };
    let part = |c: &Container, name| c.part(name).map_or_else(Vec::new, |p| rows(p.data));
    for pair in programs.windows(2) {
        why.links.extend(unmatched(&part(&pair[0], FourCC::OSG1), &part(&pair[1], FourCC::ISG1)));
    }
    why.formats = formats(device, d);
    if again {
        for (name, less) in LESS {
            // SAFETY: every field is plain or in a `ManuallyDrop`; both descriptions borrow what
            // the caller keeps alive and neither releases it.
            let mut with_less = unsafe { std::ptr::read(d) };
            less(&mut with_less);
            // SAFETY: the description points at live data; the pipeline is let go at once.
            if unsafe { device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&with_less) }.is_ok() {
                why.taken_without.push(name);
            }
        }
    }
    why
}

/// Writes what a pipeline the card refused asks for and what the card lacks of it ([`Why`]):
/// `first` is the compute or vertex program, `pixel` the pixel program (empty: none), and
/// `graphics` the state, with the geometry stage where it has one. Bounded: the first [`SAID`]
/// refusals of a run, and of the graphics ones among them the first [`TRIED`] are made again
/// with less, one thing at a time.
pub(super) fn explain(
    device: &ID3D12Device,
    shaders: &[Arc<Shader>],
    first: &[u8],
    pixel: &[u8],
    graphics: Option<&D3D12_GRAPHICS_PIPELINE_STATE_DESC>,
) {
    if !larp_shader::emit::mesh_emulated() {
        return;
    }
    // Compute ones by the hundred must not use up what the graphics ones have.
    static COUNTS: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
    let number = COUNTS[usize::from(graphics.is_some())].fetch_add(1, Relaxed);
    if number >= SAID {
        return;
    }
    static MISSING: OnceLock<u64> = OnceLock::new();
    let missing = *MISSING.get_or_init(|| missing(device));
    let geometry = graphics.filter(|d| !d.GS.pShaderBytecode.is_null()).map_or(&[][..], |d| {
        // SAFETY: the caller's geometry stage, which the description borrows and outlives this.
        unsafe { std::slice::from_raw_parts(d.GS.pShaderBytecode.cast::<u8>(), d.GS.BytecodeLength) }
    });
    let stages: Vec<&[u8]> = [first, geometry, pixel].into_iter().filter(|s| !s.is_empty()).collect();
    let again = graphics.is_some() && number < TRIED;
    let Why { lacks, waves, links, formats, taken_without } = why(device, missing, &stages, graphics, again);
    let Some(d) = graphics else {
        tracing::warn!(?shaders, ?lacks, ?waves, "host pipeline: why refused (compute)");
        return;
    };
    tracing::warn!(
        ?shaders,
        ?lacks,
        ?links,
        ?formats,
        ?taken_without,
        tried = again,
        geometry = !geometry.is_empty(),
        conservative = d.RasterizerState.ConservativeRaster.0,
        targets = ?&d.RTVFormats[..d.NumRenderTargets.min(8) as usize],
        depth = d.DSVFormat.0,
        samples = d.SampleDesc.Count,
        topology = d.PrimitiveTopologyType.0,
        "host pipeline: why refused (graphics)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, register: u32, mask: u8) -> Row {
        Row { name: name.to_owned(), index: 0, system: 0, kind: 3, register, mask }
    }

    #[test]
    fn a_pixel_input_nobody_writes_as_it_is_read_is_named() {
        let written = [row("SV_Position", 0, 0xF), row("COLOR", 1, 0x7)];
        assert_eq!(unmatched(&written, &[row("COLOR", 1, 0x3)]), Vec::<String>::new());
        for (wrong, says) in [
            (row("COLOR", 2, 0x3), "written as v1"),
            (row("COLOR", 1, 0xF), "written as v1"),
            (Row { kind: 1, ..row("COLOR", 1, 0x3) }, "written as v1"),
            (row("OTHER", 1, 0x3), "not written"),
        ] {
            let said = unmatched(&written, std::slice::from_ref(&wrong));
            assert!(said.len() == 1 && said[0].contains(says), "{wrong:?}: {said:?}");
        }
        // what the rasterizer makes needs no writer
        assert!(unmatched(&written, &[Row { system: 9, ..row("SV_IsFrontFace", 3, 1) }]).is_empty());
    }

    #[test]
    fn a_signature_part_reads_back() {
        let mut part = Vec::new();
        for w in [1u32, 8, 0, 40, 2, 0, 3, 5] {
            part.extend_from_slice(&w.to_le_bytes());
        }
        part.extend_from_slice(&[0x7, 0x7, 0, 0, 0, 0, 0, 0]);
        part.extend_from_slice(b"COLOR\0\0\0");
        assert_eq!(rows(&part), [Row { index: 2, ..row("COLOR", 5, 0x7) }]);
        // cut short: what is whole
        assert!(rows(&part[..30]).is_empty());
        assert!(rows(&[]).is_empty());
    }

    #[test]
    fn a_missing_feature_has_a_name() {
        assert_eq!(named(0x1000 | 0x2_0000), ["rasterizer ordered views", "barycentrics"]);
        assert!(named(0).is_empty());
    }

    /// The host's device and an empty root signature; none where there is no device.
    fn device() -> Option<(&'static ID3D12Device, ID3D12RootSignature)> {
        let host = crate::host::host()?;
        Some((&host.device, crate::host::root_signature_from_params(&host.device, &[]).expect("a root signature")))
    }

    /// `source`'s `main` as `profile`.
    fn compiled(source: &str, profile: windows::core::PCSTR) -> Vec<u8> {
        use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
        let mut code = None;
        // SAFETY: the source lives through the call, the out pointer is ours, and the blob's
        // bytes are copied while it lives.
        unsafe {
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                windows::core::s!("old card test"),
                None,
                None,
                windows::core::s!("main"),
                profile,
                0,
                0,
                &mut code,
                None,
            )
            .expect("a program");
            let code = code.expect("a blob");
            std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec()
        }
    }

    fn state<'a>(root: &ID3D12RootSignature, vs: &'a [u8], ps: &'a [u8]) -> D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        let code = |c: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: c.as_ptr().cast(), BytecodeLength: c.len() };
        let mut d = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            // SAFETY: a borrowed pointer the description never releases.
            pRootSignature: unsafe { std::mem::transmute_copy(root) },
            VS: code(vs),
            PS: code(ps),
            BlendState: plain_blend(),
            SampleMask: u32::MAX,
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        d.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
        d.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
        d.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
        d
    }

    const VS: &str = "float4 main(uint n : SV_VertexID) : SV_Position { return float4(n, n & 1, 0, 1); }";
    const PS: &str = "float4 main() : SV_Target { return 1; }";

    /// A pipeline whose pixel program is none is made without it, and the line names that alone;
    /// formats no card draws to, or not with so many samples, are named too.
    #[test]
    #[ignore = "requires D3D12"]
    fn a_refused_pipeline_says_what_it_is_taken_without() {
        let Some((device, root)) = device() else {
            eprintln!("skipped: no D3D12 device");
            return;
        };
        let (vs, ps) = (compiled(VS, windows::core::s!("vs_5_1")), compiled(PS, windows::core::s!("ps_5_1")));
        let create = |d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC| {
            // SAFETY: the description points at live data.
            unsafe { device.CreateGraphicsPipelineState::<ID3D12PipelineState>(d) }
        };
        let mut d = state(&root, &vs, &ps);
        create(&d).expect("the plain one is made");
        assert!(formats(device, &d).is_empty(), "{:?}", formats(device, &d));
        let none = [0u8; 64];
        let broken = state(&root, &vs, &none);
        let refused = create(&broken).expect_err("a pixel program of zeros");
        let because = why(device, missing(device), &[&vs, &none], Some(&broken), true);
        eprintln!("a pixel program of zeros: {refused}; {because:?}");
        assert_eq!(because.taken_without, ["its pixel stage"]);
        assert!(because.formats.is_empty() && because.links.is_empty());
        d.SampleDesc.Count = 3;
        assert_eq!(formats(device, &d), ["format 28 with 3 samples"]);
        d.SampleDesc.Count = 1;
        // (a block-compressed one: shared exponents are a target on some devices)
        d.RTVFormats[0] = DXGI_FORMAT_BC1_UNORM;
        assert_eq!(formats(device, &d), ["format 71 as a target"]);
    }

    /// Keeps the lines written while it is the thread's subscriber.
    struct Lines(Arc<std::sync::Mutex<Vec<String>>>);

    impl tracing::Subscriber for Lines {
        fn enabled(&self, m: &tracing::Metadata<'_>) -> bool {
            *m.level() <= tracing::Level::WARN
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Text(String);
            impl tracing::field::Visit for Text {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    use std::fmt::Write;
                    let _ = write!(self.0, "{field}={value:?} ");
                }
            }
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0.lock().unwrap_or_else(|e| e.into_inner()).push(text.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// A program that declares waves of 32 lanes is refused by a device that has none, as an old
    /// card refuses it (`E_INVALIDARG`), and the line says so. Made for waves of 64 alone it
    /// declares none, and every device takes it.
    #[test]
    #[ignore = "requires D3D12"]
    fn waves_of_32_are_refused_where_there_are_none_and_the_form_for_64_is_taken() {
        use super::super::meshemu::test_support::title_pipeline;
        use larp_shader::emit::mesh_programs::{emulating, lanes, waves_of_64};
        let Some((device, _root)) = device() else {
            eprintln!("skipped: no D3D12 device");
            return;
        };
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
        assert!(ask(device, D3D12_FEATURE_D3D12_OPTIONS1, &mut options));
        let (least, most) = (options.WaveLaneCountMin, options.WaveLaneCountMax);
        let has_32 = (least..=most).contains(&32);
        let make = |only_64: bool| {
            let program = waves_of_64(only_64, lanes);
            let declared = wave_size(&Container::parse(&program.dxil).expect("a container"));
            let lines = Arc::default();
            let made = tracing::subscriber::with_default(Lines(Arc::clone(&lines)), || {
                emulating(true, || title_pipeline(vec![("compute", program)], DXGI_FORMAT_R8G8B8A8_UNORM).is_some())
            });
            let lines = std::mem::take(&mut *lines.lock().unwrap_or_else(|e| e.into_inner()));
            eprintln!("waves of {least} to {most}, the program declares {declared:?}: made {made} {lines:#?}");
            (declared, made, lines)
        };
        let (declared, made, lines) = make(false);
        assert_eq!((declared, made), (Some(32), has_32));
        if !has_32 {
            assert!(lines.iter().any(|l| l.contains("0x80070057")), "{lines:#?}");
            assert!(lines.iter().any(|l| l.contains("why refused") && l.contains("waves=[Some(32)]")), "{lines:#?}");
        }
        let (declared, made, _) = make(true);
        assert_eq!((declared, made), (None, true));
    }

    /// Conservative rasterization is left as the title asks on a card with mesh shaders, and off
    /// on an old card that has none.
    #[test]
    #[ignore = "requires D3D12"]
    fn conservative_rasterization_is_left_out_only_where_an_old_card_has_none() {
        use larp_shader::emit::mesh_programs::emulating;
        let Some((device, _root)) = device() else {
            eprintln!("skipped: no D3D12 device");
            return;
        };
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
        assert!(ask(device, D3D12_FEATURE_D3D12_OPTIONS, &mut options));
        let has = options.ConservativeRasterizationTier != D3D12_CONSERVATIVE_RASTERIZATION_TIER_NOT_SUPPORTED;
        let wanted = D3D12_RASTERIZER_DESC {
            ConservativeRaster: D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON,
            DepthBias: 7,
            ..Default::default()
        };
        eprintln!("the device has conservative rasterization: {has}");
        assert_eq!(emulating(false, || rasterizer(device, wanted)), wanted);
        let old = emulating(true, || rasterizer(device, wanted));
        assert_eq!(old.ConservativeRaster == D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON, has);
        assert_eq!(old.DepthBias, 7);
    }

    /// The stages of an emulated mesh pipeline meet as D3D12 wants them: the vertex stage made
    /// for a pixel program writes all it reads, in the same places.
    #[test]
    fn a_vertex_stage_made_for_a_pixel_program_writes_what_it_reads() {
        use larp_shader::emit::mesh_programs::{KINDS, Pixel, emulating, mesh, pixel};
        for (kind, reads) in KINDS.into_iter().flat_map(|k| [Pixel::Colour, Pixel::Facet, Pixel::Weighed].map(|p| (k, p))) {
            let (ms, ps) = emulating(true, || (mesh(kind, true), pixel(reads)));
            let stage = larp_shader::emit::mesh_vertex_stage(&ms.dxil, Some(&ps.dxil)).expect("a vertex stage").into_host();
            let part = |dxil: &[u8], name| {
                let c = Container::parse(dxil).expect("a container");
                rows(c.part(name).expect("a signature").data)
            };
            let (out, read) = (part(&stage.dxil, FourCC::OSG1), part(&ps.dxil, FourCC::ISG1));
            assert!(!read.is_empty());
            assert_eq!(unmatched(&out, &read), Vec::<String>::new(), "{kind:?} {reads:?}");
        }
    }
}
