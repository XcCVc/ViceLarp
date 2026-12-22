//! Three frames drawn on a device with the title's barriers around every use:
//! the picture, with enhanced barriers and with legacy ones
//! ([`super::legacy`]), and no word of the debug layer's on the latter.
//!
//! # Who judges the states
//!
//! `cargo test -p larp-gpu --lib -- --ignored --exact --nocapture
//! barriers::frame_hardware_test::legacy_barriers_draw_the_same_picture_and_no_message`
//! starts each part below as a process of its own, once with the device's
//! barriers and once with legacy ones, and compares what was said and drawn.
//! A new part is two tests of its own ([`listened_to`]) and a line in that
//! one. On Windows with the debug layer installed the debug layer judges, with
//! `LARP_D3D12_GBV=1` also what a shader finds on the card. The test says
//! "listening" with what it has: "no debug layer on this host" is no verdict.
//!
//! Wine has no debug layer. There the states were judged by vkd3d-proton with
//! a patch that is not in the repository: it follows the legacy state of every
//! subresource over the lists as they run, by D3D12's rules of promotion and
//! decay, for each transition, draw's target, copy, clear, resolve, discard and
//! indirect argument. What a shader reads or writes through a view it does not
//! follow: only the debug layer on the card judges that. The patch's own
//! variable, `TEST_OLD_CARD=1`, turns it on and has the driver report a card
//! without enhanced barriers and relaxed casting; `LARP_ALLOW_NO_RT=1` lets
//! that run, `VKD3D_DEBUG=err` shows its lines. Each wrong state is a line
//! `STATE WRONG`, and each submission ends in a `STATE TOTAL` that must say
//! "textures wrong 0". Any test may be run so, one process each.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Foundation::RECT;
use windows::core::{Interface, PCSTR, s};

use super::scope_hardware_test::TitleTexture;
use super::*;
use crate::host::{Host, HostList, host};

/// Pixels a side of the picture.
const SIDE: u32 = 256;
/// What the picture holds: rows of 4-byte texels.
type Picture = Vec<[u8; 4]>;

const SHADERS: &str = r"
cbuffer Frame : register(b0) { uint frame; };
cbuffer Tint : register(b1) { float4 tint; };
Texture2D<float4> scene : register(t0);
Texture2D<float4> half_scene : register(t1);
Texture2D<float> depth : register(t2);
Texture2DArray<uint> layers : register(t3);
ByteAddressBuffer table : register(t4);
RWTexture2DArray<uint> made : register(u0);
RWByteAddressBuffer data : register(u1);

struct Vertex { float4 at : SV_Position; float4 colour : COLOR; };

// Two triangles that overlap: the first is the nearer one.
Vertex triangles(uint id : SV_VertexID) {
    static const float2 corners[3] = { float2(-0.6, -0.6), float2(0, 0.7), float2(0.6, -0.6) };
    bool near = id < 3;
    Vertex v;
    v.at = float4(corners[id % 3] + (near ? float2(-0.3, 0) : float2(0.3, 0)), near ? 0.25 : 0.75, 1);
    v.colour = near ? float4(0.2 * (frame + 1), 1, 0, 1) : float4(1, 0, 0.2 * (frame + 1), 1);
    return v;
}
float4 plain(Vertex v) : SV_Target { return v.colour; }

Vertex covering(uint id : SV_VertexID) {
    Vertex v;
    v.at = float4(id == 1 ? 3 : -1, id == 2 ? 3 : -1, 0, 1);
    v.colour = 0;
    return v;
}
float4 halved(Vertex v) : SV_Target {
    int2 at = int2(v.at.xy) * 2;
    return (scene.Load(int3(at, 0)) + scene.Load(int3(at + 1, 0))) / 2;
}

[numthreads(8, 8, 1)]
void gather(uint3 at : SV_DispatchThreadID) {
    uint4 c = uint4(half_scene.Load(int3(at.xy, 0)) * 255 + 0.5);
    made[uint3(at.xy, 0)] = c.r | c.g << 8 | c.b << 16;
    made[uint3(at.xy, 1)] = uint(depth.Load(int3(at.xy * 2, 0)) * 100 + 0.5);
}
// Reads what the pass before wrote, through the same view.
[numthreads(8, 8, 1)]
void again(uint3 at : SV_DispatchThreadID) {
    made[uint3(at.xy, 1)] = made[uint3(at.xy, 1)] * 2 + (made[uint3(at.xy, 0)] >> 8 & 1);
}
// A draw's arguments, a constant buffer and a table of numbers.
[numthreads(64, 1, 1)]
void tables(uint at : SV_DispatchThreadID) {
    if (at == 0) {
        data.Store4(0, uint4(3, 1, 0, 0));
        data.Store4(256, asuint(float4(1, 0.5, 1, 0)));
    }
    data.Store(512 + at * 4, at * 3 + frame);
}

float4 last(Vertex v) : SV_Target {
    int2 at = int2(v.at.xy) / 2;
    uint c = layers.Load(int4(at, 0, 0));
    float3 colour = float3(c & 255, c >> 8 & 255, c >> 16 & 255) / 255 * tint.rgb;
    uint near = layers.Load(int4(at, 1, 0));
    uint number = table.Load(512 + (uint(v.at.y) / 4) * 4);
    return float4(colour.rg, colour.b / 2 + near / 512.0, number / 255.0);
}
";

type Side = (u32, u32, u32);
const NOTHING: Side = (SYNC_NONE, ACCESS_NO_ACCESS, LAYOUT_UNDEFINED);
const TARGET: Side = (SYNC_RENDER_TARGET, ACCESS_RENDER_TARGET, LAYOUT_RENDER_TARGET);
const DEPTH: Side = (SYNC_DEPTH_STENCIL, ACCESS_DEPTH_STENCIL_WRITE, LAYOUT_DEPTH_STENCIL_WRITE);
const UNORDERED: Side = (SYNC_COMPUTE_SHADING, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS);
const READ: Side = (SYNC_ALL_SHADING, ACCESS_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE);
const COPY_FROM: Side = (SYNC_COPY, ACCESS_COPY_SOURCE, LAYOUT_COPY_SOURCE);
const DISCARD: u32 = 1;
/// Mip level `n` of a texture of one slice.
const fn mip(n: u32) -> [u32; 6] {
    [n, 1, 0, 1, 0, 1]
}
/// What the last pass reads the buffer as: a draw's arguments, a constant
/// buffer and a shader resource.
const FETCHED: [u32; 2] =
    [SYNC_EXECUTE_INDIRECT | SYNC_ALL_SHADING, ACCESS_INDIRECT_ARGUMENT | 0x2 | ACCESS_SHADER_RESOURCE];

