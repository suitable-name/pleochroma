//! Adaptive (live-tile) passes of the megakernel: [`GpuFrameRenderer::accumulate_live_turn`].
//!
//! A pass adds the samples `sample_offset..sample_offset + spp` to every pixel of the live
//! tiles of a [`LiveTiles`], into the summed accumulator and into half-buffer B, which receives
//! only the samples with an odd absolute index (the contract in `renderer::adaptive`). Pixels
//! outside the live tiles are never read, written or traced.
//!
//! # How it works
//!
//! The live pixels become one flat list of real pixel indices ([`live_pixel_indices`]: live
//! tiles in ascending order, row-major inside a tile; clipped edge tiles hold only the pixels
//! inside the frame). The pass is the ordinary chunked accumulation over the "virtual" pixels
//! `0..n` of that list. The only kernel difference is the pixel lookup in
//! `transport_generate_ray` ([`super::live_source`]): a virtual pixel maps to its real pixel,
//! so every pixel draws exactly the stratified jitter, wavelengths and seeds it would in an
//! ordinary pass, and `LiveTiles::all` reproduces the ordinary accumulation. The chunk's tuple
//! sums are reduced by `reduce_xyz_live.wgsl` (the same ascending-order sum as
//! `reduce_xyz.wgsl`, plus the odd-sample sum), read back, and added to compact per-live-pixel
//! sums ([`LiveSums`]); the backend adds those into the caller's full-frame buffers at the real
//! pixel indices when the whole pass is done.
//!
//! Chunks are processed one at a time (dispatch, reduce, read back, wait), with the same chunk
//! sizing, turn budget, cancellation and poisoning rules as [`GpuFrameRenderer::accumulate_turn`].
//! Nothing here exists in an ordinary pass: with no adaptive request no buffer of this module is
//! allocated and no pipeline of it is compiled.
//!
//! The legacy `GpuPipelineKind::Wavefront` kernels are not supported by live passes; a
//! renderer set to it declines with [`GpuFrameError::LivePassUnavailable`].
//!
//! # Layout
//!
//! This file holds the pass and sink types, the renderer's live state and the pass builders.
//! The child modules hold the renderer methods: `turn` (the turn entries and their checks),
//! `pipelines` (pipelines and buffers) and `chunks` (the chunk loop).

use std::collections::HashMap;

#[cfg(not(target_arch = "wasm32"))]
use glam::Vec3;
#[cfg(not(target_arch = "wasm32"))]
use wgpu::BufferUsages;

use crate::renderer::adaptive::LiveTiles;
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    geometry::GpuFacetPlane,
    optics::tables::OPTICS_TABLES_BINDING,
    renderer::gpu::{GpuContext, cie_tables::CIE_TABLES_BINDING, compute},
};

use super::{GpuFrameError, resident::ResidentState};
#[cfg(not(target_arch = "wasm32"))]
use super::{
    live_source::LIVE_PIXELS_BINDING,
    renderer::GpuFrameRenderer,
    scene_buffers::{FrameSceneBuffers, TransportOutputs},
};

// The chunk loop and the turn entries wait for every chunk with a blocking call, which the browser
// cannot run, so they do not exist on wasm32.
#[cfg(not(target_arch = "wasm32"))]
mod chunks;
#[cfg(not(target_arch = "wasm32"))]
mod pipelines;
#[cfg(not(target_arch = "wasm32"))]
mod turn;

/// Floats read back per live pixel: the summed XYZ, then the odd-sample XYZ.
#[cfg(not(target_arch = "wasm32"))]
const LIVE_FLOATS_PER_PIXEL: usize = 6;

/// Floats of a chunk's reduced output per live pixel: the sums of all pixels, then the
/// lost-light values of all pixels (`renderer::gpu::lost_light`).
#[cfg(not(target_arch = "wasm32"))]
const LIVE_OUTPUT_FLOATS: usize =
    LIVE_FLOATS_PER_PIXEL + crate::renderer::gpu::lost_light::VALUES_PER_PIXEL;

