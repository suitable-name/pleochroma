//! GPU-resident adaptive runs through [`GpuBackend`]: [`GpuBackend::try_adaptive_resident`].
//!
//! The ordinary adaptive pass ([`GpuBackend::try_accumulate_geom_surface_live_cancellable`])
//! reads the live pixels' summed XYZ and half-buffer B back after every pass (24 bytes per live
//! pixel) so the host can measure the tiles. A resident run keeps both accumulators on the GPU
//! for the whole run:
//!
//! - [`GpuResidentRun::pass`] traces a pass into the resident buffers and reads nothing back;
//! - [`GpuResidentRun::tile_errors`] runs the convergence check on the GPU and reads back one
//!   `f32` (4 bytes) per live tile;
//! - [`GpuResidentRun::finish`] reads the whole image back once, at the end.
//!
//! The decision (dilation, which tiles stop) stays on the host, in
//! `AdaptiveRun::finish_pass_with_tile_errors`, over the tile values; the host path and this one
//! share it.
//!
//! # When it declines
//!
//! [`GpuBackend::try_adaptive_resident`] returns `None` wherever the live entry declines (too
//! many tools, `work_decline`, a lost device, no renderer, the legacy wavefront kernels), and
//! when the frame's accumulators do not fit one storage binding of the device or another run
//! already holds the resident frame. A run that fails MID-run (a device loss, a cancelled
//! pass, a refused pass) is dead: its sums lived on the GPU, so the caller restarts the render
//! on the host path from sample zero. A run is local to this one backend's GPU; remote and
//! hybrid passes (the tile split of the export thread) keep the host path.

use std::sync::{
    Mutex, TryLockError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use glam::Vec3;

use super::{
    DECLINE_DEVICE_LOST, DECLINE_FRAME_SIZE, DECLINE_NO_ADAPTER, GpuBackend, error_reason,
};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::raytracer::{FrameSolveReport, surface::SurfaceScene},
    renderer::{
        adaptive::{NoiseMetric, Pass, PendingCheck},
        buffers::GpuSurfaceScene,
        gpu::{
            GpuFrameError, GpuFrameRenderer, GpuFrameScene,
            frame::{
                ChunkCursor, ChunkTurnOutcome, LivePass, ResidentCheck, TurnRequest,
                classify_material,
            },
        },
        gpu_backend::{GpuAccumulate, GpuPipelineKind, GpuSceneRef, turnstile::CHUNKS_PER_TURN},
    },
};

/// The id the next resident run takes; ids are never reused within a process.
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// One adaptive render whose sums live on the GPU; see the module documentation.
///
/// Dropping the run frees the resident buffers and never waits for the renderer: they are freed
/// at once when it is free, and at its next lock when another render holds it.
pub struct GpuResidentRun<'a> {
    backend: &'a GpuBackend,
    owner: u64,
    scene: GpuSceneRef<'a>,
    tools: &'a [ToolPrimitive],
    surface: GpuSurfaceScene,
    /// Set by the first pass or check that did not complete; the run is unusable after it.
    failed: bool,
    /// Set once the run freed its buffers under a lock it already held (the final readback);
    /// the drop then has nothing left to free.
    released: bool,
}

/// Decline reason: an earlier pass or check of the run did not complete.
const DECLINE_RESIDENT_ENDED: &str = "The resident run has ended";

