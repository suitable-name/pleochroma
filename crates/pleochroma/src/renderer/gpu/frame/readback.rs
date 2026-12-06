//! GPU-side sample reduction and CPU readback.
//!
//! This is the `reduce_xyz_main` dispatch that sums a
//! chunk's samples per pixel ([`GpuReduceParams`]; see
//! [`super::GpuFrameRenderer::dispatch_chunk`]), the persistent [`StagingSlot`]/[`PixelXyzOutput`]
//! buffers it reads into and out of, and
//! [`super::GpuFrameRenderer::drain_pending_chunk`], which blocks on one chunk's readback and
//! sums it into the caller's accumulation buffer.

use crate::renderer::gpu::{
    compute,
    timing::{self, Slot},
};

use super::{
    FLOATS_PER_TUPLE,
    dispatch::{count_u32, workgroups_for},
    renderer::GpuFrameRenderer,
    scene_buffers::TransportOutputs,
};

/// The longer bound of the one extra wait a chunk gets after it outran
/// [`compute::GPU_WAIT_TIMEOUT`].
const SLOW_CHUNK_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// `reduce_xyz.wgsl`'s uniform param struct (binding 0 there).
///
/// `_pad0`/`_pad1` reproduce WGSL's implicit padding of a two-`u32` uniform struct up to a 16-byte
/// block, mirroring `renderer::buffers`' own layout convention (see that module's doc comment)
/// rather than relying on `wgpu`'s own struct-size rounding for a uniform buffer.
///
/// `pub(crate)` (not private): `layout_check::run_reduce_params` builds a
/// sample instance to echo through `phase2_layout_echo.wgsl`, from outside this module
/// tree.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuReduceParams {
    pub(crate) num_pixels: u32,
    pub(crate) num_samples: u32,
    pub(crate) _pad0: u32,
    pub(crate) _pad1: u32,
}

/// One ring slot's GPU-reduced per-pixel XYZ output -- `reduce_xyz_main`'s destination
/// buffer (see `reduce_xyz.wgsl`'s header comment).
///
/// Alternated in lockstep with [`TransportOutputs`]/[`StagingSlot`] by
/// [`GpuFrameRenderer::dispatch_chunk`]: `reduce_xyz_main` sums a chunk's `out_xyz`
/// (`pixels * spp * 3` floats) down to `pixels * 3` floats here, and THIS buffer -- not
/// `out_xyz` -- is what the chunk's readback copy actually reads from.
pub struct PixelXyzOutput {
    pub(super) buffer: wgpu::Buffer,
    /// Capacity in PIXELS (3 floats each) -- distinct from `TransportOutputs::capacity`,
    /// which counts (pixel, sample) tuples.
    pub(super) capacity: usize,
}

impl PixelXyzOutput {
    /// Allocates the zeroed GPU-reduced XYZ buffer for `capacity` pixels (`capacity * 3`
    /// floats, `STORAGE | COPY_SRC` so the readback copy can read it).
    pub(crate) fn new(device: &wgpu::Device, capacity: usize) -> Self {
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        Self {
            buffer: compute::zeroed_buffer::<f32>(
                device,
                "transport out pixel xyz (GPU-reduced)",
                capacity * 3,
                usage,
            ),
            capacity,
        }
    }
}

/// One persistent staging buffer backing one of [`GpuFrameRenderer::staging`]'s ring slots.
///
/// The slots form a ring of R buffers (two by default); a buffer is reused across every chunk of every frame, and
/// reallocated only when a chunk needs more capacity than it currently has (see
/// [`GpuFrameRenderer::ensure_staging_capacity`]), mirroring how [`TransportOutputs`] is
/// grown-never-shrunk across frames rather than reallocated per chunk.
pub struct StagingSlot {
    pub(super) buffer: wgpu::Buffer,
    /// Capacity in PIXELS, matching [`PixelXyzOutput::capacity`]: the readback copy reads the
    /// GPU-reduced [`PixelXyzOutput`] (one XYZ per pixel), not the tuple-scale
    /// [`TransportOutputs::xyz`]. `capacity * FLOATS_PER_TUPLE` is the float count.
    pub(super) capacity: usize,
}

impl StagingSlot {
    /// Creates the mappable (`COPY_DST | MAP_READ`) staging buffer for `capacity` pixels
    /// under the debug name `label`.
    pub(crate) fn new(device: &wgpu::Device, label: &str, capacity: usize) -> Self {
        let byte_len = (capacity * FLOATS_PER_TUPLE * size_of::<f32>()) as wgpu::BufferAddress;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: byte_len,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self { buffer, capacity }
    }
}