/// A call of the title's: buffer waits (each `[sync; 2], [access; 2]`, on
/// one buffer), then texture entries.
fn title_call(list: &HostList, waits: &[([u32; 2], [u32; 2])], textures: &[TextureRecord]) {
    let buffers: Vec<BufferRecord> = waits
        .iter()
        .map(|&(sync, access)| BufferRecord { sync, access, resource: 0x1000, offset: 0, size: u64::MAX })
        .collect();
    let mut groups = Vec::new();
    if !buffers.is_empty() {
        groups.push(Group { kind: GROUP_BUFFER, count: buffers.len() as u32, records: buffers.as_ptr().cast() });
    }
    if !textures.is_empty() {
        groups.push(Group { kind: GROUP_TEXTURE, count: textures.len() as u32, records: textures.as_ptr().cast() });
    }
    title_groups(list, groups.len() as u32, groups.as_ptr().cast());
}

fn part(entry: TextureRecord, sub: [u32; 6]) -> TextureRecord {
    TextureRecord { sub, ..entry }
}

struct Scene {
    root: ID3D12RootSignature,
    triangles: ID3D12PipelineState,
    halved: ID3D12PipelineState,
    last: ID3D12PipelineState,
    gather: ID3D12PipelineState,
    again: ID3D12PipelineState,
    tables: ID3D12PipelineState,
    draw: ID3D12CommandSignature,
    heap: ID3D12DescriptorHeap,
    /// The bytes between two views.
    step: u32,
    /// Two mips, drawn into.
    scene: TitleTexture,
    depth: TitleTexture,
    /// Two slices of numbers.
    layers: TitleTexture,
    picture: TitleTexture,
    /// The title's memory: arguments, constants, a table.
    data: ID3D12Resource,
}

/// The name of [`Scene::data`], for what the debug layer says of it
/// ([`KNOWN`]).
const DATA: &str = "stands for title memory";

/// `size` bytes made as the title's own memory is on the card
/// (`crate::shadow`), placed in a heap: said to be that ([`DATA`]).
fn title_memory(host: &Host, size: u64) -> ID3D12Resource {
    let heap = host.buffer_heap(crate::hostmem::Pool::Copies, size.next_multiple_of(1 << 16)).expect("a heap");
    let data = host.owned_title_buffer(size, Some((&heap, 0))).expect("a buffer");
    // One with memory of its own as well, the other way they are made.
    assert!(host.owned_title_buffer(size, None).is_some());
    // (`crate::host::name` names nothing unless asked for by a switch.)
    // SAFETY: a live buffer and a string that ends in a zero.
    unsafe { data.SetName(&windows::core::HSTRING::from(DATA)) }.unwrap();
    data
}

fn bytecode(code: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() }
}

impl Scene {
    fn new(host: &Host) -> Self {
        let texture = |format, flags, [side, slices, mips]: [u32; 3], made| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(side),
                Height: side,
                DepthOrArraySize: slices as u16,
                MipLevels: mips as u16,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            TitleTexture::of(&desc, made)
        };
        let target = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
        // Each made in another state than its first barrier leaves.
        let scene = texture(DXGI_FORMAT_R8G8B8A8_UNORM, target, [SIDE, 1, 2], D3D12_RESOURCE_STATE_COMMON);
        let depth = texture(
            DXGI_FORMAT_R32_TYPELESS,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            [SIDE, 1, 1],
            D3D12_RESOURCE_STATE_DEPTH_READ,
        );
        let layers = texture(
            DXGI_FORMAT_R32_UINT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            [SIDE / 2, 2, 1],
            D3D12_RESOURCE_STATE_COMMON,
        );
        let picture = texture(DXGI_FORMAT_R8G8B8A8_UNORM, target, [SIDE, 1, 1], D3D12_RESOURCE_STATE_RENDER_TARGET);
        let device = &host.device;
        let data = title_memory(host, 4096);