impl GpuBackend {
    /// Starts a GPU-resident adaptive run over `scene`, or `None` to take the host path.
    ///
    /// `pass_spp` is the samples per pass, checked against the work limits like every pass of
    /// the live entry. See the module documentation for what makes it decline.
    ///
    /// Takes no caller buffer, so there is no length to check: the sums stay on the GPU.
    #[must_use]
    pub fn try_adaptive_resident<'a>(
        &'a self,
        scene: &GpuSceneRef<'a>,
        tools: &'a [ToolPrimitive],
        surface: &SurfaceScene<'_>,
        pass_spp: u32,
    ) -> Option<GpuResidentRun<'a>> {
        let frame = scene.frame();
        let accepted = match super::super::admission::admit(
            &frame,
            tools,
            *surface,
            scene.interior_extent.as_ref(),
        ) {
            Ok(accepted) => accepted,
            Err(reason) => {
                tracing::debug!(%reason, "GPU declined a resident run");
                return None;
            }
        };
        if scene.width == 0 || scene.height == 0 || self.work_decline(scene, pass_spp).is_some() {
            return None;
        }
        if self.lost.load(Ordering::Acquire) && !self.try_recover() {
            return None;
        }
        let mutex = self.renderer.as_ref()?;
        let owner = NEXT_OWNER.fetch_add(1, Ordering::Relaxed);
        {
            let ticket = self.turnstile.take_ticket();
            let _turn = self.turnstile.wait_for_turn(ticket);
            let mut renderer = self.lock_renderer(mutex)?;
            if renderer.pipeline_kind() != GpuPipelineKind::Megakernel {
                tracing::debug!("GPU declined a resident run: the legacy wavefront is selected");
                return None;
            }
            if let Err(reason) = super::super::admission::check_geometry_binding(
                &frame,
                tools,
                &renderer.context().device.limits(),
            ) {
                tracing::debug!(%reason, "GPU declined a resident run");
                return None;
            }
            if pass_spp > 0 && renderer.ring_need(1, pass_spp).is_none() {
                let reason = super::super::GpuSceneDecline::SampleBinding;
                tracing::debug!(%reason, "GPU declined a resident run");
                return None;
            }
            if let Err(error) = renderer.begin_resident(owner, scene.width, scene.height) {
                drop(renderer);
                self.note_resident_error(error);
                return None;
            }
        }
        Some(GpuResidentRun {
            backend: self,
            owner,
            scene: GpuSceneRef {
                camera: scene.camera,
                width: scene.width,
                height: scene.height,
                planes: scene.planes,
                facet_finishes: scene.facet_finishes,
                material: scene.material,
                max_bounces: accepted.bounce_budget,
                environment: scene.environment,
                estimator: scene.estimator,
                interior_extent: accepted.extent,
            },
            tools,
            surface: GpuSurfaceScene::from_scene(surface),
            failed: false,
            released: false,
        })
    }

    /// Logs why a resident run could not start or continue; a lost device marks the backend
    /// lost, anything else is an ordinary decline.
    fn note_resident_error(&self, error: GpuFrameError) {
        match error {
            GpuFrameError::DeviceLost(why) => {
                tracing::warn!(
                    "GPU device lost ({why}), disabling the GPU backend until a fresh \
                     device is acquired -- meanwhile every call falls back to the CPU \
                     tracer"
                );
                self.mark_lost(why);
            }
            other => {
                tracing::debug!("GPU declined this resident adaptive run: {other}");
            }
        }
    }
}

