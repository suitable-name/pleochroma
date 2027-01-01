//! GPU-side sample reduction and CPU readback.
//!
//! This is the `reduce_xyz_main` dispatch that sums a
//! chunk's samples per pixel ([`GpuReduceParams`]; see
//! [`super::GpuFrameRenderer::dispatch_chunk`]), the persistent [`StagingSlot`]/[`PixelXyzOutput`]
//! buffers it reads into and out of, and
//! [`super::GpuFrameRenderer::drain_pending_chunk`], which blocks on one chunk's readback and
//! sums it into the caller's accumulation buffer.

#[cfg(test)]
use std::sync::atomic::AtomicU32;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::gpu::lost_light;
#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::gpu::timing::{self, Slot};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::gpu::{compute, lost_light::VALUES_PER_PIXEL},
};

use super::{
    FLOATS_PER_TUPLE,
    dispatch::{count_u32, workgroups_for},
    renderer::GpuFrameRenderer,
    scene_buffers::TransportOutputs,
};

/// The longer bound of the one extra wait a chunk gets after it outran
/// [`compute::GPU_WAIT_TIMEOUT`].
#[cfg(not(target_arch = "wasm32"))]
const SLOW_CHUNK_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// `reduce_xyz.wgsl`'s uniform param struct (binding 0 there).
///
/// `lost_tail` is 1 when the tuples carry their lost word, which every production dispatch does.
/// With `_pad1` it reproduces the padding of the uniform up to a 16-byte block, mirroring `renderer::buffers`' own layout convention (see that module's doc comment)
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
    pub(crate) lost_tail: u32,
    pub(crate) _pad1: u32,
}

/// Floats per pixel of a chunk's reduced output: the XYZ sums of all pixels, then the
/// lost-light values of all pixels (`renderer::gpu::lost_light`).
pub(super) const PIXEL_OUTPUT_FLOATS: usize = FLOATS_PER_TUPLE + VALUES_PER_PIXEL;

/// One ring slot's GPU-reduced per-pixel XYZ output -- `reduce_xyz_main`'s destination
/// buffer (see `reduce_xyz.wgsl`'s header comment).
///
/// Alternated in lockstep with [`TransportOutputs`]/[`StagingSlot`] by
/// [`GpuFrameRenderer::dispatch_chunk`]: `reduce_xyz_main` sums a chunk's `out_xyz`
/// (`pixels * spp * 3` floats) down to `pixels * 3` floats here, and THIS buffer -- not
/// `out_xyz` -- is what the chunk's readback copy actually reads from.
pub struct PixelXyzOutput {
    pub(super) buffer: wgpu::Buffer,
    /// Capacity in PIXELS ([`PIXEL_OUTPUT_FLOATS`] floats each) -- distinct from `TransportOutputs::capacity`,
    /// which counts (pixel, sample) tuples.
    pub(super) capacity: usize,
}

