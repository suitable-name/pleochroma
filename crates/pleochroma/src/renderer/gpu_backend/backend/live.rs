//! Adaptive (live-tile) passes through [`GpuBackend`]: the entry point beside the
//! `try_accumulate_geom*` family.
//!
//! A pass adds samples `sample_offset..sample_offset + spp` to every pixel of the live tiles of
//! a [`LiveTiles`], into the caller's summed accumulator and into half-buffer B (the samples
//! with an odd absolute index only); pixels outside the live tiles are left untouched in both.
//! It runs under the same fairness rules as every other request: turn by turn through the
//! turnstile, into private scratch sums that reach the caller only when the whole pass is
//! done, so a device loss or a cancellation on a later turn never leaves half a pass behind.
//!
//! The scratch sums are compact (one entry per live pixel), so memory scales with the live
//! pixels, not with the frame size.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use glam::Vec3;

use super::{
    DECLINE_DEVICE_LOST, DECLINE_FRAME_SIZE, DECLINE_NO_ADAPTER, DECLINE_PIXEL_LIST, GpuBackend,
    check_one_entry_per_pixel, error_reason,
};
use crate::{
    optics::raytracer::FrameSolveReport,
    renderer::{
        adaptive::LiveTiles,
        buffers::GpuSurfaceScene,
        gpu::{
            GpuFrameError, GpuFrameRenderer,
            frame::{
                ChunkCursor, ChunkTurnOutcome, LivePass, LivePixelPlan, LiveSums, TurnRequest,
                classify_material,
            },
        },
        gpu_backend::{GpuAccumulate, GpuPass, turnstile::CHUNKS_PER_TURN},
    },
};

/// Adds the compact sums of a finished live pass, one entry per listed pixel, to the frame.
fn add_live_sums(
    pixels: &[u32],
    sum: &[Vec3],
    odd: &[Vec3],
    accum: &mut [Vec3],
    half_b: &mut [Vec3],
) {
    for (virtual_pixel, &pixel) in pixels.iter().enumerate() {
        let pixel = pixel as usize;
        accum[pixel] += sum[virtual_pixel];
        half_b[pixel] += odd[virtual_pixel];
    }
}

impl GpuBackend {
    /// [`Self::try_accumulate_geom_surface_cancellable`] restricted to the live tiles of `live`,
    /// with the odd-sample half-buffer: one adaptive sampling pass.
    ///
    /// Adds the samples `sample_offset..sample_offset + spp` (absolute indices) to `accum` at
    /// every pixel of every live tile, and the samples with an ODD absolute index only to
    /// `half_b` at the same pixels. Pixels outside the live tiles are left untouched in both.
    /// A pixel draws exactly the samples it would in an ordinary pass, so
    /// `LiveTiles::all` equals [`Self::try_accumulate_geom_surface`] over the same range, and
    /// `accum - half_b` is the even-index half.
    ///
    /// Declines (`accum` and `half_b` untouched, [`GpuAccumulate::Declined`]) wherever the
    /// ordinary surface entry does, and also when `live` does not describe this frame, when the
    /// renderer is set to the legacy wavefront kernels, or when the device cannot bind the live
    /// pixel list. [`GpuAccumulate::Cancelled`] likewise leaves both untouched.
    ///
    /// An `accum` or `half_b` that is not `scene.width * scene.height` long is declined with the
    /// typed `SceneError::Buffer` reason, both untouched.
    ///
    /// What a [`GpuAccumulate::Done`] pass lost to failed crystal boundary solves is merged into
    /// `lost`, by frame pixel; any other outcome leaves `lost` as it was.
    pub fn try_accumulate_geom_surface_live_cancellable(
        &self,
        pass: GpuPass<'_>,
        live: &LiveTiles,
        accum: &mut [Vec3],
        half_b: &mut [Vec3],
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        self.try_accumulate_geom_surface_live_observed(pass, live, accum, half_b, cancel, lost)
            .0
    }

