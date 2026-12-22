//! Three frames drawn on a device with the title's barriers around every use:
//! the picture, with enhanced barriers and with legacy ones
//! ([`super::legacy`]), and no word of the debug layer's on the latter.

use std::sync::Mutex;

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
/// ([`said`]).
const DATA: &str = "stands for title memory";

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
        let data = host.uav_buffer(crate::hostmem::Pool::Copies, 4096).expect("a buffer");
        crate::host::name(&data, || DATA.to_owned());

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

/// FNV-1a: a name for a picture.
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
    // SAFETY: a live device.
    unsafe { host.device.GetDeviceRemovedReason() }.unwrap();
}

/// What the debug layer said since [`listen`], but of [`Scene::data`].
static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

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
    let lower = text.to_lowercase();
    let barrier = lower.contains("barrier") || lower.contains("state") || lower.contains("layout");
    // The title's memory is written and read under one buffer of the layer's
    // with waits that name no resource, so in the debug layer's books that
    // buffer keeps the state of its first use in a call (`legacy`'s notes,
    // "Buffers"). Cards keep no such books.
    let known = legacy::on() && text.contains(DATA);
    eprintln!("debug layer, ID {}{}: {text}", id.0, if known { " (known)" } else { "" });
    if !known && (barrier || severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0) {
        SAID.lock().unwrap_or_else(|e| e.into_inner()).push(format!("ID {}: {text}", id.0));
    }
}

/// [`draw_frames`] with the debug layer, where there is one.
fn draw_frames_listened_to() {
    // SAFETY: this process runs this test alone, and nothing has read it.
    unsafe { std::env::set_var("LARP_D3D12_DEBUG", "1") };
    let host = host().expect("a D3D12 host");
    let queue = host.device.cast::<ID3D12InfoQueue1>().ok();
    eprintln!("debug layer: {}", if queue.is_some() { "on" } else { "none on this host" });
    if let Some(queue) = &queue {
        let mut cookie = 0;
        // SAFETY: a callback that lives as long as the process.
        unsafe { queue.RegisterMessageCallback(Some(said), D3D12_MESSAGE_CALLBACK_IGNORE_FILTERS, std::ptr::null_mut(), &mut cookie) }
            .unwrap();
    }
    draw_frames();
    let said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    assert!(said.is_empty(), "the debug layer: {said:#?}");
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
fn frames_listened_to_with_the_devices_barriers() {
    draw_frames_listened_to();
}

#[test]
#[ignore = "started by legacy_barriers_draw_the_same_picture_and_no_message"]
fn frames_listened_to_with_legacy_barriers() {
    // Before the host, so before the first list and texture.
    legacy::turn_on();
    draw_frames_listened_to();
}

/// The same frames with the device's barriers and with legacy ones made of
/// them, each in a process of its own with the debug layer where there is
/// one: the pictures are the same, and it has nothing to say of the barriers.
/// For a card with enhanced barriers, whose runtime takes legacy ones as well.
#[test]
#[ignore = "requires a D3D12 device; the debug layer (Graphics Tools) makes it judge the states"]
fn legacy_barriers_draw_the_same_picture_and_no_message() {
    let run = |name: &str| {
        let name = format!("barriers::frame_hardware_test::{name}");
        let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", &name, "--ignored", "--test-threads=1", "--nocapture"])
            .output()
            .expect("the test binary started again");
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        eprintln!("{said}");
        assert!(out.status.success() && said.contains("1 passed;"), "{name} failed");
        said.lines().filter(|line| line.contains("picture ")).map(str::to_owned).collect::<Vec<_>>()
    };
    let own = run("frames_listened_to_with_the_devices_barriers");
    let legacy = run("frames_listened_to_with_legacy_barriers");
    assert_eq!(own.len(), 3);
    assert_eq!(own, legacy, "the pictures with the device's barriers and with legacy ones");
}
