//! One picture request of [`GpuBackend`]: the body behind the `try_accumulate*` entries that
//! trace a whole frame.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::Vec3;

use super::{DECLINE_DEVICE_LOST, DECLINE_NO_ADAPTER, GpuBackend, check_one_entry_per_pixel};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::raytracer::{FrameSolveReport, surface::SurfaceScene},
    renderer::{
        buffers::GpuSurfaceScene,
        frame_scene::SampleRange,
        gpu::{
            frame::{TurnRequest, classify_material},
            timing::{self, PassSlot},
        },
        gpu_backend::{GpuAccumulate, GpuSceneRef, admission, turnstile::CHUNKS_PER_TURN},
    },
};

/// The stone one `try_accumulate_geom*` request traces: the scene, the concave tools and the
/// surface finish.
#[derive(Clone, Copy)]
pub(in crate::renderer::gpu_backend) struct GeomStone<'a> {
    /// The scene to trace.
    pub(in crate::renderer::gpu_backend) scene: &'a GpuSceneRef<'a>,
    /// Concave tools of the stone (`&[]` for a convex one).
    pub(in crate::renderer::gpu_backend) tools: &'a [ToolPrimitive],
    /// The converted surface finish; `None` traces with the renderer's own (ideal by default).
    pub(in crate::renderer::gpu_backend) surface: Option<&'a GpuSurfaceScene>,
}

impl GpuBackend {
    /// [`Self::accumulate_geom_surface`] for the entries without a solve report: a picture that
    /// lost light to failed crystal boundary solves is logged.
    pub(super) fn accumulate_plain(
        &self,
        stone: GeomStone<'_>,
        samples: SampleRange,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        let mut lost = FrameSolveReport::default();
        let (outcome, _) =
            self.accumulate_geom_surface(stone, samples, accum, cancel, |_| {}, &mut lost);
        if !lost.is_clean() {
            tracing::warn!(
                pixels = lost.pixel_count(),
                solves = lost.solve_count(),
                "crystal boundary solves failed; those pixels of the picture are missing some light"
            );
        }
        outcome
    }

    /// The body of the `try_accumulate_geom*` family; `stone.surface` `None` traces with the
    /// renderer's own (ideal by default) surface finish.
    ///
    /// What a finished picture lost to failed crystal boundary solves is merged into `lost`;
    /// any other outcome leaves it as it was.
    ///
    /// Returns the request's own timing summary with its outcome: `Some` only when
    /// `PLEOCHROMA_GPU_TIMING` is set and the request reached the GPU turns.
    pub(in crate::renderer::gpu_backend) fn accumulate_geom_surface(
        &self,
        stone: GeomStone<'_>,
        samples: SampleRange,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
        filter: impl FnOnce(&mut [Vec3]),
        lost: &mut FrameSolveReport,
    ) -> (GpuAccumulate, Option<timing::PassSummary>) {
        let declined = |reason| (GpuAccumulate::Declined(reason), None);
        let GeomStone {
            scene,
            tools,
            surface,
        } = stone;
        let SampleRange {
            offset: sample_offset,
            count: spp,
        } = samples;
        if let Err(reason) = admission::check_sample_range(sample_offset, spp) {
            return declined(reason.message());
        }
        let gpu_scene = scene.frame();
        let accepted = match admission::admit(
            &gpu_scene,
            tools,
            surface.map_or(SurfaceScene::IDEAL, GpuSurfaceScene::as_scene),
            scene.interior_extent.as_ref(),
        ) {
            Ok(accepted) => accepted,
            Err(reason) => return declined(reason.message()),
        };
        if let Err(error) = check_one_entry_per_pixel(accum.len(), scene.width, scene.height) {
            return (GpuAccumulate::Refused(error), None);
        }
        if let Some(reason) = self.work_decline(scene, spp) {
            return declined(reason);
        }
        if self.lost.load(Ordering::Acquire) && !self.try_recover() {
            return declined(DECLINE_DEVICE_LOST);
        }
        let Some(mutex) = &self.renderer else {
            return declined(DECLINE_NO_ADAPTER);
        };

        if let Err(reason) = self.check_scratch_device_admission(
            mutex,
            &gpu_scene,
            tools,
            accepted.layout.pixels(),
            spp,
        ) {
            return declined(reason);
        }

        // The class the renderer derives for this scene. Computed once, outside the turn
        // loop: the material never changes across this request's turns.
        let pipeline_class = classify_material(gpu_scene.material);
        // Fixed for the whole request, across however many turns it takes to resume --
        // only the cursor and the scratch buffer change turn by turn. See TurnRequest's
        // own doc comment.
        let request = TurnRequest {
            scene: &gpu_scene,
            tools,
            pipeline_class,
            sample_offset,
            spp,
            cancel: Some(cancel),
            max_chunks: self
                .configured_limits()
                .map_or(CHUNKS_PER_TURN, |limits| limits.chunks_per_turn),
            surface,
            estimator: scene.estimator,
            interior_extent: accepted.extent,
        };

        // The counters of this request alone: it carries them through its turns and chunks.
        #[cfg(test)]
        let pass = if self.force_timing.load(Ordering::Relaxed) {
            Some(timing::test_pass())
        } else {
            timing::begin_pass()
        };
        #[cfg(not(test))]
        let pass = timing::begin_pass();
        let mut scratch_mark = timing::Mark::now();
        let mut scratch = match self.take_scratch(accum.len()) {
            Ok(scratch) => scratch,
            Err(reason) => {
                return (
                    GpuAccumulate::Declined(reason),
                    timing::end_pass(pass.as_ref(), false),
                );
            }
        };
        scratch_mark.lap_pass(pass.as_ref(), PassSlot::ScratchTake);
        // The losses of this request alone, handed out with its sums only.
        let mut request_lost = FrameSolveReport::default();
        let outcome = self.run_turns(
            mutex,
            &request,
            &mut scratch,
            &mut request_lost,
            pass.as_ref(),
        );
        if outcome == GpuAccumulate::Done {
            let mut add_mark = timing::Mark::now();
            filter(&mut scratch);
            for (total, traced) in accum.iter_mut().zip(&scratch) {
                *total += *traced;
            }
            lost.merge(request_lost);
            add_mark.lap_pass(pass.as_ref(), PassSlot::ScratchAdd);
        }
        self.return_scratch(scratch);
        let summary = timing::end_pass(pass.as_ref(), outcome == GpuAccumulate::Done);
        (outcome, summary)
    }
}
