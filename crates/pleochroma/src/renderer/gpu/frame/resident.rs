//! GPU-resident adaptive runs: the frame's sums stay on the GPU between passes.
//!
//! An ordinary adaptive pass ([`super::live`]) reads every live pixel's summed XYZ and
//! half-buffer B back to the host after each pass, so the host can measure the tiles. A resident
//! run keeps the two accumulators in GPU storage buffers for the whole run instead:
//!
//! - **passes** trace through the very same live megakernel, but the reduce kernel
//!   (`reduce_xyz_resident.wgsl`) adds each pixel's pass totals straight into the resident
//!   buffers at the pixel's real index, so a pass reads back nothing;
//! - **the check** runs `adaptive_tile_error.wgsl`, one thread per live tile, which reads the
//!   resident buffers and writes one noise value per live tile: the host reads back 4 bytes per
//!   live tile, then runs the unchanged decision (`AdaptiveRun::finish_pass_with_tile_errors`);
//! - **the end**: [`GpuFrameRenderer::read_resident`] reads the two full images back once.
//!
//! The renderer holds at most one resident frame, tagged with its owner's id: a second owner
//! declines instead of waiting, and a renderer replaced after a device loss holds none, so the
//! owner sees the loss as "the frame is gone" and falls back to the host path.
//!
//! The buffers are three `f32` per pixel each (12 bytes), so a frame is resident only if it fits
//! one storage binding of the device (about 11 million pixels at the 128 MiB baseline limit);
//! larger frames decline and take the host path. The lost-light words are a third buffer of the
//! same 12 bytes per pixel, so they do not lower that size.

use bytemuck::{Pod, Zeroable};
#[cfg(not(target_arch = "wasm32"))]
use glam::Vec3;
#[cfg(not(target_arch = "wasm32"))]
use wgpu::BufferUsages;

#[cfg(not(target_arch = "wasm32"))]
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::{
        gpu::{compute, lost_light},
        scene_admission::{FrameLayout, SceneError},
    },
};

#[cfg(not(target_arch = "wasm32"))]
use super::{GpuFrameError, dispatch::workgroups_within_limit, renderer::GpuFrameRenderer};

mod tile_error;

#[cfg(not(target_arch = "wasm32"))]
pub use tile_error::{GpuTileErrorParams, ResidentCheck, tile_error_params};

/// `reduce_xyz_resident.wgsl`: the reduce that adds a pass into the resident buffers.
#[cfg(not(target_arch = "wasm32"))]
pub const RESIDENT_REDUCE_SHADER_SRC: &str = include_str!("../../shaders/reduce_xyz_resident.wgsl");

/// The entry point of [`RESIDENT_REDUCE_SHADER_SRC`].
#[cfg(not(target_arch = "wasm32"))]
pub const RESIDENT_REDUCE_ENTRY: &str = "reduce_xyz_resident_main";

/// `adaptive_tile_error.wgsl`: the per-tile noise reduction.
#[cfg(not(target_arch = "wasm32"))]
pub const TILE_ERROR_SHADER_SRC: &str = include_str!("../../shaders/adaptive_tile_error.wgsl");

/// The entry point of [`TILE_ERROR_SHADER_SRC`].
#[cfg(not(target_arch = "wasm32"))]
pub const TILE_ERROR_ENTRY: &str = "adaptive_tile_error_main";

/// Threads per workgroup of the tile-error kernel (its `@workgroup_size`).
#[cfg(not(target_arch = "wasm32"))]
const TILE_ERROR_WORKGROUP: usize = 64;

/// Bytes of the resident accumulator per pixel: three `f32`.
#[cfg(not(target_arch = "wasm32"))]
const RESIDENT_BYTES_PER_PIXEL: u64 = 12;

