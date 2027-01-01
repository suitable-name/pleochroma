//! The turn entries of live passes: the fairness turn of [`GpuFrameRenderer::accumulate_live_turn`]
//! and its resident twin, with the poisoning checks, the request checks and the chunk loop call.

use super::{
    super::{
        ChunkCursor, ChunkTurnOutcome, GpuFrameError, GpuPipelineKind, TurnRequest, TurnSetup,
        accumulate::check_dispatch_bounds, material_class, renderer::GpuFrameRenderer,
    },
    LivePass, LiveSink, LiveSums,
};
use crate::renderer::gpu::MEGAKERNEL_STORAGE_BUFFERS;

/// Checks what a live request must satisfy before any renderer state is touched: the sums of a
/// host sink hold one entry per live pixel, and, for a request that has work, the samples fit
/// one dispatch and the live pixel list stays inside the frame.
///
/// # Errors
///
/// [`GpuFrameError::InvalidRequest`] for a wrong sums length, too many samples per pixel for one
/// dispatch, or a live pixel outside the frame.
pub(super) fn validate_live_request(
    request: &TurnRequest<'_>,
    pass: &LivePass,
    sink: &LiveSink<'_, '_>,
) -> Result<(), GpuFrameError> {
    let live_count = pass.pixels.len();
    if let LiveSink::Host(sums) = sink
        && (sums.sum.len() != live_count || sums.half_b.len() != live_count)
    {
        return Err(GpuFrameError::InvalidRequest(format!(
            "the live sums hold {} and {} entries for {live_count} live pixels",
            sums.sum.len(),
            sums.half_b.len()
        )));
    }
    if request.spp == 0 || live_count == 0 {
        return Ok(());
    }
    check_dispatch_bounds(request)?;
    let scene = request.scene;
    let frame_pixels =
        crate::renderer::scene_admission::FrameLayout::new(scene.width, scene.height)
            .map_err(crate::renderer::gpu_backend::GpuSceneDecline::Invalid)?
            .pixels();
    if pass
        .max_pixel
        .is_some_and(|pixel| pixel as usize >= frame_pixels)
    {
        return Err(GpuFrameError::InvalidRequest(format!(
            "the live pixel list names a pixel outside the {}x{} frame",
            scene.width, scene.height
        )));
    }
    Ok(())
}

impl GpuFrameRenderer {
    /// Runs one fairness turn of the live pass `pass`, exactly like
    /// [`Self::accumulate_turn`] does for an ordinary request: at most `request.max_chunks`
    /// chunks starting at `cursor` (counted in virtual pixels), nothing left in flight when it
    /// returns, and the renderer poisoned on a device loss.
    ///
    /// `request.scene` is the full frame; the pass covers the pixels of `pass` with samples
    /// `request.sample_offset..+request.spp`, added into the compact `sums` (one entry per
    /// live pixel, see [`LiveSums`]).
    ///
    /// # Errors
    ///
    /// The conditions of [`Self::accumulate`], plus [`GpuFrameError::LivePassUnavailable`] for
    /// the legacy wavefront kernels and [`GpuFrameError::DeviceLimits`] for a device that cannot
    /// bind the live list beside the megakernel's own storage buffers, and
    /// [`GpuFrameError::InvalidRequest`] when a slice of `sums` is not as long as `pass` has live
    /// pixels or the pass names a pixel outside the frame.
    pub(crate) fn accumulate_live_turn(
        &mut self,
        request: &TurnRequest<'_>,
        pass: &LivePass,
        sums: &mut LiveSums<'_>,
        cursor: &mut ChunkCursor,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        self.accumulate_live_turn_sink(request, pass, &mut LiveSink::Host(sums), cursor)
    }

    /// [`Self::accumulate_live_turn`] for the run `owner`, adding into its GPU-resident frame
    /// instead of host sums: no pixel is read back.
    ///
    /// # Errors
    ///
    /// As [`Self::accumulate_live_turn`], plus [`GpuFrameError::LivePassUnavailable`] when
    /// `owner` holds no resident frame of the request's size.
    pub(crate) fn accumulate_live_resident_turn(
        &mut self,
        owner: u64,
        request: &TurnRequest<'_>,
        pass: &LivePass,
        cursor: &mut ChunkCursor,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        if !self.holds_resident(owner, request.scene.width, request.scene.height) {
            return Err(GpuFrameError::LivePassUnavailable(
                "the GPU-resident frame is gone".to_string(),
            ));
        }
        self.accumulate_live_turn_sink(request, pass, &mut LiveSink::Resident, cursor)
    }

