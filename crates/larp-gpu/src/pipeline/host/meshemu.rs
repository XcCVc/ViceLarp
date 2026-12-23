//! Mesh pipelines on a card without mesh shaders (`larp_shader::emit::mesh_emulated`).
//!
//! The title's mesh program, translated as a compute program, stores each group's vertices,
//! primitives and an index list in two buffers of the layer's; an indexed draw behind it reads
//! them with a vertex stage made for the pixel program
//! (`larp_shader::emit::mesh_vertex_stage`). So such a pipeline is two host pipelines: the
//! graphics one, which is the [`HostPipeline`] itself, and the compute one beside it in
//! [`Emulated`]. `crate::draw::meshemu` records both.
//!
//! Nothing here runs on a card with mesh shaders: [`HostPipeline::emulated`] is none there.

use std::sync::Arc;

use windows::Win32::Graphics::Direct3D12::*;

use larp_shader::emit::{MeshShape, SLOT_MESH_INDICES, SLOT_MESH_RECORDS};

use super::super::Shader;
use super::{BuildOutcome, GraphicsState, HostPipeline, refuse, translation};

/// The compute half of a mesh pipeline, and where the two buffers go.
pub(crate) struct Emulated {
    /// The mesh program as compute. Its stage's root arguments are the title's graphics ones.
    pub(crate) compute: HostPipeline,
    pub(crate) shape: MeshShape,
    /// The mesh program's number, by which its indirect draws are known from frame to frame
    /// (`crate::mesh_counts`).
    pub(crate) program: u64,
    /// Whether the index list names corners of primitives, not vertices
    /// (`larp_shader::emit::USER_MESH_OUTPUT`).
    pub(crate) corners: bool,
    /// Root parameters: the records and the index list as `compute` writes them, the records as
    /// the vertex stage reads them.
    pub(crate) write_records: u32,
    pub(crate) write_indices: u32,
    pub(crate) read_records: u32,
}

/// Whether root slot `slot` is one of the two buffers': a root descriptor `crate::draw::meshemu`
/// sets, not a title view. None is on a card with mesh shaders.
pub(super) fn is_slot(slot: u8) -> bool {
    larp_shader::emit::mesh_emulated() && (slot == SLOT_MESH_RECORDS || slot == SLOT_MESH_INDICES)
}

/// Takes `slot` out of a stage's root views, which the title's arguments fill.
fn take(views: &mut Vec<(u8, u32)>, slot: u8) -> Option<u32> {
    let at = views.iter().position(|v| v.0 == slot)?;
    Some(views.remove(at).1)
}

impl GraphicsState {
    /// The state for the draw that stands for a mesh dispatch: triangles without vertex input.
    fn of_emulated_mesh(&self) -> GraphicsState {
        GraphicsState {
            blend: self.blend,
            sample_mask: self.sample_mask,
            rasterizer: self.rasterizer,
            depth: self.depth,
            depth_bounds: self.depth_bounds,
            inputs: Vec::new(),
            names: Vec::new(),
            strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
            topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            targets: self.targets,
            depth_format: self.depth_format,
            samples: self.samples,
        }
    }
}