impl PixelXyzOutput {
    /// Allocates the zeroed GPU-reduced XYZ buffer for `capacity` pixels
    /// (`capacity * PIXEL_OUTPUT_FLOATS` floats, `STORAGE | COPY_SRC` so the readback copy can read it).
    pub(crate) fn new(device: &wgpu::Device, capacity: usize) -> Self {
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        Self {
            buffer: compute::zeroed_buffer::<f32>(
                device,
                "transport out pixel xyz (GPU-reduced)",
                capacity * PIXEL_OUTPUT_FLOATS,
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
    /// [`TransportOutputs::xyz`]. `capacity * PIXEL_OUTPUT_FLOATS` is the float count.
    pub(super) capacity: usize,
}

impl StagingSlot {
    /// Creates the mappable (`COPY_DST | MAP_READ`) staging buffer for `capacity` pixels
    /// under the debug name `label`.
    pub(crate) fn new(device: &wgpu::Device, label: &str, capacity: usize) -> Self {
        let byte_len = (capacity * PIXEL_OUTPUT_FLOATS * size_of::<f32>()) as wgpu::BufferAddress;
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
/// any chunk dispatches -- and must carry `COPY_DST | MAP_READ`. Returns the index of the copy's
/// submission, the one the chunk's read-back waits on.
///
/// # Errors
///
/// [`compute::ComputeWaitError::NotSubmitted`] if the queue did not start the copy.
///
/// Native only: the browser copies through [`copy_to_existing_staging_detached`].
#[cfg(not(target_arch = "wasm32"))]
pub fn copy_to_existing_staging<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    staging: &wgpu::Buffer,
    count: usize,
) -> Result<wgpu::SubmissionIndex, compute::ComputeWaitError> {
    let mut mark = timing::Mark::now();
    let commands = encode_copy_to_existing::<T>(device, source, staging, count);
    mark.lap(Slot::CopyEncode);
    let index = compute::submit(queue, Some(commands));
    mark.lap(Slot::CopySubmit);
    index
}

/// [`copy_to_existing_staging`] for the browser, which never waits on a submission index (the
/// rule for a missing index is that of [`compute::submit_detached`]). The browser path maps
/// `staging` through the future of its map callback.
///
/// # Errors
///
/// [`compute::ComputeWaitError::NotSubmitted`] on a native target if the queue did not start the
/// copy.
#[cfg(target_arch = "wasm32")]
pub fn copy_to_existing_staging_detached<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    staging: &wgpu::Buffer,
    count: usize,
) -> Result<(), compute::ComputeWaitError> {
    let commands = encode_copy_to_existing::<T>(device, source, staging, count);
    compute::submit_detached(queue, Some(commands))
}

/// Records the copy of `count` `T`s from `source` into the start of `staging`.
fn encode_copy_to_existing<T: bytemuck::Pod>(
    device: &wgpu::Device,
    source: &wgpu::Buffer,
    staging: &wgpu::Buffer,
    count: usize,
) -> wgpu::CommandBuffer {
    let byte_len = (count * size_of::<T>()) as wgpu::BufferAddress;
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("pleochroma gpu pipelined readback copy encoder (persistent staging)"),
    });
    encoder.copy_buffer_to_buffer(source, 0, staging, 0, byte_len);
    encoder.finish()
}

/// Nanoseconds a chunk kept the GPU busy, as far as the host can see: from the later of its
/// own submission and the previous chunk's completed read-back (`previous_read_done`) to its own
/// read-back (`read_done`).
///
/// The chunk was queued behind the previous one, so its work cannot have begun before that one
/// finished; counting from the submission instead would add the previous chunk's run to every
/// chunk of a pipelined frame and roughly double the per-tuple estimate.
#[cfg(not(target_arch = "wasm32"))]
fn chunk_busy_ns(
    submitted_at: Instant,
    previous_read_done: Option<Instant>,
    read_done: Instant,
) -> f64 {
    let began = previous_read_done.map_or(submitted_at, |previous| previous.max(submitted_at));
    read_done.saturating_duration_since(began).as_nanos() as f64
}

/// Books the busy time of each drained chunk and remembers its read-back instant as the begin of
/// the next one: the only way to book a chunk is through [`Self::busy_ns`], so the previous
/// read-back cannot be left out.
///
/// Native only: the web build times no chunk.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DrainClock {
    /// When the latest drained chunk finished its read-back.
    last: Option<Instant>,
}

#[cfg(not(target_arch = "wasm32"))]
impl DrainClock {
    /// Nanoseconds the chunk submitted at `submitted_at` and read back at `read_done` kept the
    /// GPU busy (see [`chunk_busy_ns`]); `read_done` becomes the previous read-back.
    pub(super) fn busy_ns(&mut self, submitted_at: Instant, read_done: Instant) -> f64 {
        let ns = chunk_busy_ns(submitted_at, self.last, read_done);
        self.last = Some(read_done);
        ns
    }

    /// The read-back instant of the latest drained chunk, `None` before the first.
    #[cfg(test)]
    pub(super) const fn last_read_done(&self) -> Option<Instant> {
        self.last
    }
}

/// Whether a wait error is only a bound that expired (the work may still be running).
#[cfg(not(target_arch = "wasm32"))]
const fn is_wait_timeout(error: &compute::ComputeWaitError) -> bool {
    matches!(
        error,
        compute::ComputeWaitError::Poll(wgpu::PollError::Timeout)
            | compute::ComputeWaitError::MapTimeout
    )
}

/// What the chunk waits of one renderer share: whether a chunk outran the first bound since the
/// timing was last booked, and, in the unit tests, a fault that times the first waits out.
///
/// Native only: the web build has no blocking chunk wait.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default)]
pub(super) struct SlowChunk {
    /// A chunk outran [`compute::GPU_WAIT_TIMEOUT`]; the next timing booked forgets the estimate.
    outran: AtomicBool,
    /// How many of the next waits are reported as timed out without running (unit tests).
    #[cfg(test)]
    pub(super) fail_first: AtomicU32,
    /// How many waits were repeated with the longer bound (unit tests).
    #[cfg(test)]
    pub(super) retries: AtomicU32,
}