/// `reduce_xyz_live.wgsl`'s uniform parameter struct (binding 0 there).
///
/// Four `u32`s, so the 16-byte uniform block has no padding.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuReduceLiveParams {
    /// Live pixels in this chunk.
    pub(crate) num_pixels: u32,
    /// Samples per pixel in this chunk.
    pub(crate) num_samples: u32,
    /// Absolute index of the pass's first sample; sample `s` of a pixel has index
    /// `sample_offset + s`, and the odd ones feed half-buffer B.
    pub(crate) sample_offset: u32,
    /// 1 when the tuples carry their lost word behind the triples and the output has room for
    /// the pixels' tail, which every production dispatch does.
    pub(crate) lost_tail: u32,
}

/// The real pixel index of every pixel of `live`: the live tiles in ascending order, row-major
/// inside a tile. A clipped edge tile contributes only its pixels inside the frame.
///
/// # Panics
///
/// Panics if the pixel list cannot be represented or allocated.
#[cfg(test)]
#[must_use]
pub fn live_pixel_indices(live: &LiveTiles) -> Vec<u32> {
    try_live_pixel_indices(live, isize::MAX as u64).expect("a representable live pixel list")
}

pub fn try_live_pixel_indices(live: &LiveTiles, limit: u64) -> Result<Vec<u32>, GpuFrameError> {
    use crate::renderer::{gpu_backend::GpuSceneDecline, scene_admission::FrameLayout};

    let width = live.width();
    FrameLayout::new(width, live.height()).map_err(GpuSceneDecline::Invalid)?;
    let count = live.pixel_count();
    let bytes = count * size_of::<u32>() as u64;
    if bytes > limit.min(isize::MAX as u64) {
        return Err(GpuFrameError::LivePassUnavailable(format!(
            "{count} live pixels do not fit one storage binding of this device",
        )));
    }
    let count = usize::try_from(count).expect("the list size was bounded in bytes");
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(count).map_err(|error| {
        GpuFrameError::LivePassUnavailable(format!(
            "unable to reserve the {count} live pixels: {error}"
        ))
    })?;
    for &tile in live.indices() {
        let (x0, y0, x1, y1) = live.tile_rect(tile);
        for y in y0..y1 {
            let row = y * width;
            pixels.extend((x0..x1).map(|x| row + x));
        }
    }
    Ok(pixels)
}

/// The pixels of one pass as a checked, immutable value: no pixel is named twice (two threads
/// would race on one pixel's sums), and the largest one is known. Made outside the renderer lock
/// ([`Self::for_tiles`], [`Self::from_pixels`]), then handed to
/// [`GpuFrameRenderer::begin_planned_pass`], which only checks the device limit and uploads. The
/// plan of a tile set is built once and shared by every pass over that set
/// ([`LiveTiles::pixel_list_with`]).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct LivePixelPlan {
    pixels: std::sync::Arc<[u32]>,
    max_pixel: Option<u32>,
}

#[cfg(not(target_arch = "wasm32"))]
impl LivePixelPlan {
    /// The plan of the pixels of `live`: the list is built and checked on the first call for this
    /// tile set and shared afterwards.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] when the list cannot be allocated, or the tile set
    /// names a pixel twice.
    pub(crate) fn for_tiles(live: &LiveTiles) -> Result<Self, GpuFrameError> {
        Self::for_tiles_noting(live, &mut || {})
    }

    /// [`Self::for_tiles`], calling `on_build` each time the list is really built (not when a
    /// shared one is reused), so a test can count builds without global state.
    pub(crate) fn for_tiles_noting(
        live: &LiveTiles,
        on_build: &mut dyn FnMut(),
    ) -> Result<Self, GpuFrameError> {
        let pixels = live.pixel_list_with(|live| -> Result<Vec<u32>, GpuFrameError> {
            on_build();
            let pixels = try_live_pixel_indices(live, isize::MAX as u64)?;
            Self::check_unique(&pixels)?;
            Ok(pixels)
        })?;
        Ok(Self {
            max_pixel: pixels.iter().copied().max(),
            pixels,
        })
    }

