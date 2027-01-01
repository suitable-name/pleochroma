//! The GPU half of an adaptive viewport pass.
//!
//! It renders the samples of one `Pass` for the pixels of its live tiles, through the shared
//! backend's live entry points (the first is compiled only with the `adaptive-sampling`
//! feature), and the same with the viewport's path cache, whose losses stay on the cache frame.

use super::{
    BackendFrame, DECLINE_FRAME_ON_CPU, DECLINE_GPU_RETIRED, DECLINE_LOST, DECLINE_NO_CARD,
    GpuAccumulate, PassStage, ViewportGpu, pass_checkpoint, waits_for_card,
};
use glam::Vec3;
#[cfg(any(test, feature = "adaptive-sampling"))]
use pleochroma::renderer::adaptive::Pass;
use pleochroma::renderer::{
    adaptive::LiveTiles,
    gpu_backend::{CacheTier, GpuPathCache},
    path_cache::PathCacheFrame,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// How a live pass on the graphics card ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::bridge::render_thread) enum LivePass {
    /// The preparation still runs; this pass is the processor's.
    Preparing,
    /// The card ended the pass, as the value says.
    Ended(GpuAccumulate),
    /// The pass panicked. The card is given up, and the buffers may hold a part of the pass:
    /// the caller must not use them again.
    Panicked,
}

impl ViewportGpu {
    /// Runs `pass`; a panic in it gives the card up and is answered as [`LivePass::Panicked`].
    fn guard_live(&mut self, pass: impl FnOnce(&mut Self) -> LivePass) -> LivePass {
        let Ok(end) =
            crate::gui::background::guarded("The graphics card pass", || pass(&mut *self))
        else {
            self.retire();
            self.last_gpu_ok = false;
            return LivePass::Panicked;
        };
        end
    }

    /// The common entrance of the live passes: `Err` is what the entry point returns without
    /// asking the card to trace.
    pub(super) fn live_ready(
        &mut self,
        frame: &BackendFrame<'_>,
        wait: bool,
        cancel: &AtomicBool,
    ) -> Result<(), LivePass> {
        let declined = |reason| Err(LivePass::Ended(GpuAccumulate::Declined(reason)));
        if cancel.load(Ordering::Relaxed) {
            return Err(LivePass::Ended(GpuAccumulate::Cancelled));
        }
        if self.card.retired {
            return declined(DECLINE_GPU_RETIRED);
        }
        pass_checkpoint(self.seam, PassStage::BeforeRadiance);
        if self.has_no_card() {
            return declined(DECLINE_NO_CARD);
        }
        if !frame.routes_to_gpu() {
            return declined(DECLINE_FRAME_ON_CPU);
        }
        if waits_for_card(wait, self.card.lost.is_some()) {
            if !self.wait_preparation(frame, cancel) {
                return Err(LivePass::Ended(GpuAccumulate::Cancelled));
            }
        } else if !self.poll_preparation(frame) {
            return Err(LivePass::Preparing);
        }
        // The crate's pass would try to get a lost device back on this thread.
        if self.gpu.is_lost() {
            self.last_gpu_ok = false;
            self.sync_device_loss();
            return declined(DECLINE_LOST);
        }
        Ok(())
    }

    /// What the end of a live pass changes about the card. `pass` names the pass in the log.
    fn note_live_end(&mut self, pass: &'static str, result: &GpuAccumulate) {
        match *result {
            GpuAccumulate::Done => {
                self.last_gpu_ok = true;
                self.note_card_works();
            }
            GpuAccumulate::Declined(reason) => {
                tracing::debug!(reason, pass, "GPU declined, the CPU renders this pass");
                self.last_gpu_ok = false;
                self.sync_device_loss();
            }
            GpuAccumulate::Refused(error) => {
                tracing::warn!(%error, pass, "GPU refused the pass, the CPU renders it");
                self.last_gpu_ok = false;
            }
            GpuAccumulate::Cancelled => {}
        }
    }