#[cfg(not(target_arch = "wasm32"))]
impl SlowChunk {
    /// Whether a chunk outran the first bound since the last call; clears the mark.
    pub(super) fn take_outran(&self) -> bool {
        self.outran.swap(false, Ordering::AcqRel)
    }

    /// Whether the mark is set, without clearing it.
    #[cfg(test)]
    pub(super) fn outran(&self) -> bool {
        self.outran.load(Ordering::Acquire)
    }
}

/// Waits for one chunk and gives it a second chance when it outran [`compute::GPU_WAIT_TIMEOUT`];
/// every blocking chunk wait of the frame renderer goes through it.
///
/// Such a chunk is not yet a lost device: another process may hold the GPU, or a cheap view may
/// have been followed by a stone-filling one. `wait` is called with the first bound; on a
/// timeout the mark of `state` is set (the next timing booked forgets the estimate that sized
/// the chunk) and `wait` is called once more with the longer bound [`SLOW_CHUNK_WAIT`], whose
/// result is the answer. Any other result of the first call is the answer.
///
/// Native only: the browser awaits its maps (`async_impl.rs`) and has no blocking chunk wait.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn wait_slow_chunk<R>(
    state: &SlowChunk,
    mut wait: impl FnMut(std::time::Duration) -> Result<R, compute::ComputeWaitError>,
) -> Result<R, compute::ComputeWaitError> {
    #[cfg(test)]
    let first = if state
        .fail_first
        .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
            left.checked_sub(1)
        })
        .is_ok()
    {
        Err(compute::ComputeWaitError::MapTimeout)
    } else {
        wait(compute::GPU_WAIT_TIMEOUT)
    };
    #[cfg(not(test))]
    let first = wait(compute::GPU_WAIT_TIMEOUT);
    match first {
        Err(error) if is_wait_timeout(&error) => {
            state.outran.store(true, Ordering::Release);
            #[cfg(test)]
            state.retries.fetch_add(1, Ordering::AcqRel);
            wait(SLOW_CHUNK_WAIT)
        }
        other => other,
    }
}

impl GpuFrameRenderer {
    /// Takes what the frames summed since the last call lost to crystal boundary solves, per
    /// frame pixel and channel. A failed frame publishes neither sums nor losses.
    pub fn take_solve_report(&mut self) -> FrameSolveReport {
        std::mem::take(&mut self.lost)
    }

    /// [`Self::drain_pending_chunk`], returning what this chunk lost to crystal boundary solves
    /// (empty when `accum` is `None`); what earlier work lost and nobody took stays apart.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn drain_chunk_reported(
        &mut self,
        chunk: &super::PendingChunk,
        spp: u32,
        accum: Option<&mut [glam::Vec3]>,
    ) -> Result<FrameSolveReport, super::GpuFrameError> {
        let others = std::mem::take(&mut self.lost);
        let drained = self.drain_pending_chunk(chunk, spp, accum);
        let own = std::mem::replace(&mut self.lost, others);
        drained.map(|()| own)
    }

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
            lost_tail: 1,
            _pad1: 0,
        };
        // The browser keeps no timing, so its reduce carries no probes.
        #[cfg(not(target_arch = "wasm32"))]
        let mut mark = timing::Mark::now();
        self.ctx
            .queue
            .write_buffer(reduce_params_buf, 0, bytemuck::bytes_of(&reduce_params));
        #[cfg(not(target_arch = "wasm32"))]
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
        #[cfg(not(target_arch = "wasm32"))]
        mark.lap(Slot::ReduceBind);
        self.check_device_error()?;
        let reduce_workgroups = workgroups_for(pixels_this_chunk);
        #[cfg(not(target_arch = "wasm32"))]
        let mut mark = timing::Mark::now();
        #[cfg(not(target_arch = "wasm32"))]
        let on_encoded = || mark.lap(Slot::ReduceEncode);
        #[cfg(target_arch = "wasm32")]
        let on_encoded = || {};
        // The reduction is covered by the wait on the chunk's later copy, so its index is dropped
        // (a browser queue returns none; see `compute::submit_detached`).
        compute::dispatch_with_detached(
            &self.ctx.device,
            &self.ctx.queue,
            &self.reduce_pipeline,
            &reduce_bind_group,
            (reduce_workgroups, 1, 1),
            on_encoded,
        )
        .map_err(|e| self.operation_failed(&e))?;
        #[cfg(not(target_arch = "wasm32"))]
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
    /// For a timed-out or failed wait, what [`Self::operation_failed`] makes of it.
    ///
    /// Native only: the browser awaits its maps (`async_impl.rs`).
    #[cfg(not(target_arch = "wasm32"))]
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
        let live_floats = chunk.pixels_this_chunk * PIXEL_OUTPUT_FLOATS;
        let device = &self.ctx.device;
        let scratch = &mut self.xyz_scratch[slot];
        let read = wait_slow_chunk(&self.slow_chunk, |bound| {
            compute::finish_map_read_into_within(
                device,
                staging_buffer,
                chunk.copy_index.clone(),
                &chunk.rx,
                scratch,
                live_floats,
                bound,
            )
        });
        #[cfg(test)]
        let read = self.faulted(super::failure::FaultedExit::Map, read);
        read.map_err(|e| self.operation_failed(&e))?;

        let read_done = super::dispatch::sync_clock()?;
        let busy_ns = self.drain_clock.busy_ns(chunk.submitted_at, read_done);
        let tuples_measured = chunk.pixels_this_chunk * spp as usize;
        if tuples_measured > 0 {
            let measured_ns_per_tuple = busy_ns / tuples_measured as f64;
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
            let tail = &xyz[chunk.pixels_this_chunk * FLOATS_PER_TUPLE..];
            lost_light::record_tail(&mut self.lost, tail, |local| {
                count_u32(chunk.first_pixel + local)
            });
            for local_pixel in 0..chunk.pixels_this_chunk {
                let base = local_pixel * 3;
                accum[chunk.first_pixel + local_pixel] +=
                    glam::Vec3::new(xyz[base], xyz[base + 1], xyz[base + 2]);
            }
        }
        accumulate.lap(Slot::Accumulate);
        timing::finish_chunk(
            chunk.timing.as_ref(),
            chunk.submitted_at,
            drain_began.instant(),
            self.ns_per_tuple_ema,
        );
        Ok(())
    }
}