/// The `f32`s of one resident image of `width` x `height` pixels, or `None` for an empty frame:
/// a zero-pixel frame is read back as an empty result and never reaches the staging copy, which
/// refuses a read of zero elements.
///
/// # Errors
///
/// [`SceneError::FrameSize`] (or `RasterPrecision`) when the frame is not one the engine admits:
/// the pixel count comes from the checked [`FrameLayout`], never from a bare product.
#[cfg(not(target_arch = "wasm32"))]
fn resident_floats(width: u32, height: u32) -> Result<Option<usize>, SceneError> {
    let pixels = FrameLayout::new(width, height)?.pixels();
    if pixels == 0 {
        return Ok(None);
    }
    pixels.checked_mul(3).map(Some).ok_or(SceneError::FrameSize)
}

/// `reduce_xyz_resident.wgsl`'s uniform parameter struct (binding 0 there).
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuReduceResidentParams {
    /// Live pixels in this chunk.
    pub(crate) num_pixels: u32,
    /// Samples per pixel in this chunk.
    pub(crate) num_samples: u32,
    /// Absolute index of the pass's first sample.
    pub(crate) sample_offset: u32,
    /// Position of the chunk's first pixel in the pass's live pixel list.
    pub(crate) first_virtual: u32,
}

/// The resident accumulators of one adaptive run.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct ResidentFrame {
    /// Identity of the run that owns the frame.
    pub(super) owner: u64,
    /// Frame width in pixels.
    pub(super) width: u32,
    /// Frame height in pixels.
    pub(super) height: u32,
    /// Summed XYZ, three `f32` per pixel.
    pub(super) sum: wgpu::Buffer,
    /// Half-buffer B, three `f32` per pixel.
    pub(super) half_b: wgpu::Buffer,
    /// The light the run lost, three packed words per pixel (`resident_lost` in
    /// `reduce_xyz_resident.wgsl`): as many bytes per pixel as one accumulator, so the largest
    /// frame a device holds is the same.
    pub(super) lost: wgpu::Buffer,
}

/// A resident run read back: the sums, half-buffer B and the packed lost-light words.
#[cfg(not(target_arch = "wasm32"))]
type ResidentImages = (Vec<Vec3>, Vec<Vec3>, Vec<u32>);

/// The tile list and the noise output of the check, grown and never shrunk.
#[cfg(not(target_arch = "wasm32"))]
struct ErrorBuffers {
    capacity: usize,
    tiles: wgpu::Buffer,
    noise: wgpu::Buffer,
}

/// What a [`GpuFrameRenderer`] holds for resident runs. All empty until the first one.
#[derive(Default)]
pub(super) struct ResidentState {
    /// The one resident frame, if a run holds it. Native only: the web build runs no resident
    /// pass.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) frame: Option<ResidentFrame>,
    /// Test seam: the next run asks for buffers larger than the device allows.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) oversize_next: bool,
    /// `reduce_xyz_resident_main`.
    pub(super) reduce: Option<wgpu::ComputePipeline>,
    /// The persistent [`GpuReduceResidentParams`] uniform, rewritten before each chunk's reduce.
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) reduce_params: Option<wgpu::Buffer>,
    /// `adaptive_tile_error_main`.
    error: Option<wgpu::ComputePipeline>,
    /// The persistent [`GpuTileErrorParams`] uniform. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    error_params: Option<wgpu::Buffer>,
    /// The check's tile list and output. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    error_buffers: Option<ErrorBuffers>,
}

impl ResidentState {
    /// Drops the compiled reduce and tile-error pipelines; the buffers stay.
    pub(super) fn forget_pipelines(&mut self) {
        self.reduce = None;
        self.error = None;
    }