/// Whether a persistent [`StagingSlot`] currently sized for `current_capacity` pixels
/// must be reallocated to serve a chunk needing `required` pixels.
///
/// A pure predicate (no GPU access) so the "grow, never shrink" growth policy is directly
/// unit-testable. A slot already big enough (even strictly larger than `required`) is
/// deliberately left alone, matching [`GpuFrameRenderer::ensure_capacity`]'s identical
/// policy for `outputs`.
pub const fn staging_needs_growth(current_capacity: usize, required: usize) -> bool {
    current_capacity < required
}

/// Like `compute::copy_to_staging`, but copies into an ALREADY-ALLOCATED `staging`
/// buffer instead of creating a fresh one every call.
///
/// [`GpuFrameRenderer::dispatch_chunk`] reuses one of its R persistent [`StagingSlot`]s
/// across every chunk of a frame rather than allocating a fresh buffer per chunk.
/// `staging` must already be sized for at least `count` `T`s -- guaranteed by
/// [`GpuFrameRenderer::ensure_staging_capacity`], called once per `accumulate` call before
/// any chunk dispatches -- and must carry `COPY_DST | MAP_READ`.
pub fn copy_to_existing_staging<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    staging: &wgpu::Buffer,
    count: usize,
) -> wgpu::SubmissionIndex {
    let byte_len = (count * size_of::<T>()) as wgpu::BufferAddress;
    let mut mark = timing::Mark::now();
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("pleochroma gpu pipelined readback copy encoder (persistent staging)"),
    });
    encoder.copy_buffer_to_buffer(source, 0, staging, 0, byte_len);
    let commands = encoder.finish();
    mark.lap(Slot::CopyEncode);
    let index = queue.submit(Some(commands));
    mark.lap(Slot::CopySubmit);
    index
}

impl GpuFrameRenderer {
    /// Submits `reduce_xyz_main`'s dispatch for one chunk, summing `outputs.xyz()`'s
    /// `pixels_this_chunk * num_samples` triples into `pixel_output.buffer`'s
    /// `pixels_this_chunk` triples. The reason for the second dispatch is in
    /// `Self::dispatch_chunk`'s "Why a second dispatch" section; this method is separate only
    /// to keep `dispatch_chunk` under clippy's function-length limit.
    pub(super) fn dispatch_reduce(
        &self,
        num_samples: u32,
        staging_slot: usize,
        pixels_this_chunk: usize,
        outputs: &TransportOutputs,
        pixel_output: &PixelXyzOutput,
    ) -> Result<(), super::GpuFrameError> {
        self.check_device_error()?;
        let reduce_params_buf = self.reduce_params_buffers[staging_slot]
            .as_ref()
            .expect("ensure_reduce_params_buffers just populated every slot");
        let reduce_params = GpuReduceParams {
            num_pixels: count_u32(pixels_this_chunk),
            num_samples,
            _pad0: 0,
            _pad1: 0,
        };
        let mut mark = timing::Mark::now();
        self.ctx
            .queue
            .write_buffer(reduce_params_buf, 0, bytemuck::bytes_of(&reduce_params));
        mark.lap(Slot::ReduceWrite);
        let reduce_bind_group = compute::bind_buffers(
            &self.ctx.device,
            "reduce xyz bind group",
            &self.reduce_pipeline,
            &[
                (0, reduce_params_buf),
                (1, outputs.xyz()),
                (2, &pixel_output.buffer),
            ],
        );
        mark.lap(Slot::ReduceBind);
        self.check_device_error()?;
        let reduce_workgroups = workgroups_for(pixels_this_chunk);
        let mut mark = timing::Mark::now();
        let _ = compute::dispatch_with(
            &self.ctx.device,
            &self.ctx.queue,
            &self.reduce_pipeline,
            &reduce_bind_group,
            (reduce_workgroups, 1, 1),
            || mark.lap(Slot::ReduceEncode),
        );
        mark.lap(Slot::ReduceSubmit);
        self.check_device_error()
    }