#[cfg(test)]
mod busy_tests {
    use std::time::{Duration, Instant};

    use super::chunk_busy_ns;

    /// A chunk queued behind another is timed from the moment the other one was
    /// read back, not from its own submission, so the previous chunk's run is not counted twice.
    #[test]
    fn a_queued_chunk_is_timed_from_the_previous_read_back_not_its_submission() {
        let origin = Instant::now();
        let at = |ms: u64| origin + Duration::from_millis(ms);
        // Submitted at 2 ms, queued behind a chunk that was read back at 10 ms; own read-back 20.
        assert_eq!(chunk_busy_ns(at(2), Some(at(10)), at(20)), 10_000_000.0);
        // Nothing before it, or a previous read-back from an older turn: from its submission.
        assert_eq!(chunk_busy_ns(at(2), None, at(20)), 18_000_000.0);
        assert_eq!(chunk_busy_ns(at(5), Some(at(1)), at(20)), 15_000_000.0);
        // A clock that reads earlier than the begin never goes negative.
        assert_eq!(chunk_busy_ns(at(30), None, at(20)), 0.0);
    }
}

#[cfg(test)]
mod lost_tests {
    use super::{SLOW_CHUNK_WAIT, SlowChunk, wait_slow_chunk};
    use crate::renderer::gpu::{
        compute::{ComputeWaitError, GPU_WAIT_TIMEOUT},
        context::FailureTracker,
        frame::{GpuFrameError, failure::frame_error},
    };

    /// A wait that times out once (a mapping timeout and a poll timeout alike) is called
    /// again with the longer bound and marks the timing for forgetting; when the longer wait
    /// fails too, its error is the answer after exactly two calls; a failure that is not a
    /// timeout is returned at once and marks nothing.
    #[test]
    fn a_wait_that_times_out_once_is_retried_with_the_long_wait() {
        for first in [
            ComputeWaitError::MapTimeout,
            ComputeWaitError::Poll(wgpu::PollError::Timeout),
        ] {
            let state = SlowChunk::default();
            let mut calls = Vec::new();
            let mut first = Some(first);
            let result = wait_slow_chunk(&state, |bound| {
                calls.push(bound);
                first.take().map_or(Ok(7), Err)
            });
            assert!(matches!(result, Ok(7)), "{result:?}");
            assert_eq!(calls, [GPU_WAIT_TIMEOUT, SLOW_CHUNK_WAIT]);
            assert!(state.outran(), "the timing that sized the chunk is marked");
            assert!(state.take_outran() && !state.outran());
        }

        let state = SlowChunk::default();
        let mut calls = 0;
        let result: Result<(), _> = wait_slow_chunk(&state, |_| {
            calls += 1;
            Err(ComputeWaitError::MapTimeout)
        });
        assert!(
            matches!(result, Err(ComputeWaitError::MapTimeout)),
            "{result:?}"
        );
        assert_eq!(
            calls, 2,
            "a chunk that outruns the long wait is not tried again"
        );

        let state = SlowChunk::default();
        let mut calls = 0;
        let other: Result<(), _> = wait_slow_chunk(&state, |_| {
            calls += 1;
            Err(ComputeWaitError::NotSubmitted)
        });
        assert!(
            matches!(other, Err(ComputeWaitError::NotSubmitted)),
            "{other:?}"
        );
        assert_eq!(calls, 1, "a non-timeout is not waited for again");
        assert!(!state.outran());
    }