        let range = |kind, count| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            OffsetInDescriptorsFromTableStart: 0,
            ..Default::default()
        };
        let (reads, writes) = (range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 4), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1));
        let parameter = |kind, of| D3D12_ROOT_PARAMETER {
            ParameterType: kind,
            Anonymous: of,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let table = |range| D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: range },
        };
        let view = |register| D3D12_ROOT_PARAMETER_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 },
        };
        let constants = D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 1 },
        };
        let parameters = [
            parameter(D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS, constants),
            parameter(D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE, table(&reads)),
            parameter(D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE, table(&writes)),
            parameter(D3D12_ROOT_PARAMETER_TYPE_UAV, view(1)),
            parameter(D3D12_ROOT_PARAMETER_TYPE_SRV, view(4)),
            parameter(D3D12_ROOT_PARAMETER_TYPE_CBV, view(1)),
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: parameters.len() as u32,
            pParameters: parameters.as_ptr(),
            ..Default::default()
        };
        // SAFETY: descriptions and code that live through the calls.
        unsafe {
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes).unwrap();

            let compute = |entry: PCSTR| -> ID3D12PipelineState {
                let code = crate::host::compile(SHADERS, entry, s!("cs_5_0")).expect("a compute shader");
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: bytecode(&code),
                    ..Default::default()
                };
                device.CreateComputePipelineState(&desc).unwrap()
            };
            let graphics = |vertex: PCSTR, pixel: PCSTR, tested: bool| -> ID3D12PipelineState {
                let vertex = crate::host::compile(SHADERS, vertex, s!("vs_5_0")).expect("a vertex shader");
                let pixel = crate::host::compile(SHADERS, pixel, s!("ps_5_0")).expect("a pixel shader");
                let mut blend = D3D12_BLEND_DESC::default();
                blend.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
                let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
                formats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
                let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: bytecode(&vertex),
                    PS: bytecode(&pixel),
                    BlendState: blend,
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC {
                        FillMode: D3D12_FILL_MODE_SOLID,
                        CullMode: D3D12_CULL_MODE_NONE,
                        DepthClipEnable: true.into(),
                        ..Default::default()
                    },
                    DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                        DepthEnable: tested.into(),
                        DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                        DepthFunc: D3D12_COMPARISON_FUNC_LESS,
                        ..Default::default()
                    },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 1,
                    RTVFormats: formats,
                    DSVFormat: if tested { DXGI_FORMAT_D32_FLOAT } else { DXGI_FORMAT_UNKNOWN },
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                };
                device.CreateGraphicsPipelineState(&desc).unwrap()
            };

            let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DRAW, ..Default::default() };
            let signature = D3D12_COMMAND_SIGNATURE_DESC {
                ByteStride: size_of::<D3D12_DRAW_ARGUMENTS>() as u32,
                NumArgumentDescs: 1,
                pArgumentDescs: &argument,
                NodeMask: 0,
            };
            let mut draw: Option<ID3D12CommandSignature> = None;
            device.CreateCommandSignature(&signature, None, &mut draw).unwrap();

            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: 5,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .unwrap();
            let step = device.GetDescriptorHandleIncrementSize(kind);
            let slot = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + (i * step) as usize,
            };
            let flat = |format, mip| D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: mip, MipLevels: 1, ..Default::default() },
                },
            };
            for level in 0..2 {
                let desc = flat(DXGI_FORMAT_R8G8B8A8_UNORM, level);
                device.CreateShaderResourceView(&scene.1.texture, Some(&desc), slot(level));
            }
            device.CreateShaderResourceView(&depth.1.texture, Some(&flat(DXGI_FORMAT_R32_FLOAT, 0)), slot(2));
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2DArray: D3D12_TEX2D_ARRAY_SRV { MipLevels: 1, ArraySize: 2, ..Default::default() },
                },
            };
            device.CreateShaderResourceView(&layers.1.texture, Some(&desc), slot(3));
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2DArray: D3D12_TEX2D_ARRAY_UAV { ArraySize: 2, ..Default::default() },
                },
            };
            device.CreateUnorderedAccessView(&layers.1.texture, None, Some(&desc), slot(4));
            Scene {
                triangles: graphics(s!("triangles"), s!("plain"), true),
                halved: graphics(s!("covering"), s!("halved"), false),
                last: graphics(s!("covering"), s!("last"), false),
                gather: compute(s!("gather")),
                again: compute(s!("again")),
                tables: compute(s!("tables")),
                root,
                draw: draw.unwrap(),
                heap,
                step,
                scene,
                depth,
                layers,
                picture,
                data,
            }
        }
    }

    fn bind(&self, list: &HostList, frame: u32) {
        // SAFETY: an open list and objects that outlive the submission.
        unsafe {
            let l = &list.list;
            l.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            l.SetGraphicsRootSignature(&self.root);
            l.SetComputeRootSignature(&self.root);
            l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let start = self.heap.GetGPUDescriptorHandleForHeapStart();
            let writes = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: start.ptr + u64::from(4 * self.step) };
            let at = self.data.GetGPUVirtualAddress();
            l.SetGraphicsRoot32BitConstant(0, frame, 0);
            l.SetComputeRoot32BitConstant(0, frame, 0);
            l.SetGraphicsRootDescriptorTable(1, start);
            l.SetComputeRootDescriptorTable(1, start);
            l.SetComputeRootDescriptorTable(2, writes);
            l.SetComputeRootUnorderedAccessView(3, at);
            l.SetGraphicsRootShaderResourceView(4, at);
            l.SetGraphicsRootConstantBufferView(5, at + 256);
        }
    }

    /// `texture`'s mip level `level` is what is drawn into, all of it.
    fn draw_into(&self, host: &Host, list: &HostList, texture: &TitleTexture, level: u32) {
        let desc = D3D12_RENDER_TARGET_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_RTV { MipSlice: level, PlaneSlice: 0 },
            },
        };
        let view = host.rtv(0, Some(&texture.1.texture), Some(&desc));
        let side = SIDE >> level;
        let port = D3D12_VIEWPORT { Width: side as f32, Height: side as f32, MaxDepth: 1.0, ..Default::default() };
        let all = RECT { left: 0, top: 0, right: side as i32, bottom: side as i32 };
        // SAFETY: an open list; the view was made on this thread just now.
        unsafe {
            list.list.OMSetRenderTargets(1, Some(&view), false, None);
            list.list.RSSetViewports(&[port]);
            list.list.RSSetScissorRects(&[all]);
        }
    }

    /// The scene, its half-size level, and what compute makes of them.
    fn first_list(&self, host: &Host, frame: u32) -> HostList {
        let mut list = host.new_list().unwrap();
        list.mark_title();
        self.bind(&list, frame);
        let (scene, depth, layers) = (&self.scene, &self.depth, &self.layers);
        // Out of no layout, though the last frame left each in another.
        title_call(&list, &[], &[scene.entry(NOTHING, TARGET, DISCARD), depth.entry(NOTHING, DEPTH, DISCARD)]);
        self.draw_into(host, &list, scene, 0);
        let desc = D3D12_DEPTH_STENCIL_VIEW_DESC {
            Format: DXGI_FORMAT_D32_FLOAT,
            ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        // SAFETY: an open list; views made on this thread just now.
        unsafe {
            let l = &list.list;
            let target = host.rtv(0, Some(&scene.1.texture), None);
            let depths = host.dsv(&depth.1.texture, Some(&desc));
            l.OMSetRenderTargets(1, Some(&target), false, Some(&depths));
            l.ClearRenderTargetView(target, &[0.0, 0.0, 1.0, 1.0], None);
            l.ClearDepthStencilView(depths, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
            l.SetPipelineState(&self.triangles);
            l.DrawInstanced(6, 1, 0, 0);
        }
        // One level read while the next is drawn into.
        title_call(&list, &[], &[part(scene.entry(TARGET, READ, 0), mip(0))]);
        self.draw_into(host, &list, scene, 1);
        // SAFETY: as above.
        unsafe {
            list.list.SetPipelineState(&self.halved);
            list.list.DrawInstanced(3, 1, 0, 0);
        }
        title_call(
            &list,
            &[],
            &[
                part(scene.entry(TARGET, READ, 0), mip(1)),
                depth.entry(DEPTH, READ, 0),
                layers.entry(NOTHING, UNORDERED, 0),
            ],
        );
        // SAFETY: as above.
        unsafe {
            list.list.SetPipelineState(&self.gather);
            list.list.Dispatch(SIDE / 16, SIDE / 16, 1);
        }
        title_call(&list, &[], &[layers.entry(UNORDERED, UNORDERED, 0)]);
        // SAFETY: as above.
        unsafe {
            list.list.SetPipelineState(&self.again);
            list.list.Dispatch(SIDE / 16, SIDE / 16, 1);
        }
        list.close();
        list
    }

    /// The picture, by a draw whose arguments, constants and table a shader
    /// of this list wrote; its left quarter again with constants and a table
    /// a copy wrote. Into `texels` once the list has run.
    fn last_list(&self, host: &Host, frame: u32, texels: &mut [u8]) -> HostList {
        let mut list = host.new_list().unwrap();
        list.mark_title();
        self.bind(&list, frame);
        // SAFETY: an open list and objects that outlive the submission.
        unsafe {
            list.list.SetPipelineState(&self.tables);
            list.list.Dispatch(1, 1, 1);
        }
        title_call(
            &list,
            &[([SYNC_COMPUTE_SHADING, FETCHED[0]], [ACCESS_UNORDERED_ACCESS, FETCHED[1]])],
            &[self.layers.entry(UNORDERED, READ, 0), self.picture.entry(NOTHING, TARGET, DISCARD)],
        );
        self.draw_into(host, &list, &self.picture, 0);
        // SAFETY: as above.
        unsafe {
            list.list.SetPipelineState(&self.last);
            list.list.ExecuteIndirect(&self.draw, 1, &self.data, 0, None, 0);
        }
        title_call(&list, &[([FETCHED[0], SYNC_COPY], [FETCHED[1], ACCESS_COPY_DEST])], &[]);
        let (source, bytes) = list.upload(host, 512).unwrap();
        // SAFETY: 512 mapped bytes; ranges inside both buffers.
        unsafe {
            bytes.cast::<[f32; 4]>().write_unaligned([0.5, 1.0, 1.0, 0.0]);
            for i in 0..64 {
                bytes.add(256 + i * 4).cast::<u32>().write_unaligned(255 - i as u32 - frame);
            }
            list.list.CopyBufferRegion(&self.data, 256, &source, 0, 16);
            list.list.CopyBufferRegion(&self.data, 512, &source, 256, 256);
        }
        title_call(
            &list,
            &[([SYNC_COPY, SYNC_ALL_SHADING], [ACCESS_COPY_DEST, 0x2 | ACCESS_SHADER_RESOURCE])],
            &[],
        );
        let quarter = RECT { left: 0, top: 0, right: (SIDE / 4) as i32, bottom: SIDE as i32 };
        // SAFETY: as above.
        unsafe {
            list.list.RSSetScissorRects(&[quarter]);
            list.list.DrawInstanced(3, 1, 0, 0);
        }
        title_call(&list, &[], &[self.picture.entry(TARGET, COPY_FROM, 0)]);
        let (buffer, placed) = crate::capture::read_back(&host.device, &list.list, &self.picture.1.texture).unwrap();
        let row = SIDE as usize * 4;
        assert_eq!(texels.len(), row * SIDE as usize);
        list.defer_read_back(buffer, texels.as_mut_ptr(), [row, SIDE as usize, placed.Footprint.RowPitch as usize]);
        list.close();
        list
    }

    /// The first level read by a shader while the title has it to copy from:
    /// a mistake made on purpose, that no card minds, to hear whether the
    /// debug layer judges states on the card ([`ASKED_OF_THE_CARD`]).
    fn read_in_a_wrong_state(&self, host: &Host) {
        let mut list = host.new_list().unwrap();
        list.mark_title();
        self.bind(&list, 0);
        title_call(&list, &[], &[self.scene.entry(READ, COPY_FROM, 0), self.layers.entry(READ, UNORDERED, 0)]);
        // SAFETY: an open list and objects that outlive the submission.
        unsafe {
            list.list.SetPipelineState(&self.gather);
            list.list.Dispatch(1, 1, 1);
        }
        list.close();
        ON_PURPOSE.store(true, Relaxed);
        host.execute(&[&list]);
        // (It reads what the card found once the lists have run.)
        std::thread::sleep(std::time::Duration::from_millis(500));
        ON_PURPOSE.store(false, Relaxed);
        let found = FOUND_BY_THE_CARD.load(Relaxed);
        eprintln!(
            "GPU-based validation of states: {}",
            if found { "on (it found the mistake made on purpose)" } else { "NOT ON (a mistake made on purpose went unsaid)" }
        );
    }

    /// The first level read in the common layout by a pixel shader, that draws
    /// it into the second, then left behind any access to be drawn into.
    fn read_by_a_draw_in_the_common_layout(&self, host: &Host) {
        let scene = &self.scene;
        let mut list = host.new_list().unwrap();
        list.mark_title();
        self.bind(&list, 0);
        let clear = |colour: f32| {
            // SAFETY: an open list; a view made on this thread just now.
            unsafe {
                let target = host.rtv(0, Some(&scene.1.texture), None);
                list.list.ClearRenderTargetView(target, &[colour; 4], None);
            }
        };
        title_call(&list, &[], &[scene.entry(NOTHING, TARGET, DISCARD)]);
        clear(1.0);
        title_call(&list, &[], &[part(scene.entry(TARGET, ANY, 0), mip(0))]);
        self.draw_into(host, &list, scene, 1);
        list.uses(
            scene.guest(),
            &scene.1,
            (D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE).0 as u32,
        );
        // SAFETY: an open list and objects that outlive the submission.
        unsafe {
            list.list.SetPipelineState(&self.halved);
            list.list.DrawInstanced(3, 1, 0, 0);
        }
        title_call(&list, &[], &[part(scene.entry(ANY, TARGET, 0), mip(0))]);
        clear(0.0);
        title_call(&list, &[], &[scene.entry(TARGET, COPY_FROM, 0)]);
        let (mut first, mut second) = (Vec::new(), Vec::new());
        copied(host, &list, scene, 0, Err(&mut first));
        copied(host, &list, scene, 1, Err(&mut second));
        list.close();
        host.execute(&[&list]);
        assert!(first.iter().all(|&byte| byte == 0), "the first level was not cleared again");
        eprintln!("picture of the common layout: {:016x}", hash(&second.as_chunks::<4>().0.to_vec()));
        assert!(second.iter().any(|&byte| byte != 0), "the draw did not read the first level");
    }

    fn frame(&self, host: &Host, frame: u32) -> Picture {
        let mut texels = vec![0xAAu8; (SIDE * SIDE * 4) as usize];
        // The lists run in one order and are recorded in either.
        let (first, last);
        if frame.is_multiple_of(2) {
            first = self.first_list(host, frame);
            last = self.last_list(host, frame, &mut texels);
        } else {
            last = self.last_list(host, frame, &mut texels);
            first = self.first_list(host, frame);
        }
        host.execute(&[&first, &last]);
        texels.as_chunks::<4>().0.to_vec()
    }
}

/// The texel the last pass makes of `colour` (its three bytes) and the
/// depth `near` (hundredths) at row `y`: in the left quarter from what the
/// copy wrote, else from what the shader wrote.
fn expected(colour: [f64; 3], near: u32, [x, y]: [u32; 2], frame: u32) -> [f64; 4] {
    let copied = x < SIDE / 4;
    let tint = if copied { [0.5, 1.0, 1.0] } else { [1.0, 0.5, 1.0] };
    let numbers = near * 2 + (colour[1].round() as u32 & 1);
    let number = if copied { 255 - y / 4 - frame } else { y / 4 * 3 + frame };
    [
        colour[0] * tint[0],
        colour[1] * tint[1],
        colour[2] * tint[2] / 2.0 + f64::from(numbers) / 512.0 * 255.0,
        f64::from(number),
    ]
}

fn check(picture: &Picture, frame: u32) {
    let step = 0.2 * f64::from(frame + 1) * 255.0;
    // Clear colour, the nearer triangle alone, the farther alone, and where
    // they overlap the nearer, in the left quarter and right of it.
    for (what, at, colour, near) in [
        ("cleared", [4, 4], [0.0, 0.0, 255.0], 100),
        ("cleared, right", [250, 250], [0.0, 0.0, 255.0], 100),
        ("nearer, copied tint", [48, 180], [step, 255.0, 0.0], 25),
        ("nearer", [80, 120], [step, 255.0, 0.0], 25),
        ("farther", [190, 160], [255.0, 0.0, step], 75),
        ("overlap", [128, 180], [step, 255.0, 0.0], 25),
    ] {
        let texel = picture[(at[1] * SIDE + at[0]) as usize];
        let expected = expected(colour, near, at, frame);
        for (got, wanted) in texel.iter().zip(expected) {
            assert!((f64::from(*got) - wanted).abs() <= 1.5, "frame {frame}, {what} {at:?}: {texel:?}, not {expected:?}");
        }
    }
}

/// FNV-1a: a name for a picture. (Two devices may round an average that lies
/// between two values each its own way: for comparisons on one device.)
fn hash(picture: &Picture) -> u64 {
    picture.as_flattened().iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Draws the frames, checks them, and says what each picture is, for a
/// comparison between runs.
fn draw_frames() {
    let host = host().expect("a D3D12 host");
    let mode = if legacy::on() { "legacy" } else { "enhanced" };
    let scene = Scene::new(host);
    legacy::take_counts();
    for frame in 0..3 {
        let picture = scene.frame(host, frame);
        let counts = legacy::take_counts();
        // To look at: P6, no alpha.
        let mut file = format!("P6 {SIDE} {SIDE} 255\n").into_bytes();
        picture.iter().for_each(|texel| file.extend(&texel[..3]));
        let _ = std::fs::write(std::env::temp_dir().join(format!("larp-frame-{mode}-{frame}.ppm")), file);
        eprintln!("picture {frame}: {:016x}", hash(&picture));
        eprintln!("barriers {mode} {frame}: {counts:?}");
        check(&picture, frame);
        assert_eq!(legacy::on(), counts.calls != 0, "the calls translated: {counts:?}");
    }
    read_in_the_common_layout(host);
    said_counts("a texture kept in the common layout");
    read_behind_shader_writes(host);
    let counts = said_counts("shaders' reads behind shaders' writes");
    assert!(!legacy::on() || counts.stalls_for_shader_reads == PARTS - 1, "{counts:?}");
    if ASKED_OF_THE_CARD.load(Relaxed) {
        scene.read_in_a_wrong_state(host);
    }
    // SAFETY: a live device.
    unsafe { host.device.GetDeviceRemovedReason() }.unwrap();
}

/// Says and returns the legacy barriers counted since the last time.
fn said_counts(what: &str) -> legacy::Counts {
    let counts = legacy::take_counts();
    let mode = if legacy::on() { "legacy" } else { "enhanced" };
    eprintln!("barriers {mode}, {what}: {counts:?}");
    counts
}

/// Parts of the title's memory [`read_behind_shader_writes`] fills one from
/// the other.
const PARTS: u64 = 6;

/// Shaders read what shaders wrote just before, in one buffer of the layer's
/// as the title's memory is: each part is made of the one before it, with
/// nothing but the title's wait of an unordered access for a shader resource
/// read in between.
fn read_behind_shader_writes(host: &Host) {
    const NUMBERS: u32 = 4096;
    const BYTES: u64 = NUMBERS as u64 * 4;
    const STEP: &str = r"
cbuffer Of : register(b0) { uint first; };
ByteAddressBuffer from : register(t0);
RWByteAddressBuffer to : register(u0);
[numthreads(64, 1, 1)]
void step(uint i : SV_DispatchThreadID) {
    to.Store(i * 4, first != 0 ? first + i : from.Load(i * 4) * 3 + i);
}
";
    let view = D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } };
    let number = D3D12_ROOT_PARAMETER_0 {
        Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 1 },
    };
    let parameters = [
        (D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS, number),
        (D3D12_ROOT_PARAMETER_TYPE_SRV, view),
        (D3D12_ROOT_PARAMETER_TYPE_UAV, view),
    ]
    .map(|(kind, of)| D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        Anonymous: of,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    });
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: parameters.len() as u32,
        pParameters: parameters.as_ptr(),
        ..Default::default()
    };
    let code = crate::host::compile(STEP, s!("step"), s!("cs_5_0")).expect("a compute shader");
    let data = title_memory(host, PARTS * BYTES);
    let back = host.read_back_buffer(crate::hostmem::Pool::ReadBack, BYTES).expect("a buffer");
    let mut list = host.new_list().unwrap();
    list.mark_title();
    let mut numbers = vec![0u32; NUMBERS as usize];
    // SAFETY: descriptions and code that live through the calls; an open
    // list, and what it names outlives its submission.
    let (_root, _pipeline) = unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes).unwrap();
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: bytecode(&code),
            ..Default::default()
        };
        let pipeline: ID3D12PipelineState = host.device.CreateComputePipelineState(&desc).unwrap();
        let l = &list.list;
        l.SetComputeRootSignature(&root);
        l.SetPipelineState(&pipeline);
        let at = |part: u64| data.GetGPUVirtualAddress() + part * BYTES;
        for part in 0..PARTS {
            // The first is made of nothing: its numbers from 7 on.
            l.SetComputeRoot32BitConstant(0, if part == 0 { 7 } else { 0 }, 0);
            l.SetComputeRootShaderResourceView(1, at(part.saturating_sub(1)));
            l.SetComputeRootUnorderedAccessView(2, at(part));
            if part != 0 {
                let wait = ([SYNC_COMPUTE_SHADING; 2], [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE]);
                title_call(&list, &[wait], &[]);
            }
            l.Dispatch(NUMBERS / 64, 1, 1);
        }
        title_call(
            &list,
            &[([SYNC_COMPUTE_SHADING, SYNC_COPY], [ACCESS_UNORDERED_ACCESS, ACCESS_COPY_SOURCE])],
            &[],
        );
        l.CopyBufferRegion(&back, 0, &data, (PARTS - 1) * BYTES, BYTES);
        (root, pipeline)
    };
    list.defer_read_back(back, numbers.as_mut_ptr().cast(), [BYTES as usize, 1, BYTES as usize]);
    list.close();
    host.execute(&[&list]);
    for (i, &number) in (0u32..).zip(&numbers) {
        let expected = (1..PARTS).fold(7 + i, |n, _| n.wrapping_mul(3).wrapping_add(i));
        assert_eq!(number, expected, "number {i} of the last part");
    }
}