    /// Runs the live megakernel and returns the tuple count of its synchronized, merged output.
    /// The count is zero on decline or cancellation.
    ///
    /// An output buffer without one entry per pixel is declined with the typed
    /// `SceneError::Buffer` reason, both untouched. `lost` as in
    /// [`Self::try_accumulate_geom_surface_live_cancellable`].
    pub fn try_accumulate_geom_surface_live_observed(
        &self,
        pass: GpuPass<'_>,
        live: &LiveTiles,
        accum: &mut [Vec3],
        half_b: &mut [Vec3],
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> (GpuAccumulate, u64) {
        let GpuPass {
            scene,
            tools,
            surface,
            sample_offset,
            spp,
        } = pass;
        if let Err(reason) = super::super::admission::check_sample_range(sample_offset, spp) {
            return (GpuAccumulate::Declined(reason.message()), 0);
        }
        if live.width() != scene.width || live.height() != scene.height {
            tracing::debug!("GPU declined: {DECLINE_FRAME_SIZE}");
            return (GpuAccumulate::Declined(DECLINE_FRAME_SIZE), 0);
        }
        let gpu_scene = scene.frame();
        let accepted = match super::super::admission::admit(
            &gpu_scene,
            tools,
            *surface,
            scene.interior_extent.as_ref(),
        ) {
            Ok(accepted) => accepted,
            Err(reason) => return (GpuAccumulate::Declined(reason.message()), 0),
        };
        for len in [accum.len(), half_b.len()] {
            if let Err(error) = check_one_entry_per_pixel(len, scene.width, scene.height) {
                return (GpuAccumulate::Refused(error), 0);
            }
        }
        if let Some(reason) = self.work_decline(scene, spp) {
            return (GpuAccumulate::Declined(reason), 0);
        }
        if self.lost.load(Ordering::Acquire) && !self.try_recover() {
            return (GpuAccumulate::Declined(DECLINE_DEVICE_LOST), 0);
        }
        let Some(mutex) = &self.renderer else {
            return (GpuAccumulate::Declined(DECLINE_NO_ADAPTER), 0);
        };
        if spp == 0 || live.is_empty() {
            return (GpuAccumulate::Done, 0);
        }

        let gpu_surface = GpuSurfaceScene::from_scene(surface);
        let request = TurnRequest {
            scene: &gpu_scene,
            tools,
            pipeline_class: classify_material(gpu_scene.material),
            sample_offset,
            spp,
            cancel: Some(cancel),
            max_chunks: self
                .configured_limits()
                .map_or(CHUNKS_PER_TURN, |limits| limits.chunks_per_turn),
            surface: Some(&gpu_surface),
            estimator: scene.estimator,
            interior_extent: accepted.extent,
        };

        if let Err(reason) = self.check_scratch_device_admission(
            mutex,
            &gpu_scene,
            tools,
            accepted.layout.pixels(),
            spp,
        ) {
            return (GpuAccumulate::Declined(reason), 0);
        }
        let pass = match self.begin_live_pass(mutex, live) {
            Ok(pass) => pass,
            Err(reason) => return (GpuAccumulate::Declined(reason), 0),
        };
        let live_count = pass.pixels().len();
        let (mut scratch_sum, mut scratch_half) = match self.take_live_scratch(live_count) {
            Ok(pair) => pair,
            Err(reason) => return (GpuAccumulate::Declined(reason), 0),
        };
        let mut request_lost = FrameSolveReport::default();
        let (mut outcome, pixels_done) = self.run_live_turns_observed(
            mutex,
            &request,
            &pass,
            &mut LiveSums {
                sum: &mut scratch_sum,
                half_b: &mut scratch_half,
            },
            &mut request_lost,
        );
        if outcome == GpuAccumulate::Done && pixels_done != live_count {
            outcome = GpuAccumulate::Declined("the GPU live pass did not finish its pixel list");
        }
        let completed_pixels = if outcome == GpuAccumulate::Done {
            add_live_sums(pass.pixels(), &scratch_sum, &scratch_half, accum, half_b);
            lost.merge(request_lost);
            pixels_done
        } else {
            0
        };
        self.return_scratch(scratch_sum);
        self.return_scratch(scratch_half);
        (outcome, completed_pixels as u64 * u64::from(spp))
    }

    /// Uploads the live pixel list under the renderer lock; the reason of the decline if the
    /// renderer is unusable or the list does not fit the device.
    pub(super) fn begin_live_pass(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        live: &LiveTiles,
    ) -> Result<LivePass, &'static str> {
        // The pixel plan is built (or found, for a tile set seen before) before the lock: the
        // renderer is held for the device-limit check and the upload only.
        let plan = LivePixelPlan::for_tiles(live).map_err(|error| {
            tracing::debug!("GPU declined this adaptive pass: {error}");
            DECLINE_PIXEL_LIST
        })?;
        let renderer = self.lock_renderer(mutex).ok_or(DECLINE_DEVICE_LOST)?;
        renderer.begin_planned_pass(&plan).map_err(|error| {
            tracing::debug!("GPU declined this adaptive pass: {error}");
            DECLINE_PIXEL_LIST
        })
    }