    /// With nothing recorded, a submission the queue did not start
    /// is a lost device of the frame path with the symptom text; after a recorded loss it keeps
    /// the loss first; after a recorded refusal it is that refusal, not a loss.
    #[test]
    fn a_submission_that_did_not_start_is_a_lost_frame_device() {
        let classify = |recorded: Option<&str>| {
            let tracker = FailureTracker::default();
            if let Some(text) = recorded {
                tracker.record_test(text.to_owned());
            }
            let symptom = ComputeWaitError::NotSubmitted.to_string();
            frame_error(tracker.classify_failed_operation(&symptom))
        };
        match classify(None) {
            GpuFrameError::DeviceLost(text) => {
                assert_eq!(text, "the GPU did not accept the submission");
            }
            other => panic!("expected DeviceLost, got {other:?}"),
        }
        match classify(Some("root")) {
            GpuFrameError::DeviceLost(text) => assert_eq!(
                text,
                format!(
                    "root; subsequent operation failed: {}",
                    ComputeWaitError::NotSubmitted
                )
            ),
            other => panic!("expected DeviceLost, got {other:?}"),
        }
        match classify(Some("request rejected: copy refused")) {
            GpuFrameError::Declined(text) => assert_eq!(text, "copy refused"),
            other => panic!("expected Declined, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod scan_tests {
    use std::path::{Path, PathBuf};

    /// The non-test sources under `dir`, recursively.
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the source directory reads") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                sources(&path, out);
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let is_rust = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
            if is_rust && !name.contains("test") {
                out.push(path);
            }
        }
    }

    /// `text` without its `//` comments (doc comments included).
    fn without_comments(text: &str) -> String {
        text.lines()
            .map(|line| line.find("//").map_or(line, |at| &line[..at]))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Every blocking chunk wait under `gpu/frame` and `gpu/path_cache` goes through
    /// `wait_slow_chunk`: outside this file no source names the first bound, calls a read of
    /// the plain bound, or holds more waits than `wait_slow_chunk` calls. The one exception is
    /// the survivor-counter read `staged_counters`, which exists in the unit tests only.
    #[test]
    fn no_frame_wait_bypasses_the_slow_chunk_helper() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/gpu");
        let mut files = Vec::new();
        sources(&root.join("frame"), &mut files);
        sources(&root.join("path_cache"), &mut files);
        let mut holding = Vec::new();
        for file in files {
            if file.file_name().and_then(|n| n.to_str()) == Some("readback.rs") {
                continue;
            }
            let mut text = without_comments(&std::fs::read_to_string(&file).expect("reads"));
            if let Some(start) = text.find("fn staged_counters") {
                let end = text[start..]
                    .find("\n    }\n")
                    .map_or(text.len(), |e| start + e);
                text.replace_range(start..end, "");
            }
            let shown = file.display();
            assert!(
                !text.contains("GPU_WAIT_TIMEOUT"),
                "{shown} names the first bound"
            );
            for plain in ["finish_map_read::<", "finish_map_read_into::<"] {
                assert!(!text.contains(plain), "{shown} reads with the plain bound");
            }
            let waits = text.matches("finish_map_read").count()
                + text.matches("wait_for_submission(").count();
            let wrapped = text.matches("wait_slow_chunk(").count();
            assert_eq!(
                waits, wrapped,
                "{shown} has {waits} chunk waits and {wrapped} wait_slow_chunk calls"
            );
            if waits > 0 {
                let relative = file.strip_prefix(&root).expect("under the gpu folder");
                holding.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
        holding.sort();
        // The callers besides `drain_pending_chunk` here: the round wait, the live
        // chunk read, the resident reads and the path-cache pass reads. A new blocking read
        // joins this list.
        assert_eq!(
            holding,
            [
                "frame/cached_pass/submit.rs",
                "frame/dispatch_wavefront.rs",
                "frame/live/chunks.rs",
                "frame/resident.rs",
            ],
            "the files that hold chunk waits"
        );
    }
}
