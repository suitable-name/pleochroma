//! The bind groups of a chunk's kernels and reduction, kept across chunks and calls.

use super::{ChunkRayBuffers, SceneBuffers, bind_kernel, scene_binding_bytes};
use crate::renderer::gpu::{
    compute,
    event_wavefront::{EwError, kernels::EwKernel, pipelines::EwPipelines},
};

/// What a set of bind groups was built from; another key means they are built again.
#[derive(PartialEq)]
struct BindKey {
    /// The material class the pipelines of the kernels were compiled for.
    material_class: u32,
    /// The kernel list, in dispatch order.
    kernels: Vec<EwKernel>,
    /// The entry count of the `planes` and `facet_finishes` bindings.
    planes_len: std::num::NonZeroU32,
    /// Every buffer a kernel or the reduction binds, in a fixed order.
    buffers: Vec<wgpu::Buffer>,
}

/// The bind groups of one kernel list and the reduction, kept across chunks and calls.
pub struct ChunkBinds {
    /// What the groups below were built from.
    key: BindKey,
    /// One bind group per kernel, in dispatch order.
    pub(super) kernels: Vec<(EwKernel, wgpu::BindGroup)>,
    /// The bind group of the reduction.
    pub(super) reduce: wgpu::BindGroup,
    /// How many times a set of bind groups was built into this cache slot, this one included
    /// (a later chunk or call over the same buffers must not add to it).
    builds: u32,
}

impl ChunkBinds {
    /// How many times the bind groups were built since the cache slot was first filled.
    #[cfg(test)]
    pub const fn builds(&self) -> u32 {
        self.builds
    }
}

/// The key of the bind groups of `kernels` over the given scene and chunk buffers.
fn bind_key(
    kernels: &[EwKernel],
    material_class: u32,
    scene: &SceneBuffers,
    chunk: &ChunkRayBuffers,
) -> BindKey {
    let mut buffers = vec![
        scene.camera.clone(),
        scene.params.clone(),
        scene.material.clone(),
        scene.planes.clone(),
        scene.facet_finishes.clone(),
        scene.hdr_env.texels.clone(),
        scene.hdr_env.dims.clone(),
        scene.hdr_env.dist_func.clone(),
        scene.hdr_env.dist_cdf.clone(),
        scene.hdr_env.dist_dims.clone(),
        chunk.ew_params.clone(),
        chunk.ray_core.clone(),
        chunk.ray_chan.clone(),
        chunk.ray_hit.clone(),
        chunk.out_xyz.clone(),
        chunk.out_radiance.clone(),
        chunk.out_lambdas.clone(),
        chunk.out_path_pdf.clone(),
        chunk.out_compat.clone(),
        chunk.reduce_params.clone(),
        chunk.pixel_output.clone(),
        scene.cie_tables.clone(),
    ];
    buffers.extend(scene.optics_tables.buffer().cloned());
    BindKey {
        material_class,
        kernels: kernels.to_vec(),
        planes_len: scene.planes_len,
        buffers,
    }
}

/// The bind group of the reduction of `out_xyz` into `pixel_output`.
fn bind_reduce(
    device: &wgpu::Device,
    pipelines: &EwPipelines,
    chunk_buffers: &ChunkRayBuffers,
) -> Result<wgpu::BindGroup, EwError> {
    Ok(compute::bind_buffers(
        device,
        "ew reduce bind group",
        pipelines.reduce_pipeline()?,
        &[
            (0, &chunk_buffers.reduce_params),
            (1, &chunk_buffers.out_xyz),
            (2, &chunk_buffers.pixel_output),
        ],
    ))
}

/// The cached bind groups of `kernels` and the reduction, built again when what they were built
/// from changed. Every pipeline of `kernels` must exist (`EwPipelines::ensure`).
///
/// # Errors
///
/// [`EwError::Declined`] when a pipeline of `kernels` or the reduction was never prepared.
pub(super) fn ensure_binds<'c>(
    cache: &'c mut Option<ChunkBinds>,
    device: &wgpu::Device,
    pipelines: &EwPipelines,
    (material_class, kernels): (u32, &[EwKernel]),
    scene_buffers: &SceneBuffers,
    chunk_buffers: &ChunkRayBuffers,
) -> Result<&'c ChunkBinds, EwError> {
    let key = bind_key(kernels, material_class, scene_buffers, chunk_buffers);
    let previous = cache.take();
    let builds = previous.as_ref().map_or(1, |cached| cached.builds + 1);
    let binds = match previous.filter(|cached| cached.key == key) {
        Some(current) => current,
        None => ChunkBinds {
            builds,
            kernels: build_binds(
                device,
                pipelines,
                kernels,
                material_class,
                scene_buffers,
                chunk_buffers,
            )?,
            reduce: bind_reduce(device, pipelines, chunk_buffers)?,
            key,
        },
    };
    Ok(cache.insert(binds))
}

/// One bind group per kernel of `kernels`, in the same order.
fn build_binds(
    device: &wgpu::Device,
    pipelines: &EwPipelines,
    kernels: &[EwKernel],
    material_class: u32,
    scene_buffers: &SceneBuffers,
    chunk_buffers: &ChunkRayBuffers,
) -> Result<Vec<(EwKernel, wgpu::BindGroup)>, EwError> {
    let sizes = scene_binding_bytes(scene_buffers.planes_len);
    kernels
        .iter()
        .map(|&kernel| {
            let bind_group = bind_kernel(
                device,
                pipelines.get(kernel, material_class)?,
                kernel,
                scene_buffers,
                chunk_buffers,
                sizes,
                material_class,
            );
            Ok((kernel, bind_group))
        })
        .collect()
}
