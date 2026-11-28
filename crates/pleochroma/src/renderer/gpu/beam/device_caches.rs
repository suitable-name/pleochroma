//! Per-device caches of the beam kernels, owned by the
//! [`GpuContext`](crate::renderer::gpu::GpuContext) they were compiled for.
//!
//! A process-wide static would keep every device alive: each `wgpu` pipeline and buffer holds the
//! device's error sink, which holds a clone of the context's failure flag, so the flag's count
//! never reaches zero. The driver's exit handlers then ran over live devices and crashed at exit.
//! Owned by the context, the caches drop with its last clone, panic or not.

use std::sync::{Arc, Mutex};

use super::buffers::ReduceScratch;

/// The HDR environment of the beam kernels: the texels (binding 10) and the size uniform
/// (binding 11), the only two environment buffers they bind.
pub(crate) struct BeamHdr {
    /// `vec4<f32>` texels, row-major.
    pub(crate) texels: wgpu::Buffer,
    /// The `HdrEnvDims` uniform.
    pub(crate) dims: wgpu::Buffer,
}

/// The identity of an uploaded HDR map: its process-unique id and its size.
pub(crate) type HdrKey = (u64, usize, usize);

/// The compiled fragment and refine kernels of one device.
pub(crate) struct BeamFragmentPipelines {
    /// The first-level fragment kernel (`bm_fragments_main`).
    pub(crate) fragments: wgpu::ComputePipeline,
    /// The refine kernel (`bm_refine_main`).
    pub(crate) refine: wgpu::ComputePipeline,
}

/// What the beam path keeps on one device between batches.
#[derive(Default)]
pub(crate) struct DeviceCaches {
    /// The fragment and refine kernels, compiled once.
    pub(crate) fragment_pipelines: Mutex<Option<Arc<BeamFragmentPipelines>>>,
    /// The per-pixel reduction kernel, compiled once.
    pub(crate) reduce_pipeline: Mutex<Option<Arc<wgpu::ComputePipeline>>>,
    /// The last HDR environment uploaded for the beam kernels: the map's identity and its buffers.
    pub(crate) hdr: Mutex<Option<(HdrKey, Arc<BeamHdr>)>>,
    /// The one-texel placeholder bound while the environment is not an HDR map.
    pub(crate) studio_hdr: Mutex<Option<Arc<BeamHdr>>>,
    /// The reduction buffers of the last finished batch, taken by the next one (a batch that is
    /// running holds them, so a concurrent batch starts with fresh buffers).
    pub(crate) reduce_scratch: Mutex<Option<ReduceScratch>>,
    /// The last beam submission whose wait timed out and may still occupy the device.
    pub(crate) abandoned: Mutex<Option<wgpu::SubmissionIndex>>,
}