    /// The plan of an explicit pixel list, such as the pixels a path cache does not shade.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] when `pixels` names a pixel twice.
    pub(crate) fn from_pixels(pixels: Vec<u32>) -> Result<Self, GpuFrameError> {
        Self::check_unique(&pixels)?;
        Ok(Self {
            max_pixel: pixels.iter().copied().max(),
            pixels: pixels.into(),
        })
    }

    fn check_unique(pixels: &[u32]) -> Result<(), GpuFrameError> {
        first_repeated_pixel(pixels).map_or(Ok(()), |pixel| {
            Err(GpuFrameError::LivePassUnavailable(format!(
                "pixel {pixel} appears twice in the live pixel list"
            )))
        })
    }
}

/// The first pixel `pixels` lists a second time, if any. A strictly ascending list (what the
/// live tiles give) is checked without allocating.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn first_repeated_pixel(pixels: &[u32]) -> Option<u32> {
    if pixels.windows(2).all(|pair| pair[0] < pair[1]) {
        return None;
    }
    let mut sorted = pixels.to_vec();
    sorted.sort_unstable();
    sorted
        .windows(2)
        .find(|pair| pair[0] == pair[1])
        .map(|pair| pair[0])
}

/// The live pixels of one adaptive pass, uploaded for the GPU. Built once per pass by
/// [`GpuFrameRenderer::begin_planned_pass`] and shared by every turn of that pass.
///
/// Native only: the web build runs no live pass.
#[cfg(not(target_arch = "wasm32"))]
pub struct LivePass {
    /// Real pixel index of each virtual pixel (see [`live_pixel_indices`]), shared with the plan
    /// the pass was made from.
    pixels: std::sync::Arc<[u32]>,
    /// The largest entry of `pixels` (`None` for an empty pass), checked against the frame of
    /// every turn: an index past the frame would land on another pixel.
    max_pixel: Option<u32>,
    /// `pixels` as the shader's `live_pixels` storage array.
    pub(super) list: wgpu::Buffer,
}

#[cfg(not(target_arch = "wasm32"))]
impl LivePass {
    /// The real pixel index of each virtual pixel, in virtual order.
    #[must_use]
    pub(crate) fn pixels(&self) -> &[u32] {
        &self.pixels
    }
}

/// The two accumulators a live pass adds into: the summed samples and half-buffer B (the odd
/// absolute sample indices only), COMPACT -- one entry per live pixel, in the virtual order of
/// [`LivePass::pixels`] (entry `v` belongs to the real pixel `pass.pixels()[v]`). The caller
/// adds them into its full-frame buffers once the pass is done.
///
/// Native only: the web build runs no live pass.
#[cfg(not(target_arch = "wasm32"))]
pub struct LiveSums<'a> {
    /// The summed accumulator.
    pub(crate) sum: &'a mut [Vec3],
    /// Half-buffer B.
    pub(crate) half_b: &'a mut [Vec3],
}

/// Where the sums of a live chunk go.
#[cfg(not(target_arch = "wasm32"))]
pub(super) enum LiveSink<'a, 'b> {
    /// Read back after every chunk and added to compact host sums (the ordinary live pass).
    Host(&'a mut LiveSums<'b>),
    /// Added in place into the GPU-resident frame of [`super::resident`]; nothing is read back.
    Resident,
}

/// One chunk's reduced output: [`LIVE_OUTPUT_FLOATS`] floats per pixel, `capacity` pixels.
#[cfg(not(target_arch = "wasm32"))]
struct LiveOut {
    buffer: wgpu::Buffer,
    capacity: usize,
}

/// The buffer a chunk's reduced output is read back through, `capacity` pixels.
///
/// Kept between chunks like the frame engine's staging slots. A live pass waits for each chunk
/// before it starts the next, so one buffer serves them all.
#[cfg(not(target_arch = "wasm32"))]
struct LiveStaging {
    buffer: wgpu::Buffer,
    capacity: usize,
}