    /// The turn wrapper both entries share: the request checks, then the poisoning checks around
    /// one body.
    fn accumulate_live_turn_sink(
        &mut self,
        request: &TurnRequest<'_>,
        pass: &LivePass,
        sink: &mut LiveSink<'_, '_>,
        cursor: &mut ChunkCursor,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        // Before any renderer state is read or written: a request that is wrong on its face
        // counts as no live pass and runs under no turn.
        validate_live_request(request, pass, sink)?;
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        if self.turn_in_progress {
            self.abandon_in_flight();
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned: a previous turn unwound without completing".to_string(),
            ));
        }
        self.check_uncaptured_error()?;
        self.note_sorted_live_pass();
        self.turn_in_progress = true;
        let result = self.accumulate_live_turn_body(request, pass, sink, cursor);
        self.turn_in_progress = false;
        if let Err(error) = &result {
            self.settle_after_error(error);
        }
        result
    }

    /// The body [`Self::accumulate_live_turn`] wraps with the poisoning checks.
    fn accumulate_live_turn_body(
        &mut self,
        request: &TurnRequest<'_>,
        pass: &LivePass,
        sink: &mut LiveSink<'_, '_>,
        cursor: &mut ChunkCursor,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        let live_count = pass.pixels.len();
        if request.spp == 0 || live_count == 0 {
            return Ok(ChunkTurnOutcome::Done);
        }
        self.check_live_support(request)?;

        let TurnSetup {
            state,
            frame_buffers,
            byte_budget_pixels,
        } = self.prepare_turn(request)?;
        self.ensure_live_pipelines(state.pipeline_class)?;
        if matches!(*sink, LiveSink::Host(_)) {
            self.ensure_live_buffers(byte_budget_pixels.min(live_count));
        }

        let cancelled = self.run_live_chunks(
            request,
            (&state, &frame_buffers, byte_budget_pixels),
            pass,
            sink,
            cursor,
        )?;
        // Persistent scene buffers go back for the next turn, this request's or another's.
        self.scene_buffers = Some(frame_buffers);
        self.check_uncaptured_error()?;

        if cancelled {
            return Ok(ChunkTurnOutcome::Cancelled);
        }
        if cursor.first_pixel >= live_count {
            return Ok(ChunkTurnOutcome::Done);
        }
        Ok(ChunkTurnOutcome::MoreWork)
    }

    /// The checks of a live turn that look at the material, the lighting, the kernel family and
    /// the device: the pass must be one this renderer can run on the megakernel.
    fn check_live_support(&self, request: &TurnRequest<'_>) -> Result<(), GpuFrameError> {
        let scene = request.scene;

        let shadow_bit = if scene.environment.tray_shadow().is_some() {
            material_class::TRAY_SHADOW
        } else {
            0
        };
        let mirror_bit = if scene.environment.tray_mirror().is_some() {
            material_class::TRAY_MIRROR
        } else {
            0
        };
        let tray_bits = shadow_bit | mirror_bit;
        if tray_bits != 0
            && !self.supports_tray_shadow_class(
                self.effective_class(
                    request.pipeline_class
                        & !(material_class::TRAY_SHADOW | material_class::TRAY_MIRROR),
                ) | tray_bits,
                true,
            )
        {
            return Err(GpuFrameError::TrayVariant);
        }
        if self.pipeline_kind != GpuPipelineKind::Megakernel {
            return Err(GpuFrameError::LivePassUnavailable(
                "adaptive passes run on the megakernel, not the legacy wavefront".to_string(),
            ));
        }
        let available = self
            .ctx
            .device
            .limits()
            .max_storage_buffers_per_shader_stage;
        if available <= MEGAKERNEL_STORAGE_BUFFERS {
            return Err(GpuFrameError::DeviceLimits {
                needed: MEGAKERNEL_STORAGE_BUFFERS + 1,
                available,
            });
        }
        Ok(())
    }
}