    /// The resident pipelines held (the tests count them).
    #[cfg(test)]
    pub(super) fn pipeline_count(&self) -> usize {
        usize::from(self.reduce.is_some()) + usize::from(self.error.is_some())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl GpuFrameRenderer {
    /// Reserves the resident buffers of a `width` x `height` frame for the run `owner`.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] when another run holds the resident frame, or the
    /// frame does not fit one storage binding of this device (the caller then takes the host
    /// path); [`GpuFrameError::DeviceLost`] on a poisoned renderer.
    pub(crate) fn begin_resident(
        &mut self,
        owner: u64,
        width: u32,
        height: u32,
    ) -> Result<(), GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        self.check_device_error()?;
        if self.live.resident.frame.is_some() {
            return Err(GpuFrameError::LivePassUnavailable(
                "another adaptive run holds the GPU-resident frame".to_string(),
            ));
        }
        let bytes = u64::from(width) * u64::from(height) * RESIDENT_BYTES_PER_PIXEL;
        let limits = self.ctx.device.limits();
        if bytes == 0
            || bytes > limits.max_storage_buffer_binding_size
            || bytes > limits.max_buffer_size
        {
            return Err(GpuFrameError::LivePassUnavailable(format!(
                "a {width} x {height} frame ({bytes} bytes per accumulator) does not fit one \
                 storage binding of this device"
            )));
        }
        self.ensure_resident_pipelines();
        #[cfg(test)]
        let bytes = if std::mem::take(&mut self.live.resident.oversize_next) {
            limits.max_buffer_size + 4
        } else {
            bytes
        };
        let frame = self.allocate_resident(owner, (width, height), bytes)?;
        self.check_device_error()?;
        self.live.resident.frame = Some(frame);
        Ok(())
    }

    /// The three buffers of `bytes` each, or why the device refused one. The device reports a
    /// refused allocation later and to whoever asks next, so it is asked here, under error
    /// scopes: the run then takes the host path before it has traced anything.
    fn allocate_resident(
        &self,
        owner: u64,
        (width, height): (u32, u32),
        bytes: u64,
    ) -> Result<ResidentFrame, GpuFrameError> {
        let device = &self.ctx.device;
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let make = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let frame = ResidentFrame {
            owner,
            width,
            height,
            sum: make("adaptive resident sum"),
            half_b: make("adaptive resident half-buffer B"),
            lost: make("adaptive resident lost light"),
        };
        let invalid = pollster::block_on(validation.pop());
        let exhausted = pollster::block_on(memory.pop());
        exhausted.or(invalid).map_or_else(
            || Ok(frame),
            |error| {
                Err(GpuFrameError::LivePassUnavailable(format!(
                    "the GPU could not reserve the resident frame: {error}"
                )))
            },
        )
    }

    /// Whether `owner` holds a resident frame of this size.
    #[must_use]
    pub(crate) fn holds_resident(&self, owner: u64, width: u32, height: u32) -> bool {
        self.live
            .resident
            .frame
            .as_ref()
            .is_some_and(|f| f.owner == owner && f.width == width && f.height == height)
    }

    /// Frees the resident frame if `owner` holds it.
    pub(crate) fn release_resident(&mut self, owner: u64) {
        if self
            .live
            .resident
            .frame
            .as_ref()
            .is_some_and(|f| f.owner == owner)
        {
            self.live.resident.frame = None;
        }
    }

    /// Builds the resident reduce and tile-error pipelines and their uniforms, if not built yet.
    fn ensure_resident_pipelines(&mut self) {
        let info = self.ctx.adapter.get_info();
        let state = &mut self.live.resident;
        if state.reduce.is_none() {
            state.reduce = Some(compute::create_persisted_compute_pipeline(
                &self.ctx.device,
                &info,
                RESIDENT_REDUCE_ENTRY,
                RESIDENT_REDUCE_SHADER_SRC,
                RESIDENT_REDUCE_ENTRY,
                &[],
            ));
        }
        if state.error.is_none() {
            state.error = Some(compute::create_persisted_compute_pipeline(
                &self.ctx.device,
                &info,
                TILE_ERROR_ENTRY,
                TILE_ERROR_SHADER_SRC,
                TILE_ERROR_ENTRY,
                &[],
            ));
        }
        let uniform = |label: &str, size: usize| {
            self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as wgpu::BufferAddress,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        if state.reduce_params.is_none() {
            state.reduce_params = Some(uniform(
                "adaptive resident reduce params",
                size_of::<GpuReduceResidentParams>(),
            ));
        }
        if state.error_params.is_none() {
            state.error_params = Some(uniform(
                "adaptive tile error params",
                size_of::<GpuTileErrorParams>(),
            ));
        }
    }

    /// Measures the live tiles of `check` on the GPU and reads back one noise value per tile.
    ///
    /// The values are in the order of `check.live.indices()` and in the unit of
    /// `check.metric`; 4 bytes per live tile cross to the host. A tile whose halves cannot be
    /// compared reads back as a huge finite value (it never converges).
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] when `owner` does not hold a resident frame of the
    /// tiles' size (a lost device, a wrong run); [`GpuFrameError::DeviceLost`] when the renderer
    /// is poisoned; what [`Self::operation_failed`] makes of a failed dispatch or readback.
    ///
    /// Native only: the readback blocks on the device.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn resident_tile_noise(
        &mut self,
        owner: u64,
        check: &ResidentCheck<'_>,
    ) -> Result<Vec<f32>, GpuFrameError> {
        let result = self.measure_tile_noise(owner, check);
        if let Err(error) = &result {
            self.settle_after_error(error);
        }
        result
    }