/// A texture kept in the common layout, as one the title streams is: read
/// there, then written again in the same submission, with each read's bytes
/// checked. (Legacy barriers have it promoted by the read.)
fn read_in_the_common_layout(host: &Host) {
    const LEFT: u32 = 64;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(LEFT),
        Height: LEFT,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    const WRITE: Side = (SYNC_COPY, ACCESS_COPY_DEST, LAYOUT_COPY_DEST);
    const KEPT: Side = (SYNC_COPY, ACCESS_COPY_SOURCE, LAYOUT_COMMON);
    const UNUSED: Side = (SYNC_NONE, ACCESS_NO_ACCESS, LAYOUT_COMMON);
    let kept = TitleTexture::of(&desc, D3D12_RESOURCE_STATE_COMMON);
    let mut list = host.new_list().unwrap();
    list.mark_title();
    let row = LEFT as usize * 4;
    let mut read = [0u8, 0].map(|byte| vec![byte; row * LEFT as usize]);
    let mut from = UNUSED;
    for (value, texels) in [0x3Cu8, 0xA5].into_iter().zip(&mut read) {
        title_call(&list, &[], &[kept.entry(from, WRITE, 0)]);
        let (source, bytes) = list.upload(host, row as u64 * u64::from(LEFT)).unwrap();
        let mut placed = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        // SAFETY: mapped bytes of that size; an open list, and both ends
        // outlive its submission.
        unsafe {
            std::ptr::write_bytes(bytes, value, row * LEFT as usize);
            host.device.GetCopyableFootprints(&desc, 0, 1, 0, Some(&mut placed), None, None, None);
            assert_eq!(placed.Footprint.RowPitch as usize, row);
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&kept.1.texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let of = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&source),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: placed },
            };
            list.list.CopyTextureRegion(&to, 0, 0, 0, &of, None);
        }
        title_call(&list, &[], &[kept.entry(WRITE, KEPT, 0)]);
        let (buffer, placed) = crate::capture::read_back(&host.device, &list.list, &kept.1.texture).unwrap();
        list.defer_read_back(buffer, texels.as_mut_ptr(), [row, LEFT as usize, placed.Footprint.RowPitch as usize]);
        from = KEPT;
    }
    list.close();
    host.execute(&[&list]);
    for (value, texels) in [0x3Cu8, 0xA5].iter().zip(&read) {
        assert!(texels.iter().all(|byte| byte == value), "a texture kept in the common layout: not {value:#x}");
    }
}