/// What a [`GpuFrameRenderer`] holds for live passes. All empty until the first live pass.
#[derive(Default)]
pub(super) struct LiveState {
    /// The GPU-resident adaptive run's frame, pipelines and check buffers.
    pub(super) resident: ResidentState,
    /// The path cache's phase B pipelines, buffers and uploaded slabs (native only).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) cached: super::cached_pass::CachedState,
    /// The live megakernel pipelines by folded class value
    /// ([`super::material_class::pipeline_key`]), built lazily. Looked up, never iterated.
    pipelines: HashMap<u32, wgpu::ComputePipeline>,
    /// `reduce_xyz_live_main`.
    reduce_pipeline: Option<wgpu::ComputePipeline>,
    /// The persistent [`GpuReduceLiveParams`] uniform, rewritten before each chunk's reduce.
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    reduce_params: Option<wgpu::Buffer>,
    /// The reduced output of the chunk in flight. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    out: Option<LiveOut>,
    /// The readback staging buffer, grown to the largest chunk read back so far. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    staging: Option<LiveStaging>,
    /// The host copy of the last chunk read back, kept so the next chunk reuses its allocation.
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    read_scratch: Vec<f32>,
}

impl LiveState {
    /// Drops the compiled pipelines of live, resident and (native) cached passes; the buffers stay.
    pub(super) fn forget_pipelines(&mut self) {
        self.pipelines.clear();
        self.reduce_pipeline = None;
        self.resident.forget_pipelines();
        #[cfg(not(target_arch = "wasm32"))]
        self.cached.forget_pipelines();
    }

    /// The live and resident pipelines held (the tests count them).
    #[cfg(test)]
    pub(super) fn pipeline_count(&self) -> usize {
        self.pipelines.len()
            + usize::from(self.reduce_pipeline.is_some())
            + self.resident.pipeline_count()
    }

    /// The readback staging buffer (a handle to the same buffer), `None` before a chunk was read.
    #[cfg(test)]
    pub(super) fn staging_buffer(&self) -> Option<wgpu::Buffer> {
        self.staging.as_ref().map(|staging| staging.buffer.clone())
    }

    /// The live pipeline of `class`.
    #[cfg(not(target_arch = "wasm32"))]
    fn pipeline_for(&self, class: u32) -> Option<&wgpu::ComputePipeline> {
        self.pipelines
            .get(&super::material_class::pipeline_key(class))
    }
}

/// The megakernel bind group of a live chunk: [`super::bind_groups::build_chunk_bind_group`]'s
/// bindings plus the live pixel list at [`LIVE_PIXELS_BINDING`] and the optics lookup table
/// buffer (`tables`) when the pipeline is a table variant.
#[cfg(not(target_arch = "wasm32"))]
fn build_live_chunk_bind_group(
    ctx: &GpuContext,
    pipeline: &wgpu::ComputePipeline,
    frame_buffers: &FrameSceneBuffers,
    params_buf: &wgpu::Buffer,
    (planes_len, outputs): (usize, &TransportOutputs),
    live_list: &wgpu::Buffer,
    (tables, shadow): (Option<&wgpu::Buffer>, Option<&wgpu::Buffer>),
) -> wgpu::BindGroup {
    let planes_bytes = (planes_len * size_of::<GpuFacetPlane>()) as wgpu::BufferAddress;
    let finishes_bytes = (planes_len * size_of::<u32>()) as wgpu::BufferAddress;
    let mut entries = vec![
        (0, &frame_buffers.camera, None),
        (1, params_buf, None),
        (2, &frame_buffers.material, None),
        (3, &frame_buffers.planes, Some(planes_bytes)),
        (4, outputs.xyz(), None),
        (5, outputs.radiance(), None),
        (6, outputs.lambdas(), None),
        (7, outputs.path_pdf(), None),
        (8, &frame_buffers.facet_finishes, Some(finishes_bytes)),
        (9, outputs.compat(), None),
        (10, &frame_buffers.hdr_env.texels, None),
        (11, &frame_buffers.hdr_env.dims, None),
        (12, &frame_buffers.hdr_env.dist_func, None),
        (13, &frame_buffers.hdr_env.dist_cdf, None),
        (14, &frame_buffers.hdr_env.dist_dims, None),
        (CIE_TABLES_BINDING, &frame_buffers.cie_tables, None),
        (LIVE_PIXELS_BINDING, live_list, None),
    ];
    if let Some(table_buffer) = tables {
        entries.push((OPTICS_TABLES_BINDING, table_buffer, None));
    }
    if let Some(buffer) = shadow {
        entries.push((
            crate::optics::raytracer::environment::tray_shadow::TRAY_SHADOW_BINDING,
            buffer,
            None,
        ));
    }
    compute::bind_buffers_sized(
        &ctx.device,
        "adaptive live transport bind group",
        pipeline,
        &entries,
    )
}