    /// Adds the samples of `pass` for the pixels of its live tiles to `buffers.0` (the sum) and
    /// the odd-index ones to `buffers.1` (half-buffer B), on the GPU.
    ///
    /// [`LivePass::Preparing`] means the preparation worker has not finished and `wait` is
    /// `false` or the device was lost: the caller traces this pass on the CPU and asks again
    /// next pass. With `wait` the call holds until the preparation is done (or `cancel` is
    /// raised).
    ///
    /// `Declined`: the card does not take this pass. It may take a later one after a device
    /// loss, but the caller keeps the rest of its run on the processor, so that one picture is
    /// not split again and again. The buffers are untouched then, as they are after
    /// `Cancelled`. After [`LivePass::Panicked`] they are to be thrown away.
    ///
    /// What a `Done` pass lost to failed field solves is merged into `lost`.
    #[cfg(any(test, feature = "adaptive-sampling"))]
    pub(in crate::bridge::render_thread) fn try_accumulate_live_cancellable(
        &mut self,
        frame: &BackendFrame<'_>,
        pass: &Pass,
        buffers: (&mut [Vec3], &mut [Vec3]),
        wait: bool,
        cancel: &AtomicBool,
        lost: &mut pleochroma::optics::raytracer::FrameSolveReport,
    ) -> LivePass {
        self.guard_live(|this| {
            if let Err(end) = this.live_ready(frame, wait, cancel) {
                return end;
            }
            let interior_extent = this.interior_extent.ensure(frame.planes, frame.material);
            let scene = frame.gpu_scene(interior_extent);
            let (sum, half_b) = buffers;
            let result = this.gpu.try_accumulate_geom_surface_live_cancellable(
                pleochroma::renderer::gpu_backend::GpuPass {
                    scene: &scene,
                    tools: frame.tools,
                    surface: &frame.surface,
                    sample_offset: pass.first_sample,
                    spp: pass.spp,
                },
                &pass.live,
                sum,
                half_b,
                cancel,
                lost,
            );
            pass_checkpoint(this.seam, PassStage::AfterRadiance);
            this.note_live_end("live", &result);
            LivePass::Ended(result)
        })
    }

    /// The live entry point with the viewport's path cache: the cached stone pixels of the
    /// live tiles shade in the GPU's phase B kernel, every other live pixel on the live path
    /// tracer. `pass` is `(first_sample, spp)`.
    ///
    /// The cache streams from system RAM to the GPU one slab at a time on every call, so
    /// nothing stays resident between passes. Same answers as the uncached entry; the buffers
    /// are untouched on `Declined` and `Cancelled` and to be thrown away on `Panicked`.
    ///
    /// `Declined`: the card does not take this pass. It may take a later one after a device
    /// loss, but the caller keeps the rest of its run on the processor, so that one picture is
    /// not split again and again.
    ///
    /// `live_cache` is the live tiles and the path cache they shade from. `buffers` is the sum and, for a caller that reads the
    /// odd-index sums, half-buffer B.
    pub(in crate::bridge::render_thread) fn try_accumulate_cached_live_cancellable(
        &mut self,
        frame: &BackendFrame<'_>,
        pass: (u32, u32),
        (live, cache): (&LiveTiles, &PathCacheFrame<'_, '_>),
        buffers: (&mut [Vec3], Option<&mut [Vec3]>),
        wait: bool,
        cancel: &AtomicBool,
    ) -> LivePass {
        self.guard_live(|this| {
            if let Err(end) = this.live_ready(frame, wait, cancel) {
                return end;
            }
            let interior_extent = this.interior_extent.ensure(frame.planes, frame.material);
            let scene = frame.gpu_scene(interior_extent);
            let mut slab_cache = GpuPathCache::new(cache, CacheTier::SystemRam);
            if let Some(limit) = this.gpu.path_cache_slab_limit() {
                slab_cache = slab_cache
                    .with_slab_budget_bytes(CacheTier::SystemRam.slab_budget_bytes().min(limit));
            }
            let (sum, half_b) = buffers;
            let gpu_pass = pleochroma::renderer::gpu_backend::GpuPass {
                scene: &scene,
                tools: frame.tools,
                surface: &frame.surface,
                sample_offset: pass.0,
                spp: pass.1,
            };
            let result = match half_b {
                Some(half_b) => this.gpu.try_accumulate_cached_live_cancellable(
                    gpu_pass,
                    live,
                    &slab_cache,
                    sum,
                    half_b,
                    cancel,
                ),
                None => this.gpu.try_accumulate_cached_cancellable(
                    gpu_pass,
                    live,
                    &slab_cache,
                    sum,
                    cancel,
                ),
            };
            pass_checkpoint(this.seam, PassStage::AfterRadiance);
            this.note_live_end("cached live", &result);
            LivePass::Ended(result)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::test_materials::hazy;
    use pleochroma::{
        geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
        optics::{
            fluorescence::Fluorescence,
            materials::GemMaterial,
            raytracer::{Camera, DEFAULT_FOV_DEG, LightingPreset, surface::SurfaceScene},
        },
        renderer::frame_scene::SceneError,
    };

    fn frame<'a>(
        camera: &'a Camera,
        planes: &'a [GpuFacetPlane],
        material: &'a GemMaterial,
    ) -> BackendFrame<'a> {
        BackendFrame {
            width: 2,
            height: 2,
            yaw: 0.0,
            pitch: 0.0,
            distance: 5.0,
            camera,
            planes,
            tools: &[],
            fluorescence: Fluorescence::none(),
            facet_finishes: &[],
            surface: SurfaceScene::IDEAL,
            ray_surface_words: &[],
            material,
            max_bounces: 1,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            spp: 1,
            sample_offset: 0,
            scene_generation: None,
        }
    }

    fn camera() -> Camera {
        Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera")
    }

    fn no_card() -> ViewportGpu {
        ViewportGpu::without_card()
    }

    #[test]
    fn the_entrance_of_the_live_passes_answers_in_one_order() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let (material, hazy) = (GemMaterial::diamond(), hazy());
        let camera = camera();
        let declined = |reason| Err(LivePass::Ended(GpuAccumulate::Declined(reason)));
        let cancel = AtomicBool::new(true);
        let calm = AtomicBool::new(false);

        let mut viewport = no_card();
        viewport.card.retired = true;
        let plain = frame(&camera, &planes, &material);
        assert_eq!(
            viewport.live_ready(&plain, false, &cancel),
            Err(LivePass::Ended(GpuAccumulate::Cancelled))
        );
        assert_eq!(
            viewport.live_ready(&plain, false, &calm),
            declined(DECLINE_GPU_RETIRED)
        );
        assert!(viewport.warmup.task.is_none());

        let mut viewport = no_card();
        for material in [&material, &hazy] {
            assert_eq!(
                viewport.live_ready(&frame(&camera, &planes, material), false, &calm),
                declined(DECLINE_NO_CARD)
            );
            assert!(viewport.warmup.task.is_none());
        }
    }