/// In the common layout with any access: what an entry says that does not say
/// what was done there.
const ANY: Side = (SYNC_ALL, ACCESS_COMMON, LAYOUT_COMMON);

/// A copy in `list` of all of subresource `sub` of `texture`, which the list
/// uses for it with no barrier: `byte` everywhere, or out into `texels` once
/// the list has run.
fn copied(host: &Host, list: &HostList, texture: &TitleTexture, sub: u32, what: Result<u8, &mut Vec<u8>>) {
    // SAFETY: a plain query, mapped bytes of the size it gives, an open list,
    // and both ends outlive its submission.
    unsafe {
        let (mut placed, mut rows, mut row, mut size) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0, 0, 0);
        let desc = texture.1.texture.GetDesc();
        host.device.GetCopyableFootprints(
            &desc,
            sub,
            1,
            0,
            Some(&mut placed),
            Some(&mut rows),
            Some(&mut row),
            Some(&mut size),
        );
        let part = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&texture.1.texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: sub },
        };
        let rows_of = |buffer: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: placed },
        };
        let used = if what.is_ok() { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_COPY_SOURCE };
        list.uses_part(texture.guest(), &texture.1, Some(sub), used.0 as u32);
        match what {
            Ok(byte) => {
                let (buffer, bytes) = list.upload(host, size).unwrap();
                std::ptr::write_bytes(bytes, byte, size as usize);
                list.list.CopyTextureRegion(&part, 0, 0, 0, &rows_of(&buffer), None);
            }
            Err(texels) => {
                let buffer = host.read_back_buffer(crate::hostmem::Pool::ReadBack, size).unwrap();
                list.list.CopyTextureRegion(&rows_of(&buffer), 0, 0, 0, &part, None);
                texels.resize(row as usize * rows as usize, 0xEE);
                list.defer_read_back(buffer, texels.as_mut_ptr(), [row as usize, rows as usize, row as usize]);
            }
        }
    }
}