#[cfg(not(target_arch = "wasm32"))]
impl GpuFrameRenderer {
    /// Uploads the pixel list of `live` for one adaptive pass.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] if the list does not fit one storage binding of
    /// this device (about 33 million pixels at the 128 MiB baseline limit): the caller then
    /// traces the pass elsewhere.
    #[cfg(test)]
    pub(crate) fn begin_live_pass(&self, live: &LiveTiles) -> Result<LivePass, GpuFrameError> {
        self.begin_planned_pass(&LivePixelPlan::for_tiles(live)?)
    }

    /// Uploads an explicit list of real pixel indices as the pixels of one pass, such as the
    /// pixels a path cache does not shade. [`Self::begin_live_pass`] is this with the pixels of
    /// the live tiles.
    ///
    /// # Errors
    ///
    /// As [`Self::begin_live_pass`], plus [`GpuFrameError::LivePassUnavailable`] when `pixels`
    /// names a pixel twice: two threads would race on one pixel's sums.
    #[cfg(test)]
    pub(crate) fn begin_pixel_pass(&self, pixels: Vec<u32>) -> Result<LivePass, GpuFrameError> {
        self.begin_planned_pass(&LivePixelPlan::from_pixels(pixels)?)
    }

    /// Uploads the pixels of `plan` as the pixels of one pass. The plan was built and checked
    /// without the renderer, so this holds the lock for the device-limit check and the upload
    /// only.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] when the list does not fit one storage binding of
    /// this device; the device's own errors when the upload fails.
    pub(crate) fn begin_planned_pass(
        &self,
        plan: &LivePixelPlan,
    ) -> Result<LivePass, GpuFrameError> {
        let limits = self.ctx.device.limits();
        let pixels = &plan.pixels;
        let list_bytes = (pixels.len() * size_of::<u32>()) as u64;
        if list_bytes > limits.max_storage_buffer_binding_size
            || list_bytes > limits.max_buffer_size
        {
            return Err(GpuFrameError::LivePassUnavailable(format!(
                "{} live pixels do not fit one storage binding of this device",
                pixels.len()
            )));
        }
        // A storage binding cannot be empty; an empty pass never dispatches anyway.
        let upload: &[u32] = if pixels.is_empty() { &[0] } else { pixels };
        let list = compute::try_upload(
            &self.ctx.device,
            "adaptive live pixel list",
            upload,
            BufferUsages::STORAGE,
        )
        .map_err(|error| {
            error.classify(
                &self.ctx,
                GpuFrameError::Declined,
                GpuFrameError::DeviceLost,
            )
        })?;
        Ok(LivePass {
            max_pixel: plan.max_pixel,
            pixels: std::sync::Arc::clone(pixels),
            list,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::live_pixel_indices;
    use crate::renderer::adaptive::LiveTiles;

    #[test]
    fn the_pixel_list_holds_each_live_pixel_once_in_tile_then_row_order() {
        // 10 x 6 frame, 4 x 4 tiles: 3 x 2 tiles, the right column 2 pixels wide and the
        // bottom row 2 pixels high.
        let live = LiveTiles::from_indices(10, 6, 4, vec![5, 1, 2]);
        assert_eq!(live.indices(), &[1, 2, 5]);
        let pixels = live_pixel_indices(&live);
        assert_eq!(u64::try_from(pixels.len()).ok(), Some(live.pixel_count()));

        // Tile 1: x 4..8, y 0..4 -- rows of 4, in row order.
        assert_eq!(&pixels[0..4], &[4, 5, 6, 7]);
        assert_eq!(&pixels[4..8], &[14, 15, 16, 17]);
        // Tile 2 is the clipped right edge tile: x 8..10, y 0..4 -- rows of 2.
        assert_eq!(&pixels[16..18], &[8, 9]);
        assert_eq!(&pixels[18..20], &[18, 19]);
        // Tile 5 is the clipped corner tile: x 8..10, y 4..6.
        let tail = &pixels[pixels.len() - 4..];
        assert_eq!(tail, &[48, 49, 58, 59]);

        let mut sorted = pixels.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), pixels.len(), "no pixel appears twice");
        assert!(
            pixels.iter().all(|&p| p < 60),
            "every pixel is in the frame"
        );
    }

    #[test]
    fn all_tiles_list_every_pixel_of_the_frame() {
        let live = LiveTiles::all(13, 9, 8);
        let mut pixels = live_pixel_indices(&live);
        pixels.sort_unstable();
        let expected: Vec<u32> = (0..13 * 9).collect();
        assert_eq!(pixels, expected);
    }

    /// The pixel plan of a tile set is built once, outside the
    /// renderer lock, and every pass over the same tiles (clones included) shares it; a changed
    /// tile set builds its own, and a list that names a pixel twice builds no plan.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_tile_set_builds_its_pixel_plan_once_and_a_changed_set_builds_another() {
        use super::LivePixelPlan;
        let builds = std::cell::Cell::new(0usize);
        let plan = |live: &LiveTiles| {
            LivePixelPlan::for_tiles_noting(live, &mut || builds.set(builds.get() + 1))
                .expect("a plan")
        };
        let live = LiveTiles::from_indices(10, 6, 4, vec![5, 1, 2]);
        let first = plan(&live);
        let copy = live.clone();
        let cloned = plan(&copy);
        let again = plan(&live);
        assert_eq!(
            builds.get(),
            1,
            "three passes over one tile set built more than once"
        );
        assert!(std::sync::Arc::ptr_eq(&first.pixels, &again.pixels));
        assert!(std::sync::Arc::ptr_eq(&first.pixels, &cloned.pixels));
        assert_eq!(first.max_pixel, Some(59));
        let other = LiveTiles::from_indices(10, 6, 4, vec![0, 1]);
        plan(&other);
        assert_eq!(builds.get(), 2, "a changed tile set builds its own plan");
        assert!(LivePixelPlan::from_pixels(vec![3, 5, 3]).is_err());
    }

