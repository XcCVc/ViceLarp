//! Temporary, for the software adapter's run: the committed reads' two forms, a structure
//! call's joined barriers, and the replacements' pipelines.
#![cfg(windows)]
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

struct Gpu {
    device: ID3D12Device5,
    queue: ID3D12CommandQueue,
}

fn gpu() -> Gpu {
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter: IDXGIAdapter = factory.EnumWarpAdapter().unwrap();
        let mut device: Option<ID3D12Device5> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
        let device = device.unwrap();
        let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut o).cast(), size_of_val(&o) as u32).unwrap();
        println!("WARP ray tracing tier {}", o.RaytracingTier.0);
        let queue = device
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
            .unwrap();
        Gpu { device, queue }
    }
}

fn buffer(g: &Gpu, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let flags = if heap == D3D12_HEAP_TYPE_DEFAULT { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE };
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
    let mut r: Option<ID3D12Resource> = None;
    unsafe {
        g.device
            .CreateCommittedResource(&D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() }, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r)
            .unwrap();
    }
    r.unwrap()
}

fn gpu_va(r: &ID3D12Resource) -> u64 {
    unsafe { r.GetGPUVirtualAddress() }
}

fn uav() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    }
}

fn transition(r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: unsafe { std::mem::transmute_copy(r) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: from,
                StateAfter: to,
            }),
        },
    }
}

fn run(g: &Gpu, record: impl FnOnce(&ID3D12GraphicsCommandList4)) {
    unsafe {
        let alloc: ID3D12CommandAllocator = g.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList4 = g.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
        record(&list);
        list.Close().expect("the list closes");
        g.queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        let fence: ID3D12Fence = g.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        g.queue.Signal(&fence, 1).unwrap();
        fence.SetEventOnCompletion(1, HANDLE::default()).unwrap();
        g.device.GetDeviceRemovedReason().expect("the device is there");
    }
}

fn root(device: &ID3D12Device5, params: &[D3D12_ROOT_PARAMETER], samplers: u32, heap: bool) -> ID3D12RootSignature {
    let s: Vec<D3D12_STATIC_SAMPLER_DESC> = (0..samplers)
        .map(|n| D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ShaderRegister: n,
            ..Default::default()
        })
        .collect();
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: s.len() as u32,
        pStaticSamplers: s.as_ptr(),
        Flags: if heap {
            D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED
        } else {
            D3D12_ROOT_SIGNATURE_FLAG_NONE
        },
    };
    unsafe {
        let (mut blob, mut errors) = (None, None);
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, Some(&mut errors)).unwrap();
        let blob = blob.unwrap();
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes).unwrap()
    }
}

fn param(kind: D3D12_ROOT_PARAMETER_TYPE, register: u32, space: u32) -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        Anonymous: if kind == D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS {
            D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: register, RegisterSpace: space, Num32BitValues: 2 } }
        } else {
            D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: space } }
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

fn pipeline(device: &ID3D12Device5, root: &ID3D12RootSignature, dxil: &[u8]) -> windows::core::Result<ID3D12PipelineState> {
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: unsafe { std::mem::transmute_copy(root) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: dxil.as_ptr().cast(), BytecodeLength: dxil.len() },
        ..Default::default()
    };
    unsafe { device.CreateComputePipelineState(&desc) }
}

fn dir(name: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} names the folder")))
}

/// One case a process, as the adapter takes the process down with it: `CASE` is the shaders by
/// name, joined with `+`, then options, each after a comma: `cpu` (instances written by the
/// processor), `one` (one instance), `opaque`, `split` (the trace in a list of its own), `plainas`
/// (no compaction asked).
#[test]
#[ignore = "the software adapter's run"]
fn one_case() {
    let case = std::env::var("CASE").unwrap();
    let mut parts = case.split(',');
    let shaders: Vec<String> = parts.next().unwrap().split('+').map(|s| format!("trace-{s}.dxil")).collect();
    let options: Vec<&str> = parts.collect();
    let words = traced(&options, &shaders);
    for (name, w) in shaders.iter().zip(&words) {
        let count = |k: u32| w.chunks(12).filter(|px| px[0] == k).count();
        let odd = w.chunks(12).filter(|px| px[9] > 0).count();
        println!("CASE {case}: {name}: {} hits, {} misses, {} not traced, {odd} with candidates", count(3), count(1), count(0));
    }
    if let [plain, guard] = &words[..] {
        assert_eq!(plain, guard, "the two forms");
        println!("CASE {case}: the same bits");
    }
    println!("CASE {case}: done");
}