impl HostPipeline {
    /// A mesh pipeline of the programs `[mesh, pixel]` as compute and graphics.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emulated_mesh(
        device: &ID3D12Device,
        is_amd: bool,
        depth_bounds_supported: bool,
        log_messages: &dyn Fn(),
        shaders: &[Arc<Shader>],
        [ms, ps]: [Option<&Arc<Shader>>; 2],
        g: Option<&GraphicsState>,
        quad: bool,
    ) -> Option<HostPipeline> {
        let ms = ms?;
        let Some(g) = g else {
            return refuse("graphics state not kept (plain description)", shaders);
        };
        let g = g.of_emulated_mesh();
        // A replacement of a mesh program is a mesh program: the translation runs in its place.
        let replaced = ms.translated()?.replaced;
        let program = if replaced { ms.translate_unreplaced(false)? } else { ms.translated()? };
        let Some(shape) = larp_shader::emit::mesh_shape(&program.host.dxil) else {
            return refuse("a mesh program was not translated for the emulation", shaders);
        };
        let build = |stages: &[(&Arc<Shader>, D3D12_SHADER_VISIBILITY, bool)], compute: bool, quad_stage: bool, fallbacks: Vec<bool>| {
            Self::build_once(
                device,
                is_amd,
                depth_bounds_supported,
                log_messages,
                shaders,
                stages,
                compute,
                false,
                quad_stage,
                (!compute).then_some(&g),
                quad && !compute,
                Some(fallbacks),
            )
        };
        // Compute first: it is never passed over (`super::blobs`), so the warm manifest, which
        // keeps the name of the last one asked for, finds both on disk or neither.
        let mut compute = build(&[(ms, D3D12_SHADER_VISIBILITY_ALL, false)], true, false, vec![replaced]).ok()?;
        let graphics = |fallback: bool| -> Result<(HostPipeline, bool), BuildOutcome> {
            let pixel = match ps {
                Some(ps) if fallback => Some(ps.translate_unreplaced(quad).ok_or(BuildOutcome::Refused)?),
                Some(ps) => Some(translation(ps, quad).ok_or(BuildOutcome::Refused)?),
                None => None,
            };
            let stage = larp_shader::emit::mesh_vertex_stage(&program.host.dxil, pixel.map(|t| &t.host.dxil[..]))
                .map_err(|e| {
                    tracing::warn!(error = %e, ?shaders, "emulated mesh pipeline: no vertex stage made");
                    BuildOutcome::Refused
                })?;
            let corners = stage.corners;
            let vertex = super::super::layer_stage("vertex", format!("{}-mesh-vertex", ms.hash), stage.into_host());
            let quad_stage = match (quad, ps) {
                (true, None) => Some(super::super::quad_mask_stage(&vertex, false).ok_or(BuildOutcome::Refused)?),
                _ => None,
            };
            let mut stages = vec![(&vertex, D3D12_SHADER_VISIBILITY_VERTEX, false)];
            let mut fallbacks = vec![false];
            if let Some(ps) = ps {
                stages.push((ps, D3D12_SHADER_VISIBILITY_PIXEL, quad));
                fallbacks.push(fallback);
            } else if let Some(ps) = &quad_stage {
                stages.push((ps, D3D12_SHADER_VISIBILITY_PIXEL, false));
                fallbacks.push(false);
            }
            let made = build(&stages, false, quad_stage.is_some(), fallbacks)?;
            Ok((made, corners))
        };
        let (mut made, corners) = match graphics(false) {
            Ok(made) => made,
            Err(BuildOutcome::PassedOver) => return None,
            Err(BuildOutcome::Refused) => {
                let replaced = ps.is_some_and(|ps| translation(ps, quad).is_some_and(|t| t.replaced));
                // SAFETY: a plain query on a live device.
                let healthy = unsafe { device.GetDeviceRemovedReason() }.is_ok();
                if !super::should_retry_without_replacement(healthy, replaced) {
                    return None;
                }
                tracing::warn!(
                    ?shaders,
                    "host pipeline: refused with shader replacement on healthy device, retrying with translated stages"
                );
                graphics(true).ok()?
            }
        };
        let [stage, vertex] = [&mut compute.stages[0], &mut made.stages[0]];
        made.emulated = Some(Box::new(Emulated {
            write_records: take(&mut stage.root_uavs, SLOT_MESH_RECORDS)?,
            write_indices: take(&mut stage.root_uavs, SLOT_MESH_INDICES)?,
            read_records: take(&mut vertex.root_srvs, SLOT_MESH_RECORDS)?,
            compute,
            shape,
            program: {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                ms.hash.hash(&mut hasher);
                hasher.finish()
            },
            corners,
        }));
        made.mesh = true;
        Some(made)
    }
}

