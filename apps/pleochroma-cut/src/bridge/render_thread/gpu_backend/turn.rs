//! The GPU turn of one viewport pass, with or without the guide prepass beside it.

use super::{
    BackendFrame, FrameOutputs, PassStage, ViewportGpu, guarded_pass, live_guides, pass_checkpoint,
    tracked_gpu_turn,
};
use crate::gui::thread_start::start_scoped;
use glam::Vec3;
use pleochroma::{
    optics::raytracer::FrameSolveReport,
    renderer::gpu_backend::{GpuAccumulate, GpuPass, GpuSceneRef, RequestTiming},
};
use std::sync::atomic::AtomicBool;

impl ViewportGpu {
    /// The GPU turn of a pass. With `overlap` the guide prepass runs beside it under
    /// [`guarded_pass`]; `None` when that guarded work panicked and the pass buffer was zeroed,
    /// as the pass got it. A panic of the GPU turn itself retires the GPU backend (never
    /// retried, like a lost device); a panic of the guide work alone only discards the pass.
    ///
    /// What a traced picture lost to failed field solves is merged into `lost`; the caller
    /// keeps it only with the pass.
    pub(super) fn gpu_turn(
        &mut self,
        scene: &GpuSceneRef<'_>,
        frame: &BackendFrame<'_>,
        out: &mut FrameOutputs<'_>,
        (overlap, key): (bool, &crate::bridge::frame_cache::guide_pass::GuideKey),
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> Option<(GpuAccumulate, Option<RequestTiming>)> {
        let mut gpu_panicked = false;
        let turn = guarded_pass(out, |out| {
            if overlap {
                self.accumulate_beside_prepass(
                    scene,
                    frame,
                    out.accum,
                    (cancel, &mut gpu_panicked, key.clone()),
                    lost,
                )
            } else {
                let seam = self.seam;
                tracked_gpu_turn(&mut gpu_panicked, || {
                    pass_checkpoint(seam, PassStage::BeforeRadiance);
                    let timed = self.gpu.try_accumulate_filtered_timed(
                        GpuPass {
                            scene,
                            tools: frame.tools,
                            surface: &frame.surface,
                            sample_offset: frame.sample_offset,
                            spp: frame.spp,
                        },
                        out.accum,
                        cancel,
                        |_| {},
                        lost,
                    );
                    pass_checkpoint(seam, PassStage::AfterRadiance);
                    timed
                })
            }
        });
        if turn.is_none() && gpu_panicked {
            tracing::error!("the GPU turn panicked; retiring the GPU backend");
            self.retire();
        }
        turn
    }

    /// Runs the GPU turn on this thread while a scoped thread generates `frame`'s guide
    /// buffers into the cache (same call, same inputs as [`Self::copy_guides`] would make
    /// afterwards, so the buffers are bit-identical; only the time differs). The prepass
    /// is joined when the scope ends, before anything reads the guides. A panic in either
    /// half propagates out of the scope exactly as the sequential code's would. When the
    /// system refuses the thread, the turn runs alone and [`Self::copy_guides`] computes the
    /// guides after it, as in a pass without overlap.
    fn accumulate_beside_prepass(
        &mut self,
        scene: &GpuSceneRef<'_>,
        frame: &BackendFrame<'_>,
        accum: &mut [Vec3],
        (cancel, gpu_panicked, key): (
            &AtomicBool,
            &mut bool,
            crate::bridge::frame_cache::guide_pass::GuideKey,
        ),
        lost: &mut FrameSolveReport,
    ) -> (GpuAccumulate, Option<RequestTiming>) {
        let seam = self.seam;
        let (gpu, guides) = (&mut self.gpu, &mut self.guides);
        std::thread::scope(|scope| {
            if let Err(error) = start_scoped("live-guides", scope, move || {
                let _ = live_guides(|threads| {
                    pass_checkpoint(seam, PassStage::GuideJoin);
                    guides.ensure_geom_cancellable_threads(key, frame.stone(), threads, cancel)
                });
            }) {
                tracing::warn!(%error, "no thread for the guides; they are computed after the pass");
            }
            tracked_gpu_turn(gpu_panicked, || {
                pass_checkpoint(seam, PassStage::BeforeRadiance);
                let timed = gpu.try_accumulate_filtered_timed(
                    GpuPass {
                        scene,
                        tools: frame.tools,
                        surface: &frame.surface,
                        sample_offset: frame.sample_offset,
                        spp: frame.spp,
                    },
                    accum,
                    cancel,
                    |_| {},
                    lost,
                );
                pass_checkpoint(seam, PassStage::AfterRadiance);
                timed
            })
        })
    }
}