    /// Blocks until `chunk`'s readback copy has completed, reads its XYZ, updates the
    /// per-tuple timing EMA (see [`GpuFrameRenderer::ns_per_tuple_ema`]), and -- when
    /// `accum` is `Some` -- sums each pixel's `spp` samples into it. Kept out of
    /// `Self::accumulate_via_pipeline` to keep its dispatch loop short.
    ///
    /// `accum: None` is `AccumulateOutcome::Cancelled`'s path: the chunk is still waited on
    /// and read back (so no mapping state leaks into the next call), but its result is
    /// discarded. The EMA is still updated, since a cancelled chunk's timing is a real
    /// measurement.
    ///
    /// # Errors
    ///
    /// [`super::GpuFrameError::DeviceLost`] if the underlying `compute::finish_map_read_into`
    /// reports a timed-out or failed wait.
    pub(super) fn drain_pending_chunk(
        &mut self,
        chunk: &super::PendingChunk,
        spp: u32,
        accum: Option<&mut [glam::Vec3]>,
    ) -> Result<(), super::GpuFrameError> {
        self.check_device_error()?;
        let drain_began = timing::Mark::now();
        let slot = chunk.staging_slot;
        if self.xyz_scratch.len() <= slot {
            self.xyz_scratch.resize_with(slot + 1, Vec::new);
        }
        let staging_buffer = &self.staging[slot]
            .as_ref()
            .expect("dispatch_chunk populated this staging slot")
            .buffer;
        // Reads into this slot's xyz_scratch (reused across chunks, see its field doc). The staging
        // buffer, xyz_scratch and ctx.device are disjoint fields, so these borrows coexist
        // under `&mut self`. Only the chunk's live prefix is copied, not the staging capacity.
        let live_floats = chunk.pixels_this_chunk * FLOATS_PER_TUPLE;
        let mut read = compute::finish_map_read_into(
            &self.ctx.device,
            staging_buffer,
            chunk.copy_index.clone(),
            &chunk.rx,
            &mut self.xyz_scratch[slot],
            live_floats,
        );
        if matches!(
            read,
            Err(compute::ComputeWaitError::Poll(wgpu::PollError::Timeout)
                | compute::ComputeWaitError::MapTimeout)
        ) {
            // A chunk that outran the bound is not yet a lost device: another process may hold
            // the GPU, or a cheap view may have been followed by a stone-filling one. Forget the
            // timing that sized it and wait once more with a longer bound before giving up.
            self.ns_per_tuple_ema = None;
            self.measured_chunk_tuples = None;
            self.timing_inherited = false;
            let waited = self.ctx.device.poll(wgpu::PollType::Wait {
                submission_index: Some(chunk.copy_index.clone()),
                timeout: Some(SLOW_CHUNK_WAIT),
            });
            if waited.is_ok() {
                read = compute::finish_map_read_into(
                    &self.ctx.device,
                    staging_buffer,
                    chunk.copy_index.clone(),
                    &chunk.rx,
                    &mut self.xyz_scratch[slot],
                    live_floats,
                );
            }
        }
        read.map_err(|e| {
            super::GpuFrameError::DeviceLost(self.ctx.failure_with_symptom(&e.to_string()))
        })?;

        let tuples_measured = chunk.pixels_this_chunk * spp as usize;
        if tuples_measured > 0 {
            let elapsed_ns = chunk.submitted_at.elapsed().as_nanos() as f64;
            let measured_ns_per_tuple = elapsed_ns / tuples_measured as f64;
            // The timing belongs to the picture that produced the chunk, which may no longer be
            // the one prepared last (see `Self::record_chunk_timing`).
            self.record_chunk_timing(
                chunk.workload_key,
                chunk.timing_owner,
                tuples_measured,
                measured_ns_per_tuple,
            );
        }

        // This slot's xyz_scratch holds `reduce_xyz_main`'s per-pixel sums (see dispatch_chunk's
        // "Why a second dispatch"), so each pixel is added directly.
        let mut accumulate = timing::Mark::now();
        if let Some(accum) = accum {
            let xyz = &self.xyz_scratch[slot];
            for local_pixel in 0..chunk.pixels_this_chunk {
                let base = local_pixel * 3;
                accum[chunk.first_pixel + local_pixel] +=
                    glam::Vec3::new(xyz[base], xyz[base + 1], xyz[base + 2]);
            }
        }
        accumulate.lap(Slot::Accumulate);
        timing::finish_chunk(
            chunk.timing,
            chunk.submitted_at,
            drain_began.instant(),
            self.ns_per_tuple_ema,
        );
        Ok(())
    }
}