/// A texture whose entries leave the common layout without a word on what was
/// done there, or that has none between a copy's write in one submission and
/// a read in the next. The bytes of each read are checked; that each barrier
/// names the state D3D12 has the texture in is the debug layer's to say.
fn draw_in_the_common_layout() {
    let host = host().expect("a D3D12 host");
    let scene = Scene::new(host);
    let texture = TitleTexture::new(
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        1,
        D3D12_RESOURCE_STATE_COMMON,
    );
    legacy::take_counts();
    let run = |record: &mut dyn FnMut(&HostList)| {
        let mut list = host.new_list().unwrap();
        list.mark_title();
        record(&list);
        list.close();
        list
    };
    let clear = |list: &HostList, grey: u8| {
        list.uses(texture.guest(), &texture.1, D3D12_RESOURCE_STATE_RENDER_TARGET.0 as u32);
        // SAFETY: an open list; a view made on this thread just now.
        unsafe {
            let target = host.rtv(0, Some(&texture.1.texture), None);
            list.list.ClearRenderTargetView(target, &[f32::from(grey) / 255.0; 4], None);
        }
    };
    let mut read: [Vec<u8>; 7] = Default::default();
    let [a, b, c, d, e, f, g] = &mut read;
    // Written in one submission, read in the next.
    host.execute(&[&run(&mut |list| copied(host, list, &texture, 0, Ok(0x11)))]);
    host.execute(&[&run(&mut |list| copied(host, list, &texture, 0, Err(a)))]);
    // Written, and left by the same list.
    host.execute(&[&run(&mut |list| {
        copied(host, list, &texture, 0, Ok(0x22));
        title_call(list, &[], &[texture.entry(ANY, COPY_FROM, 0)]);
        copied(host, list, &texture, 0, Err(b));
        title_call(list, &[], &[texture.entry(COPY_FROM, ANY, 0)]);
    })]);
    // Left by a list of the same submission, and of the next.
    let written = run(&mut |list| copied(host, list, &texture, 0, Ok(0x33)));
    let left = run(&mut |list| {
        title_call(list, &[], &[texture.entry(ANY, COPY_FROM, 0)]);
        copied(host, list, &texture, 0, Err(c));
        title_call(list, &[], &[texture.entry(COPY_FROM, ANY, 0)]);
        copied(host, list, &texture, 0, Ok(0x44));
    });
    host.execute(&[&written, &left]);
    host.execute(&[&run(&mut |list| {
        title_call(list, &[], &[texture.entry(ANY, COPY_FROM, 0)]);
        copied(host, list, &texture, 0, Err(d));
        title_call(list, &[], &[texture.entry(COPY_FROM, ANY, 0)]);
    })]);
    // Read by one list, and taken to be drawn into by the next.
    let kept = run(&mut |list| copied(host, list, &texture, 0, Err(e)));
    let drawn = run(&mut |list| {
        title_call(list, &[], &[texture.entry(ANY, TARGET, 0)]);
        clear(list, 0x55);
        title_call(list, &[], &[texture.entry(TARGET, ANY, 0)]);
        copied(host, list, &texture, 0, Err(f));
        title_call(list, &[], &[texture.entry(ANY, ANY, 0)]);
        copied(host, list, &texture, 0, Ok(0x66));
    });
    host.execute(&[&kept, &drawn]);
    host.execute(&[&run(&mut |list| copied(host, list, &texture, 0, Err(g)))]);
    for (texels, value) in read.iter().zip([0x11u8, 0x22, 0x33, 0x44, 0x44, 0x55, 0x66]) {
        assert!(!texels.is_empty() && texels.iter().all(|byte| *byte == value), "not {value:#x}: {:x?}", &texels[..4]);
    }
    said_counts("textures left in the common layout behind any access");
    // Two mips in two states: one written by the submission before, one here,
    // left together, then one of them alone.
    let chain = TitleTexture::new(
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        2,
        D3D12_RESOURCE_STATE_COMMON,
    );
    let mut read: [Vec<u8>; 3] = Default::default();
    let [a, b, c] = &mut read;
    host.execute(&[&run(&mut |list| copied(host, list, &chain, 0, Ok(0x71)))]);
    host.execute(&[&run(&mut |list| {
        copied(host, list, &chain, 0, Err(a));
        copied(host, list, &chain, 1, Ok(0x72));
        title_call(list, &[], &[chain.entry(ANY, COPY_FROM, 0)]);
        copied(host, list, &chain, 1, Err(b));
        title_call(list, &[], &[chain.entry(COPY_FROM, ANY, 0)]);
        copied(host, list, &chain, 0, Ok(0x73));
        copied(host, list, &chain, 1, Ok(0x74));
        title_call(list, &[], &[part(chain.entry(ANY, COPY_FROM, 0), mip(0))]);
        copied(host, list, &chain, 0, Err(c));
        title_call(list, &[], &[part(chain.entry(COPY_FROM, ANY, 0), mip(0))]);
    })]);
    for (texels, value) in read.iter().zip([0x71u8, 0x72, 0x73]) {
        assert!(!texels.is_empty() && texels.iter().all(|byte| *byte == value), "not {value:#x}: {:x?}", &texels[..4]);
    }
    said_counts("mips left in the common layout behind any access");
    // A view in a format the host does not cast to, which shows a copy.
    let [written, view] = [
        (DXGI_FORMAT_R32_UINT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS),
        (DXGI_FORMAT_R9G9B9E5_SHAREDEXP, D3D12_RESOURCE_FLAG_NONE),
    ]
    .map(|(format, flags)| TitleTexture::new(format, flags, 2, D3D12_RESOURCE_STATE_COMMON));
    let mut read: [Vec<u8>; 3] = Default::default();
    let [a, b, c] = &mut read;
    host.execute(&[&run(&mut |list| {
        copied(host, list, &written, 0, Ok(0x81));
        copied(host, list, &written, 1, Ok(0x82));
        title_call(list, &[], &[written.entry(ANY, READ, 0)]);
        assert!(crate::texture::alias(list, view.guest(), written.guest()));
        copied(host, list, &view, 0, Err(a));
        copied(host, list, &view, 1, Err(b));
        title_call(list, &[], &[written.entry(READ, ANY, 0)]);
        copied(host, list, &written, 0, Ok(0x83));
        title_call(list, &[], &[written.entry(ANY, READ, 0)]);
        assert!(crate::texture::alias(list, view.guest(), written.guest()));
        copied(host, list, &view, 0, Err(c));
    })]);
    for (texels, value) in read.iter().zip([0x81u8, 0x82, 0x83]) {
        assert!(!texels.is_empty() && texels.iter().all(|byte| *byte == value), "not {value:#x}: {:x?}", &texels[..4]);
    }
    said_counts("a view that shows a copy");
    scene.read_by_a_draw_in_the_common_layout(host);
    said_counts("one read there by a pixel shader");
    // SAFETY: a live device.
    unsafe { host.device.GetDeviceRemovedReason() }.unwrap();
}