/// Title pipelines from translated programs, for the tests of the recording.
#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Arc, OnceLock};

    use larp_shader::emit::HostShader;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

    use super::super::super::{FUNCTIONS, Pipeline, layer_stage, make};
    use super::{GraphicsState, HostPipeline};
    use crate::object::{Object, This};

    /// A title pipeline of `stages` over one target of `format`, made on this thread for the
    /// host the thread's translations are for. It is never let go. A compute program with a root
    /// unordered access view counts as one that stores.
    pub(crate) fn title_pipeline(stages: Vec<(&'static str, HostShader)>, format: DXGI_FORMAT) -> Option<This> {
        drawing_pipeline(stages.into_iter().map(|(stage, host)| (stage, host, Vec::new())).collect(), 0, format)
    }

    /// [`title_pipeline`] whose programs also read the given table entries, with `streams` vertex
    /// buffers of one element each.
    pub(crate) fn drawing_pipeline(
        stages: Vec<(&'static str, HostShader, Vec<larp_shader::UsedResource>)>,
        streams: u32,
        format: DXGI_FORMAT,
    ) -> Option<This> {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let shaders: Vec<_> = stages
            .into_iter()
            .map(|(stage, host, used)| {
                let n = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let stores = stage == "compute" && !host.root_uavs.is_empty();
                let mut shader = layer_stage(stage, format!("test-{n:011}"), host);
                if let Some(Some(t)) = Arc::get_mut(&mut shader).and_then(|s| s.translated.get_mut()) {
                    t.stores = stores;
                    t.used = used;
                }
                shader
            })
            .collect();
        let mut g = GraphicsState { topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE, ..Default::default() };
        g.targets.NumRenderTargets = 1;
        g.targets.RTFormats[0] = format;
        g.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
        g.depth.DepthEnable = false.into();
        let float4 = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT.0 as u32;
        g.set_input_layout(
            (0..streams).map(|_| c"STREAM".to_owned()).collect(),
            (0..streams).map(|i| [i, float4, i, 0, 0, 0]),
        );
        let made = HostPipeline::new(&shaders, Some(&g), false)?;
        let pipeline = Box::leak(Box::new(Pipeline {
            object: Object::new(&FUNCTIONS),
            packet: [0; 8],
            shaders: shaders.clone(),
            bound: std::sync::atomic::AtomicBool::new(false),
            host: Arc::new(make::Pending::of_made(shaders, made)),
            quad: OnceLock::new(),
            builder: false,
        }));
        Some(std::ptr::from_ref(&pipeline.object))
    }
}

#[cfg(test)]
mod tests {
    use larp_shader::emit::{SLOT_FAULTS, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, mesh_programs, sites};

    use super::*;

    /// On a card with mesh shaders no slot is the emulation's, whatever a title's root signature
    /// numbers; on one without, two are, and nothing else of the layer's or of ray tracing's.
    /// Both are as far past a title's root parameters as the layer's other slots.
    #[test]
    fn the_buffers_slots_are_the_emulations_alone() {
        let slots = || (0..=u8::MAX).filter(|&s| is_slot(s)).collect::<Vec<_>>();
        assert_eq!(mesh_programs::emulating(false, slots), []);
        assert_eq!(mesh_programs::emulating(true, slots), [SLOT_MESH_INDICES, SLOT_MESH_RECORDS]);
        let own = [SLOT_FAULTS, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, sites::SLOT_RT_COUNTS];
        for slot in [SLOT_MESH_INDICES, SLOT_MESH_RECORDS] {
            assert!(!own.contains(&slot) && !crate::rt::is_positions_slot(slot), "{slot}");
            assert!(!(sites::SLOT_RTAS..sites::SLOT_RTAS + sites::RTAS_VIEWS).contains(&slot), "{slot}");
        }
    }
}