impl GpuResidentRun<'_> {
    /// Traces `pass` into the resident sums: the samples `pass.first_sample..+pass.spp` go into
    /// every pixel of `pass.live` and the odd-index ones into half-buffer B. Reads nothing back.
    ///
    /// [`GpuAccumulate::Done`] means the pass is in the resident sums. Any other outcome ends
    /// the run (it answers [`GpuAccumulate::Declined`] from then on): the sums may hold part of
    /// the pass, so the caller either stops (cancelled) or renders again on the host.
    pub fn pass(&mut self, pass: &Pass, cancel: &AtomicBool) -> GpuAccumulate {
        if self.failed {
            return GpuAccumulate::Declined(DECLINE_RESIDENT_ENDED);
        }
        let outcome = self.run_pass(pass, cancel);
        if outcome != GpuAccumulate::Done {
            self.failed = true;
        }
        outcome
    }

    fn run_pass(&self, pass: &Pass, cancel: &AtomicBool) -> GpuAccumulate {
        let backend = self.backend;
        if pass.live.width() != self.scene.width || pass.live.height() != self.scene.height {
            tracing::debug!("GPU declined: {DECLINE_FRAME_SIZE}");
            return GpuAccumulate::Declined(DECLINE_FRAME_SIZE);
        }
        if let Err(reason) =
            super::super::admission::check_sample_range(pass.first_sample, pass.spp)
        {
            return GpuAccumulate::Declined(reason.message());
        }
        if let Some(reason) = backend.work_decline(&self.scene, pass.spp) {
            return GpuAccumulate::Declined(reason);
        }
        if backend.lost.load(Ordering::Acquire) {
            return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
        }
        let Some(mutex) = &backend.renderer else {
            return GpuAccumulate::Declined(DECLINE_NO_ADAPTER);
        };
        if pass.spp == 0 || pass.live.is_empty() {
            return GpuAccumulate::Done;
        }
        let gpu_scene = GpuFrameScene {
            camera: self.scene.camera,
            width: self.scene.width,
            height: self.scene.height,
            planes: self.scene.planes,
            facet_finishes: self.scene.facet_finishes,
            material: self.scene.material,
            max_bounces: self.scene.max_bounces,
            environment: self.scene.environment,
        };
        let request = TurnRequest {
            scene: &gpu_scene,
            tools: self.tools,
            pipeline_class: classify_material(gpu_scene.material),
            sample_offset: pass.first_sample,
            spp: pass.spp,
            cancel: Some(cancel),
            max_chunks: backend
                .configured_limits()
                .map_or(CHUNKS_PER_TURN, |limits| limits.chunks_per_turn),
            surface: Some(&self.surface),
            estimator: self.scene.estimator,
            interior_extent: self.scene.interior_extent.clone(),
        };
        if let Err(reason) =
            backend.check_scratch_device_admission(mutex, &gpu_scene, self.tools, 1, pass.spp)
        {
            return GpuAccumulate::Declined(reason);
        }
        let live_pass = match backend.begin_live_pass(mutex, &pass.live) {
            Ok(live_pass) => live_pass,
            Err(reason) => return GpuAccumulate::Declined(reason),
        };
        self.run_resident_turns(mutex, &request, &live_pass)
    }

    /// Runs `request` over `live_pass` turn by turn into the resident sums, until it completes,
    /// is cancelled or declines. The turn loop of the live entry's `run_live_turns`.
    fn run_resident_turns(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        request: &TurnRequest<'_>,
        live_pass: &LivePass,
    ) -> GpuAccumulate {
        let backend = self.backend;
        let mut cursor = ChunkCursor::default();
        loop {
            // FIFO admission across every caller sharing this backend, a ticket per turn.
            let ticket = backend.turnstile.take_ticket();
            let _turn = backend.turnstile.wait_for_turn(ticket);
            // Re-checked after waiting: the turn ahead may have lost the device.
            if backend.lost.load(Ordering::Acquire) {
                return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
            }
            let Some(mut renderer) = backend.lock_renderer(mutex) else {
                return GpuAccumulate::Declined(DECLINE_DEVICE_LOST);
            };
            if let Some(limits) = backend.configured_limits() {
                renderer.set_chunk_budget_bytes(limits.chunk_budget_bytes);
            }
            let outcome =
                renderer.accumulate_live_resident_turn(self.owner, request, live_pass, &mut cursor);
            drop(renderer);

            match outcome {
                Ok(ChunkTurnOutcome::Done) => return GpuAccumulate::Done,
                Ok(ChunkTurnOutcome::Cancelled) => return GpuAccumulate::Cancelled,
                Ok(ChunkTurnOutcome::MoreWork) => {}
                Err(error) => {
                    let reason = error_reason(&error);
                    backend.note_resident_error(error);
                    return GpuAccumulate::Declined(reason);
                }
            }
        }
    }

    /// The noise of every tile of `check.live` after the pass just traced, measured on the GPU.
    ///
    /// One `f32` per tile, in the order of `check.live.indices()`, in the unit of `metric`
    /// (`scale` multiplies the means before the tone-map, as in `AdaptiveRun::finish_pass`);
    /// feed it to `AdaptiveRun::finish_pass_with_tile_errors`. `None` (the run is then dead)
    /// when the GPU could not measure.
    pub fn tile_errors(
        &mut self,
        check: &PendingCheck,
        scale: f32,
        metric: NoiseMetric,
    ) -> Option<Vec<f32>> {
        if self.failed {
            return None;
        }
        let result = self.measure(check, scale, metric);
        if result.is_none() {
            self.failed = true;
        }
        result
    }

    fn measure(&self, check: &PendingCheck, scale: f32, metric: NoiseMetric) -> Option<Vec<f32>> {
        let backend = self.backend;
        let mutex = backend.renderer.as_ref()?;
        let ticket = backend.turnstile.take_ticket();
        let _turn = backend.turnstile.wait_for_turn(ticket);
        if backend.lost.load(Ordering::Acquire) {
            return None;
        }
        let mut renderer = backend.lock_renderer(mutex)?;
        let request = ResidentCheck {
            live: &check.live,
            samples: check.samples,
            odd_samples: check.odd_samples,
            scale,
            metric,
        };
        match renderer.resident_tile_noise(self.owner, &request) {
            Ok(noises) => Some(noises),
            Err(error) => {
                drop(renderer);
                backend.note_resident_error(error);
                None
            }
        }
    }

    /// Ends the run and returns the summed XYZ and half-buffer B of every pixel (full frame,
    /// row-major) in one readback, with what the whole run lost to crystal boundary solves;
    /// `None` when the GPU could not deliver them.
    #[must_use]
    pub fn finish(mut self) -> Option<(Vec<Vec3>, Vec<Vec3>, FrameSolveReport)> {
        if self.failed {
            return None;
        }
        let backend = self.backend;
        let mutex = backend.renderer.as_ref()?;
        let ticket = backend.turnstile.take_ticket();
        let _turn = backend.turnstile.wait_for_turn(ticket);
        if backend.lost.load(Ordering::Acquire) {
            return None;
        }
        let mut renderer = backend.lock_renderer(mutex)?;
        let result = renderer.read_resident(self.owner);
        // The run ends here, so its sums are freed under the lock the readback already holds.
        renderer.release_resident(self.owner);
        drop(renderer);
        self.failed = true;
        self.released = true;
        match result {
            Ok(images) => Some(images),
            Err(error) => {
                backend.note_resident_error(error);
                None
            }
        }
    }
}

impl Drop for GpuResidentRun<'_> {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        let Some(mutex) = &self.backend.renderer else {
            return;
        };
        // Never waits: another render may hold the renderer for a whole turn, and for minutes
        // while it compiles a kernel. A busy renderer is handed the run instead.
        match mutex.try_lock() {
            Ok(mut renderer) => renderer.release_resident(self.owner),
            Err(TryLockError::WouldBlock) => {
                self.backend.defer_resident_release(mutex, self.owner);
            }
            // A poisoned renderer is replaced on recovery and takes the run's buffers with it,
            // so nothing is freed in a state a panic left unknown.
            Err(TryLockError::Poisoned(_)) => {}
        }
    }
}