    /// The live tiles an adaptive run hands out pass after pass
    /// share one plan while the tile set is unchanged; a tile that stops makes the next set build
    /// its own, once.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn an_adaptive_run_builds_one_pixel_plan_per_tile_set_not_per_pass() {
        use super::LivePixelPlan;
        use crate::renderer::adaptive::ConvergenceMap;
        let builds = std::cell::Cell::new(0usize);
        let plan = |live: LiveTiles| {
            LivePixelPlan::for_tiles_noting(&live, &mut || builds.set(builds.get() + 1))
                .expect("a plan")
        };
        let mut map = ConvergenceMap::new(16, 16, 8);
        let mut plans = Vec::new();
        for _ in 0..3 {
            plans.push(plan(map.live_tiles()));
            map.add_samples(1);
        }
        assert_eq!(
            builds.get(),
            1,
            "three passes over one tile set built more than once"
        );
        assert!(
            plans
                .iter()
                .all(|plan| std::sync::Arc::ptr_eq(&plan.pixels, &plans[0].pixels))
        );

        // Tile 0 is calm (its neighbours are within twice the target), the others are not.
        map.record_errors(&[(0, 0.0), (1, 2.0), (2, 2.0), (3, 2.0)]);
        assert_eq!(map.converge(1, 1.0), 1);
        let after = plan(map.live_tiles());
        plan(map.live_tiles());
        assert_eq!(builds.get(), 2, "a changed tile set builds one more plan");
        assert_eq!(after.pixels.len(), 3 * 64);
    }

    #[test]
    fn no_live_tile_lists_no_pixel() {
        let live = LiveTiles::from_indices(16, 16, 8, Vec::new());
        assert_eq!(live_pixel_indices(&live), Vec::<u32>::new());
    }
}