/// How a line of a message about [`Scene::data`] begins, and one of any other
/// ([`said`]).
///
/// The title's memory is written and read under one buffer of the layer's with
/// waits that name no resource, so with legacy barriers that buffer keeps the
/// state of its first use in a call: D3D12's rule broken, and known
/// (`legacy`'s notes, "The rule the title's buffers break"). Known is the one
/// message that says so, INVALID_SUBRESOURCE_STATE; any other about that
/// buffer is as good as one about anything else.
const KNOWN: &str = "debug layer (known), ";
/// The names of such buffers: the one of [`Scene`], and what `crate::shadow` calls its copies of
/// title memory where objects are named ([`named`]).
const TITLE_MEMORY: [&str; 3] = [DATA, "title memory 0x", "title buffer 0x"];
const NEW: &str = "debug layer, ";

/// Whether the debug layer is to judge the states a shader finds as well,
/// on the card (`LARP_D3D12_GBV`; the layer itself has it leave them out).
static ASKED_OF_THE_CARD: AtomicBool = AtomicBool::new(false);
/// [`Scene::read_in_a_wrong_state`] is under way; what was said of it.
static ON_PURPOSE: AtomicBool = AtomicBool::new(false);
static FOUND_BY_THE_CARD: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn said(
    _: D3D12_MESSAGE_CATEGORY,
    severity: D3D12_MESSAGE_SEVERITY,
    id: D3D12_MESSAGE_ID,
    description: PCSTR,
    _: *mut std::ffi::c_void,
) {
    if description.is_null() || severity.0 > D3D12_MESSAGE_SEVERITY_WARNING.0 {
        return;
    }
    // SAFETY: the info queue's string, ended by a zero.
    let text = unsafe { std::ffi::CStr::from_ptr(description.as_ptr().cast()) }.to_string_lossy();
    let known = if ON_PURPOSE.load(Relaxed) {
        FOUND_BY_THE_CARD.fetch_or(text.contains("GPU-BASED VALIDATION"), Relaxed);
        "debug layer (made on purpose), "
    } else if TITLE_MEMORY.iter().any(|name| text.contains(name)) && id == D3D12_MESSAGE_ID_INVALID_SUBRESOURCE_STATE {
        KNOWN
    } else {
        NEW
    };
    // One line a message, for the process that started this one.
    eprintln!("{known}ID {}, severity {}: {}", id.0, severity.0, text.replace(['\r', '\n'], " "));
}

/// `drawn` with the debug layer, where there is one: what it says is printed,
/// and judged by the process that started this one.
fn listened_to(barriers_are_legacy: bool, drawn: impl FnOnce()) {
    if barriers_are_legacy {
        legacy::turn_on();
    }
    let on_the_card = larp_core::switch::on("LARP_D3D12_GBV");
    // SAFETY: this process runs this test alone, and nothing has read them.
    unsafe {
        std::env::set_var("LARP_D3D12_DEBUG", "1");
        std::env::remove_var("LARP_D3D12_GBV");
    }
    if on_the_card {
        let mut layer: Option<ID3D12Debug1> = None;
        // SAFETY: before the process's device is made.
        if unsafe { D3D12GetDebugInterface(&mut layer) }.is_ok()
            && let Some(layer) = layer
        {
            // SAFETY: as above.
            unsafe { layer.SetEnableGPUBasedValidation(true) };
            ASKED_OF_THE_CARD.store(true, Relaxed);
        }
    }
    let host = host().expect("a D3D12 host");
    let queue = host.device.cast::<ID3D12InfoQueue1>().ok();
    eprintln!("listening: {}", if queue.is_some() { "yes" } else { "no debug layer on this host" });
    let mut cookie = 0;
    if let Some(queue) = &queue {
        // SAFETY: a callback that lives as long as the process.
        unsafe {
            queue.RegisterMessageCallback(
                Some(said),
                D3D12_MESSAGE_CALLBACK_IGNORE_FILTERS,
                std::ptr::null_mut(),
                &mut cookie,
            )
        }
        .unwrap();
    } else {
        // The tests' own listeners insist on one that is asked for.
        // SAFETY: as above; the host is made, and no other thread reads it.
        unsafe { std::env::remove_var("LARP_D3D12_DEBUG") };
    }
    legacy::take_counts();
    drawn();
    if let Some(queue) = &queue {
        // What the card found is said a little after the lists have run. At
        // the process's end the layer lists the objects still alive: no word
        // on what was drawn, and not listened to.
        std::thread::sleep(std::time::Duration::from_millis(500));
        // SAFETY: the callback registered above.
        unsafe { queue.UnregisterMessageCallback(cookie) }.unwrap();
        eprintln!("listened to the end");
    }
}