    #[test]
    fn the_end_of_a_live_pass_is_noted_once_for_both_entries() {
        let mut viewport = no_card();
        viewport.card.refused = Some("x".into());
        viewport.last_gpu_ok = false;
        viewport.note_live_end("live", &GpuAccumulate::Done);
        assert!(viewport.last_gpu_ok);
        assert_eq!(viewport.card.refused, None);

        for (end, ok) in [
            (GpuAccumulate::Declined("no"), false),
            (GpuAccumulate::Refused(SceneError::Buffer), false),
            (GpuAccumulate::Cancelled, true),
        ] {
            viewport.last_gpu_ok = true;
            viewport.note_live_end("live", &end);
            assert_eq!(viewport.last_gpu_ok, ok, "{end:?}");
        }
    }

    /// A panic inside a live pass is an answer, gives the card up, and the next pass is
    /// declined.
    #[test]
    fn a_panic_in_a_live_pass_gives_the_card_up() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let camera = camera();
        let mut viewport = no_card();

        let end = viewport.guard_live(|_| std::panic::resume_unwind(Box::new("driver")));
        assert_eq!(end, LivePass::Panicked);
        assert!(viewport.card.retired);
        assert!(!viewport.last_gpu_ok);
        assert_eq!(
            viewport.status_message(),
            Some("CPU fallback (GPU render thread panicked)")
        );

        let mut healthy = no_card();
        assert_eq!(
            healthy.guard_live(|_| LivePass::Preparing),
            LivePass::Preparing
        );
        assert!(!healthy.card.retired);

        let cancel = AtomicBool::new(false);
        let next = viewport.guard_live(|this| {
            match this.live_ready(&frame(&camera, &planes, &material), false, &cancel) {
                Ok(()) => LivePass::Preparing,
                Err(end) => end,
            }
        });
        assert_eq!(
            next,
            LivePass::Ended(GpuAccumulate::Declined(DECLINE_GPU_RETIRED))
        );
    }
}