fn traced(options: &[&str], shaders: &[String]) -> Vec<Vec<u32>> {
    let on = |o: &str| options.contains(&o);
    let g = gpu();
    let dxil = |n: &str| std::fs::read(dir("WARP_DXIL").join(n)).unwrap();
    let (cbv, srv, u) = (D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS, D3D12_ROOT_PARAMETER_TYPE_SRV, D3D12_ROOT_PARAMETER_TYPE_UAV);
    let pass_root = root(&g.device, &[param(cbv, 0, 0), param(u, 0, 0)], 0, false);
    let pass = pipeline(&g.device, &pass_root, &dxil("instances.dxil")).unwrap();
    let trace_root = root(&g.device, &[param(srv, 0, 0), param(u, 0, 0)], 0, false);
    let forms: Vec<_> = shaders.iter().map(|n| pipeline(&g.device, &trace_root, &dxil(n)).unwrap()).collect();

    // Eight triangles, every other one opaque.
    let mut v: Vec<f32> = Vec::new();
    for i in 0..8 {
        let (x, y) = ((i % 4) as f32 * 0.6, (i / 4) as f32 * 0.6);
        let z = i as f32 * 0.05;
        v.extend([x, y, z, x, y + 0.55, z, x + 0.55, y, z]);
    }
    let up = buffer(&g, 4096, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
    unsafe {
        let mut p = std::ptr::null_mut();
        up.Map(0, None, Some(&mut p)).unwrap();
        std::ptr::copy_nonoverlapping(v.as_ptr().cast::<u8>(), p.cast(), v.len() * 4);
    }
    let geometry: Vec<D3D12_RAYTRACING_GEOMETRY_DESC> = (0..2u32)
        .map(|k| D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: if k == 0 || on("opaque") { D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE } else { D3D12_RAYTRACING_GEOMETRY_FLAG_NONE },
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    VertexCount: 12,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: gpu_va(&up) + u64::from(k) * 144, StrideInBytes: 12 },
                    ..Default::default()
                },
            },
        })
        .collect();
    let flags = if on("plainas") { D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_NONE } else { D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION };
    let bottom = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
        Flags: flags,
        NumDescs: 2,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometry.as_ptr() },
    };
    let instances = buffer(&g, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
    let top = |count: u32| D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        Flags: flags,
        NumDescs: count,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: if on("cpu") { gpu_va(&up) + 1024 } else { gpu_va(&instances) } },
    };
    let made = |inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS| {
        let mut info = Default::default();
        unsafe { g.device.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut info) };
        (
            buffer(&g, info.ResultDataMaxSizeInBytes.max(256), D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE),
            buffer(&g, info.ScratchDataSizeInBytes.max(256), D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON),
        )
    };
    let (blas, blas_scratch) = made(&bottom);
    let count = if on("one") { 1 } else { 4 };
    if on("cpu") {
        unsafe {
            let mut p = std::ptr::null_mut();
            up.Map(0, None, Some(&mut p)).unwrap();
            for i in 0..4u32 {
                let x = i as f32 * 1.5 - 2.0;
                let desc = D3D12_RAYTRACING_INSTANCE_DESC {
                    Transform: [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, x * 0.5, 0.0, 0.0, 1.0, i as f32 * 0.25],
                    _bitfield1: (i + 40) | (0xff << 24),
                    _bitfield2: i * 3 + 5,
                    AccelerationStructure: gpu_va(&blas),
                };
                p.cast::<u8>().add(1024).cast::<D3D12_RAYTRACING_INSTANCE_DESC>().add(i as usize).write(desc);
            }
        }
    }
    let (tlas, tlas_scratch) = made(&top(count));
    let (sizes, sizes_back) = (
        buffer(&g, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON),
        buffer(&g, 256, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST),
    );
    const OUT: u64 = 64 * 64 * 12 * 4;
    let out: Vec<ID3D12Resource> = (0..4).map(|_| buffer(&g, OUT, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON)).collect();
    let back: Vec<ID3D12Resource> = (0..4).map(|_| buffer(&g, OUT, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST)).collect();
    let trace = |l: &ID3D12GraphicsCommandList4| unsafe {
        l.SetComputeRootSignature(&trace_root);
        for (form, o) in forms.iter().zip(&out) {
            l.SetPipelineState(form);
            l.SetComputeRootShaderResourceView(0, gpu_va(&tlas));
            l.SetComputeRootUnorderedAccessView(1, gpu_va(o));
            l.Dispatch(8, 8, 1);
        }
        for ((_, o), b) in forms.iter().zip(&out).zip(&back) {
            l.ResourceBarrier(&[transition(o, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            l.CopyResource(b, o);
        }
    };
    run(&g, |l| unsafe {
        let build = |inputs, dest: &ID3D12Resource, scratch: &ID3D12Resource, slot: u64| {
            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: gpu_va(dest),
                Inputs: inputs,
                SourceAccelerationStructureData: 0,
                ScratchAccelerationStructureData: gpu_va(scratch),
            };
            let info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                DestBuffer: gpu_va(&sizes) + slot * 8,
                InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
            };
            let infos = [info];
            l.BuildRaytracingAccelerationStructure(&desc, (!on("plainas")).then_some(&infos[..]));
        };
        l.ResourceBarrier(&[transition(&sizes, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
        build(bottom, &blas, &blas_scratch, 0);
        l.ResourceBarrier(&[uav()]);
        // The instance pass, then the call's one barrier before its builds and one after, as
        // `rt::record_jobs` has them.
        l.SetPipelineState(&pass);
        l.SetComputeRootSignature(&pass_root);
        let at = gpu_va(&blas);
        l.SetComputeRoot32BitConstants(0, 2, [at as u32, (at >> 32) as u32].as_ptr().cast(), 0);
        l.SetComputeRootUnorderedAccessView(1, gpu_va(&instances));
        l.Dispatch(1, 1, 1);
        l.ResourceBarrier(&[uav(), transition(&instances, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)]);
        build(top(count), &tlas, &tlas_scratch, 1);
        l.ResourceBarrier(&[uav(), transition(&sizes, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        l.CopyBufferRegion(&sizes_back, 0, &sizes, 0, 16);
        if !on("split") {
            trace(l);
        }
    });
    println!("built");
    if on("split") {
        run(&g, trace);
        println!("traced");
    }
    let read = |r: &ID3D12Resource, n: usize| -> Vec<u32> {
        unsafe {
            let mut p = std::ptr::null_mut();
            r.Map(0, None, Some(&mut p)).unwrap();
            std::slice::from_raw_parts(p.cast::<u32>(), n).to_vec()
        }
    };
    let s = read(&sizes_back, 4);
    println!("compacted sizes {s:?}");
    assert!(on("plainas") || (s[0] > 0 && s[2] > 0), "the sizes reach their copy");
    forms.iter().zip(&back).map(|(_, b)| read(b, OUT as usize / 4)).collect()
}

/// The bindings of a container by its PSV0 part: kind, space, first and last register.
fn bindings(c: &[u8]) -> Vec<(u32, u32, u32, u32)> {
    let w = |at: usize| u32::from_le_bytes(c[at..at + 4].try_into().unwrap());
    for k in 0..w(28) as usize {
        let at = w(32 + k * 4) as usize;
        if &c[at..at + 4] == b"PSV0" {
            let p = at + 8;
            let info = w(p) as usize;
            let count = w(p + 4 + info) as usize;
            let stride = w(p + 8 + info) as usize;
            return (0..count).map(|i| p + 12 + info + i * stride).map(|a| (w(a), w(a + 4), w(a + 8), w(a + 12))).collect();
        }
    }
    Vec::new()
}

#[test]
#[ignore = "the software adapter's run"]
fn both_builds_of_the_thirteen_make_pipelines() {
    let g = gpu();
    let folder = dir("SHADER_REPLACE");
    let mut made = 0;
    for h in [
        "02737aba304c298a", "306e8053bb5c7b83", "3592426e3e9142d8", "36f04a4ed0ad1d9b", "3adb6fc86da11a5b", "3d121c93c7f9a057",
        "9ac4b1d124bf5473", "a1b20bc47e3c9597", "a74a0746279f960d", "aeb93e0888250bd3", "b58eb3ca6ee46427", "be59cd593738e557",
        "f22a76fcb967ee59",
    ] {
        for sub in ["", "intel"] {
            let path: &Path = &folder.join(sub).join(format!("{h}.compute.dxil"));
            let dxil = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let mut params = Vec::new();
            let mut samplers = 0;
            for (kind, space, lo, hi) in bindings(&dxil) {
                for r in lo..=hi {
                    match kind {
                        1 => samplers = samplers.max(r + 1),
                        2 => params.push(param(D3D12_ROOT_PARAMETER_TYPE_CBV, r, space)),
                        3..=5 | 10 => params.push(param(D3D12_ROOT_PARAMETER_TYPE_SRV, r, space)),
                        _ => params.push(param(D3D12_ROOT_PARAMETER_TYPE_UAV, r, space)),
                    }
                }
            }
            let root = root(&g.device, &params, samplers, true);
            let began = std::time::Instant::now();
            match pipeline(&g.device, &root, &dxil) {
                Ok(_) => made += 1,
                Err(e) => println!("{h} {sub}: {e}"),
            }
            println!("{h} {:5} {} bytes, {} bindings, {:?}", sub, dxil.len(), params.len(), began.elapsed());
        }
    }
    assert_eq!(made, 26);
}