/// The layer's objects have their names in what the debug layer says of them, by which [`said`]
/// tells the title's memory from the layer's own. Before the process's device is made.
fn named() {
    // SAFETY: this process runs this test alone, and nothing has read it.
    unsafe { std::env::set_var("LARP_NAME_OBJECTS", "1") };
}

/// Mesh draws without mesh shaders (`crate::draw::meshemu`), in runs and each in its place.
fn draw_mesh_runs() {
    crate::list::mesh_run_tests::draw_scenes();
    said_counts("runs of mesh draws");
}

fn draw_meshes_in_place() {
    crate::draw::meshemu::tests::draw_scenes();
    said_counts("mesh draws in their place");
}

/// Indirect dispatches whose arguments are clamped (`crate::indirect`), one behind another. (The
/// layer clamps no draw's.)
fn clamp_dispatches() {
    let [clamps, again] = crate::indirect::tests::clamps_in_a_row();
    let counts = said_counts("clamped dispatches");
    if legacy::on() {
        // The scratch to each fetch, and back to each write behind one.
        assert_eq!((counts.stalls, counts.transitions), (0, clamps + again), "{counts:?}");
    }
}

/// Members of a pool that shares memory, one taken into use behind another.
fn draw_in_a_pool() {
    super::scope_hardware_test::pooled_textures();
    let counts = said_counts("textures that share memory");
    assert!(!legacy::on() || counts.aliases != 0, "{counts:?}");
}

/// A depth texture and its colour twin.
fn draw_a_depth_twin() {
    super::scope_hardware_test::depth_twin();
    said_counts("a depth texture with a colour twin");
}

/// The frames on this device's own barriers: enhanced ones, or legacy ones
/// on a card without them that `LARP_ALLOW_NO_RT` lets run.
#[test]
#[ignore = "requires a D3D12 device; run in isolation"]
fn frames_with_title_barriers_draw_their_pictures() {
    draw_frames();
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn frames_with_the_devices_barriers() {
    listened_to(false, draw_frames);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn frames_with_legacy_barriers() {
    listened_to(true, draw_frames);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn common_layout_with_the_devices_barriers() {
    listened_to(false, draw_in_the_common_layout);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn common_layout_with_legacy_barriers() {
    listened_to(true, draw_in_the_common_layout);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn copyback_with_the_devices_barriers() {
    listened_to(false, super::scope_hardware_test::generated_copyback);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn copyback_with_legacy_barriers() {
    listened_to(true, super::scope_hardware_test::generated_copyback);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn pool_with_the_devices_barriers() {
    listened_to(false, draw_in_a_pool);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn pool_with_legacy_barriers() {
    listened_to(true, draw_in_a_pool);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn depth_twin_with_the_devices_barriers() {
    listened_to(false, draw_a_depth_twin);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn depth_twin_with_legacy_barriers() {
    listened_to(true, draw_a_depth_twin);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn mesh_runs_with_the_devices_barriers() {
    named();
    listened_to(false, draw_mesh_runs);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn mesh_runs_with_legacy_barriers() {
    named();
    listened_to(true, draw_mesh_runs);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn meshes_in_place_with_the_devices_barriers() {
    named();
    listened_to(false, draw_meshes_in_place);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn meshes_in_place_with_legacy_barriers() {
    named();
    listened_to(true, draw_meshes_in_place);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn clamps_with_the_devices_barriers() {
    named();
    listened_to(false, clamp_dispatches);
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn clamps_with_legacy_barriers() {
    named();
    listened_to(true, clamp_dispatches);
}

/// A message without what differs between two runs of the same calls: the
/// addresses in it.
fn without_addresses(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("0x") {
        let digits = rest[at + 2..].bytes().take_while(u8::is_ascii_hexdigit).count();
        // (A state or a flag is short, and tells messages apart.)
        out.push_str(&rest[..at]);
        out.push_str(if digits >= 8 { "0x.." } else { &rest[at..at + 2 + digits] });
        rest = &rest[at + 2 + digits..];
    }
    out + rest
}

#[test]
fn messages_are_compared_without_their_addresses() {
    assert_eq!(
        without_addresses("ID 527: state (0x200) of 0x000001D2A4B0C8E0:'x' is not 0x4."),
        "ID 527: state (0x200) of 0x..:'x' is not 0x4."
    );
    assert_eq!(without_addresses("nothing"), "nothing");
}

/// The same work with the device's barriers and with legacy ones made of
/// them, each in a process of its own with the debug layer where there is
/// one: the pictures are the same, and it says nothing of the legacy ones that
/// it does not say of the device's own ([`KNOWN`] aside). Everything is run
/// and printed whatever comes of any of it. For a card with enhanced
/// barriers, whose runtime takes legacy ones as well. `LARP_D3D12_GBV=1` has
/// the states judged on the card too, and says whether they were.
#[test]
#[ignore = "requires a D3D12 device; the debug layer (Graphics Tools) makes it judge the states"]
fn legacy_barriers_draw_the_same_picture_and_no_message() {
    let mut wrong = Vec::new();
    for (work, pictures) in [
        ("frames", 3),
        ("common_layout", 1),
        ("copyback", 0),
        ("pool", 0),
        ("depth_twin", 0),
        ("mesh_runs", 20),
        ("meshes_in_place", 10),
        ("clamps", 2),
    ] {
        let [own, old] = ["the_devices", "legacy"].map(|barriers| {
            let name = format!("barriers::frame_hardware_test::{work}_with_{barriers}_barriers");
            let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
                .args(["--exact", &name, "--ignored", "--test-threads=1", "--nocapture"])
                .output()
                .expect("the test binary started again");
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            eprintln!("==== {name}\n{said}");
            // (The first line of a run follows the test's name.)
            let lines = |of: &str| -> Vec<String> {
                said.lines().filter_map(|l| l.find(of).map(|at| without_addresses(l[at..].trim_end()))).collect()
            };
            (out.status.success() && said.contains("1 passed;"), lines("picture "), lines(NEW))
        });
        let added: std::collections::BTreeSet<&String> = old.2.iter().filter(|line| !own.2.contains(line)).collect();
        eprintln!("==== {work}: with legacy barriers alone the debug layer says {added:#?}");
        for (bad, what) in [
            (!own.0, "failed with the device's barriers"),
            (!old.0, "failed with legacy barriers"),
            (own.1.len() != pictures || own.1 != old.1, "drew other pictures with legacy barriers"),
            (!added.is_empty(), "the debug layer has more to say of the legacy barriers"),
        ] {
            if bad {
                wrong.push(format!("{work}: {what}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