    /// [`Self::resident_tile_noise`] before the failed work is settled.
    #[cfg(not(target_arch = "wasm32"))]
    fn measure_tile_noise(
        &mut self,
        owner: u64,
        check: &ResidentCheck<'_>,
    ) -> Result<Vec<f32>, GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        self.check_device_error()?;
        let tiles = check.live.indices();
        if tiles.is_empty() {
            return Ok(Vec::new());
        }
        if !self.holds_resident(owner, check.live.width(), check.live.height()) {
            return Err(GpuFrameError::LivePassUnavailable(
                "the GPU-resident frame is gone".to_string(),
            ));
        }
        self.ensure_error_buffers(tiles.len());

        let state = &self.live.resident;
        let params = tile_error_params(check);
        let (Some(frame), Some(pipeline), Some(params_buf), Some(buffers)) = (
            state.frame.as_ref(),
            state.error.as_ref(),
            state.error_params.as_ref(),
            state.error_buffers.as_ref(),
        ) else {
            return Err(GpuFrameError::LivePassUnavailable(
                "the tile-error pipeline was not prepared".to_string(),
            ));
        };
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        queue.write_buffer(params_buf, 0, bytemuck::bytes_of(&params));
        queue.write_buffer(&buffers.tiles, 0, bytemuck::cast_slice(tiles));
        let bind_group = compute::bind_buffers(
            device,
            "adaptive tile error bind group",
            pipeline,
            &[
                (0, params_buf),
                (1, &buffers.tiles),
                (2, &frame.sum),
                (3, &frame.half_b),
                (4, &buffers.noise),
            ],
        );
        let workgroups = workgroups_within_limit(tiles.len().div_ceil(TILE_ERROR_WORKGROUP))
            .ok_or_else(|| GpuFrameError::LivePassUnavailable("too many live tiles".to_string()))?;
        compute::dispatch_detached(device, queue, pipeline, &bind_group, (workgroups, 1, 1))
            .map_err(|e| self.operation_failed(&e))?;
        self.check_device_error()?;