    /// [`Self::begin_live_pass`] for an explicit list of real pixel indices: the pixels a path
    /// cache does not shade.
    pub(super) fn begin_pixel_pass(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        pixels: Vec<u32>,
    ) -> Result<LivePass, &'static str> {
        let plan = LivePixelPlan::from_pixels(pixels).map_err(|error| {
            tracing::debug!("GPU declined this pixel-list pass: {error}");
            DECLINE_PIXEL_LIST
        })?;
        let renderer = self.lock_renderer(mutex).ok_or(DECLINE_DEVICE_LOST)?;
        renderer.begin_planned_pass(&plan).map_err(|error| {
            tracing::debug!("GPU declined this pixel-list pass: {error}");
            DECLINE_PIXEL_LIST
        })
    }

    /// Runs `request` over `pass` turn by turn, summing into `sums`, until it completes, is
    /// cancelled or declines. `sums` hold partial sums after any outcome but `Done`; the caller
    /// discards them. The turn loop of `run_turns`, for a live pass, with the same contract for
    /// `lost`.
    pub(super) fn run_live_turns(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        request: &TurnRequest<'_>,
        pass: &LivePass,
        sums: &mut LiveSums<'_>,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        self.run_live_turns_observed(mutex, request, pass, sums, lost)
            .0
    }

    fn run_live_turns_observed(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        request: &TurnRequest<'_>,
        pass: &LivePass,
        sums: &mut LiveSums<'_>,
        lost: &mut FrameSolveReport,
    ) -> (GpuAccumulate, usize) {
        let mut cursor = ChunkCursor::default();
        let outcome = self.run_step_turns(mutex, "adaptive pass", lost, |renderer| {
            renderer.accumulate_live_turn(request, pass, sums, &mut cursor)
        });
        (outcome, cursor.first_pixel)
    }

    /// Runs `turn` once per fairness turn until it completes, is cancelled or declines: the turn
    /// loop of `run_live_turns` around any step of the renderer. `what` names the pass in the
    /// decline message. `lost` takes each turn's losses as in `run_turns`.
    pub(super) fn run_step_turns(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        what: &'static str,
        lost: &mut FrameSolveReport,
        mut turn: impl FnMut(&mut GpuFrameRenderer) -> Result<ChunkTurnOutcome, GpuFrameError>,
    ) -> GpuAccumulate {
        loop {
            // FIFO admission across every caller sharing this backend, a ticket per turn.
            let ticket = self.turnstile.take_ticket();
            let _turn = self.turnstile.wait_for_turn(ticket);
            // Re-checked after waiting: the turn ahead may have lost the device.
            if self.lost.load(Ordering::Acquire) {
                return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
            }
            let Some(mut renderer) = self.lock_renderer(mutex) else {
                return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
            };
            if let Some(limits) = self.configured_limits() {
                renderer.set_chunk_budget_bytes(limits.chunk_budget_bytes);
            }
            let outcome = turn(&mut renderer);
            lost.merge(renderer.take_solve_report());
            drop(renderer);
            #[cfg(test)]
            let outcome = self.armed_turn_end(outcome);

            match outcome {
                Ok(ChunkTurnOutcome::Done) => return GpuAccumulate::Done,
                Ok(ChunkTurnOutcome::Cancelled) => return GpuAccumulate::Cancelled,
                Ok(ChunkTurnOutcome::MoreWork) => {}
                Err(GpuFrameError::DeviceLost(why)) => {
                    tracing::warn!(
                        "GPU device lost ({why}), disabling the GPU backend until a fresh \
                         device is acquired -- meanwhile every call falls back to the CPU \
                         tracer"
                    );
                    self.mark_lost(why);
                    return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
                }
                Err(error) => {
                    tracing::debug!("GPU declined this {what}, using the CPU tracer: {error}");
                    return GpuAccumulate::Declined(error_reason(&error));
                }
            }
        }
    }
}