        let (staging, copy_index) = compute::copy_to_staging::<f32>(
            device,
            queue,
            &buffers.noise,
            tiles.len(),
            "adaptive tile error readback staging",
        )
        .map_err(|e| self.operation_failed(&e))?;
        let rx = compute::begin_map_read(&staging);
        super::readback::wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::finish_map_read_within::<f32>(
                device,
                &staging,
                copy_index.clone(),
                &rx,
                timeout,
            )
        })
        .map_err(|e| self.operation_failed(&e))
    }

    /// Grows the tile list and noise output to `tiles` entries.
    #[cfg(not(target_arch = "wasm32"))]
    fn ensure_error_buffers(&mut self, tiles: usize) {
        let state = &mut self.live.resident;
        if state
            .error_buffers
            .as_ref()
            .is_some_and(|b| b.capacity >= tiles)
        {
            return;
        }
        let bytes = (tiles * size_of::<u32>()) as wgpu::BufferAddress;
        let device = &self.ctx.device;
        state.error_buffers = Some(ErrorBuffers {
            capacity: tiles,
            tiles: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("adaptive tile error tile list"),
                size: bytes,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            noise: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("adaptive tile error output"),
                size: bytes,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
        });
    }

    /// Reads the summed XYZ and half-buffer B of the run `owner` back, once, at the end.
    /// A frame with no pixels reads back as two empty images.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] when `owner` holds no resident frame;
    /// what [`Self::operation_failed`] makes of a failed readback.
    ///
    /// Native only: the readback blocks on the device.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_resident(
        &mut self,
        owner: u64,
    ) -> Result<(Vec<Vec3>, Vec<Vec3>, FrameSolveReport), GpuFrameError> {
        match self.copy_resident(owner) {
            Ok((sum, half_b, words)) => {
                // The run's losses leave with its sums; the renderer's report is not touched.
                let mut lost = FrameSolveReport::default();
                lost_light::record_packed(&mut lost, &words);
                Ok((sum, half_b, lost))
            }
            Err(error) => {
                self.settle_after_error(&error);
                Err(error)
            }
        }
    }

    /// [`Self::read_resident`] before the failed work is settled.
    #[cfg(not(target_arch = "wasm32"))]
    fn copy_resident(&self, owner: u64) -> Result<ResidentImages, GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        self.check_device_error()?;
        let Some(frame) = self
            .live
            .resident
            .frame
            .as_ref()
            .filter(|f| f.owner == owner)
        else {
            return Err(GpuFrameError::LivePassUnavailable(
                "the GPU-resident frame is gone".to_string(),
            ));
        };
        let floats = match resident_floats(frame.width, frame.height) {
            Ok(Some(floats)) => floats,
            // An empty frame has nothing to read: no staging buffer, no `EmptyRead` error.
            Ok(None) => return Ok((Vec::new(), Vec::new(), Vec::new())),
            Err(error) => {
                return Err(GpuFrameError::SceneDeclined(
                    crate::renderer::gpu_backend::GpuSceneDecline::Invalid(error),
                ));
            }
        };
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let mut images = Vec::with_capacity(2);
        for (buffer, label) in [
            (&frame.sum, "adaptive resident sum readback staging"),
            (
                &frame.half_b,
                "adaptive resident half-buffer B readback staging",
            ),
        ] {
            let (staging, copy_index) =
                compute::copy_to_staging::<f32>(device, queue, buffer, floats, label)
                    .map_err(|e| self.operation_failed(&e))?;
            let rx = compute::begin_map_read(&staging);
            let data = super::readback::wait_slow_chunk(&self.slow_chunk, |timeout| {
                compute::finish_map_read_within::<f32>(
                    device,
                    &staging,
                    copy_index.clone(),
                    &rx,
                    timeout,
                )
            })
            .map_err(|e| self.operation_failed(&e))?;
            images.push(
                data.as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| Vec3::new(c[0], c[1], c[2]))
                    .collect::<Vec<Vec3>>(),
            );
        }
        let half_b = images.pop().unwrap_or_default();
        let sum = images.pop().unwrap_or_default();
        // As many words as one image has floats.
        let (staging, copy_index) = compute::copy_to_staging::<u32>(
            device,
            queue,
            &frame.lost,
            floats,
            "adaptive resident lost light readback staging",
        )
        .map_err(|e| self.operation_failed(&e))?;
        let rx = compute::begin_map_read(&staging);
        let lost = super::readback::wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::finish_map_read_within::<u32>(
                device,
                &staging,
                copy_index.clone(),
                &rx,
                timeout,
            )
        })
        .map_err(|e| self.operation_failed(&e))?;
        Ok((sum, half_b, lost))
    }
}

#[cfg(test)]
mod tests;
