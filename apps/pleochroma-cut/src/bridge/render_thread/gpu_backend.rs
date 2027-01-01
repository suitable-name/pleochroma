//! The GPU backend wrapper and frame dispatch: `ViewportGpu` (the shared `GpuBackend`
//! plus the guide buffers it cannot produce itself), the hybrid CPU+GPU pacing state,
//! and the per-frame dispatch that picks between them.

#[cfg(feature = "render-bench")]
mod benchmark_observation;
mod calibration;
mod dispatch;
mod live;
pub(super) mod owned_frame;
mod pacing;
mod pass_seam;
mod status;
mod turn;
mod warmup;
#[cfg(feature = "render-bench")]
use super::engine::observation::{BenchmarkObservation, PhaseTimer};
use super::context::wake::LoopWake;
#[cfg(test)]
use crate::settings::model::LocalComputeTarget;
#[cfg(test)]
use dispatch::accumulate_frame_samples;
pub(super) use dispatch::{accumulate_frame_samples_cancellable, hash_workload_view};
use glam::Vec3;
pub(super) use live::LivePass;
pub(super) use pacing::HybridPacing;
pub(in crate::bridge::render_thread) use pass_seam::PassStage;
use pass_seam::{PassSeam, pass_checkpoint};
use status::CardStatus;
#[cfg(all(feature = "render-bench", feature = "gpu"))]
use pleochroma::renderer::gpu_backend::RequestTiming;
use pleochroma::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish, FrameSolveReport,
            surface::{FacetSurface, SurfaceScene},
        },
    },
    renderer::gpu_backend::{
        GpuAccumulate, GpuBackend, GpuSceneRef, InteriorExtent, scene_routes_to_gpu_with_tools,
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Decline reason: the viewport gave the card up for this session.
const DECLINE_GPU_RETIRED: &str = "The viewport retired the GPU backend";
/// Decline reason: the frame is the CPU tracer's alone (a material with light sources of its
/// own, a preset only the `physical-color` feature offers, more tools than the kernels trace).
const DECLINE_FRAME_ON_CPU: &str = "The frame is not traced on the GPU";
/// Decline reason: the computer has no graphics card to use.
const DECLINE_NO_CARD: &str = "There is no graphics card to trace on";
/// Decline reason: the preparation worker has not finished the GPU uploads of the frame.
const DECLINE_NOT_PREPARED: &str = "The GPU preparation of the frame is not ready";
/// Decline reason: the device was lost and is not back yet.
const DECLINE_LOST: &str = "The graphics device is lost";
/// Decline reason: the guide work panicked after the GPU radiance was written; the partial pass
/// was discarded.
const DECLINE_GUIDES_PANICKED: &str = "The guide pass panicked; the partial GPU pass was discarded";
/// Decline reason: the GPU turn itself panicked; the partial pass was discarded and the card
/// given up for this session.
const DECLINE_GPU_TURN_PANICKED: &str =
    "The GPU turn panicked; the partial pass was discarded and the GPU backend retired";

/// One frame's scene, as both backends need it. Bundled so the GPU and CPU paths
/// (see [`ViewportGpu::try_accumulate_cancellable`]) share one description.
#[derive(Clone, Copy)]
pub(super) struct BackendFrame<'a> {
    pub(super) width: u32,
    pub(super) height: u32,
    /// The orbit pose `camera` was built from, before its roll and pan. Image caches key on the
    /// built `camera` instead (see `bridge::frame_cache::guide_pass`), which carries both.
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    pub(super) distance: f32,
    pub(super) camera: &'a Camera,
    pub(super) planes: &'a [GpuFacetPlane],
    /// The concave tools cut out of `planes`; empty for a planar stone. The GPU kernels
    /// trace them (`GpuBackend::try_accumulate_geom`), up to `GPU_MAX_TOOL_PRIMITIVES`
    /// (see [`BackendFrame::routes_to_gpu`]).
    pub(super) tools: &'a [ToolPrimitive],
    /// The material's own light sources (`RenderContext::active_fluorescence`), empty for
    /// every other material. A frame with such sources never reaches the GPU either.
    pub(super) fluorescence: &'a Fluorescence,
    /// Frosted girdle: `&[]` when `RenderContext::switches.girdle_frosted` is off, which both
    /// backends treat as all-polished.
    pub(super) facet_finishes: &'a [FacetFinish],
    /// The facet surfaces, faceting machine and abraded edge; [`SurfaceScene::IDEAL`] for a
    /// perfect polish. Both tracers read it: the CPU tracer directly, the GPU kernels through
    /// `GpuBackend::try_accumulate_geom_surface`.
    pub(super) surface: SurfaceScene<'a>,
    /// The requested surface words; read only by `engine::ray_finishes`.
    pub(super) ray_surface_words: &'a [FacetSurface],
    pub(super) material: &'a GemMaterial,
    pub(super) max_bounces: u32,
    pub(super) environment: EnvironmentSource<'a>,
    pub(super) spp: u32,
    /// Samples already in the accumulation buffer. Seeds each sample's jitter/RNG on
    /// both backends, so this must keep advancing across frames or samples repeat.
    pub(super) sample_offset: u32,
    /// `RenderContext::scene_generation` of the scene this frame traces: a frame of one
    /// generation is the same stone, material and lighting,
    /// so [`HybridPacing::prepare_frame`] hashes it once. `None` for a frame with no such
    /// generation (export, benchmark, warmup), which is hashed every time.
    pub(super) scene_generation: Option<u64>,
}

impl BackendFrame<'_> {
    /// This frame for `count` of its samples, after the first `skip`.
    pub(super) const fn share(&self, skip: u32, count: u32) -> Self {
        Self {
            sample_offset: self.sample_offset + skip,
            spp: count,
            ..*self
        }
    }

    /// The frame's stone: the polyhedron with its tools.
    pub(super) const fn stone(&self) -> StoneGeometry<'_> {
        StoneGeometry {
            planes: self.planes,
            tools: self.tools,
        }
    }

    /// Whether the GPU may trace this frame at all: a supported material, at most
    /// `GPU_MAX_TOOL_PRIMITIVES` concave tools, no light sources of the material's own and no
    /// preset of the `physical-color` feature ([`scene_routes_to_gpu_with_tools`]). Every GPU entry point below asks it first, so a
    /// frame the GPU cannot trace takes the CPU tracer for every compute target.
    pub(super) fn routes_to_gpu(&self) -> bool {
        scene_routes_to_gpu_with_tools(
            self.material,
            self.stone(),
            self.fluorescence,
            self.environment.lighting_preset().unwrap_or_default(),
        )
    }

    /// The scene reference the GPU entry points take: every field of the frame, with
    /// `interior_extent` and no estimator.
    pub(super) const fn gpu_scene(
        &self,
        interior_extent: Option<InteriorExtent>,
    ) -> GpuSceneRef<'_> {
        GpuSceneRef {
            camera: self.camera,
            width: self.width,
            height: self.height,
            planes: self.planes,
            facet_finishes: self.facet_finishes,
            material: self.material,
            max_bounces: self.max_bounces,
            environment: self.environment,
            estimator: None,
            interior_extent,
        }
    }
}

/// The four per-pixel buffers a frame writes: the radiance running sum, plus the three
/// first-hit guide buffers the A-Trous denoiser keys on.
pub(super) struct FrameOutputs<'a> {
    pub(super) accum: &'a mut [Vec3],
    pub(super) depth: &'a mut [f32],
    pub(super) normal: &'a mut [Vec3],
    pub(super) facet_id: &'a mut [i32],
}

/// The three first-hit guide buffers of a frame, without its radiance sum.
pub(super) struct GuideBuffers<'a> {
    pub(super) depth: &'a mut [f32],
    pub(super) normal: &'a mut [Vec3],
    pub(super) facet_id: &'a mut [i32],
}

impl FrameOutputs<'_> {
    /// The radiance sum and the guide buffers, borrowed apart.
    pub(super) const fn split(&mut self) -> (&mut [Vec3], GuideBuffers<'_>) {
        (
            &mut *self.accum,
            GuideBuffers {
                depth: &mut *self.depth,
                normal: &mut *self.normal,
                facet_id: &mut *self.facet_id,
            },
        )
    }
}

/// The render loop's per-frame demands on the guide work ([`ViewportGpu::ask_for_guides`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GuideDemand {
    /// Whether this frame's path signature will be consumed (denoiser on and camera at
    /// rest). When `false` the guide prepass runs with `n_d = 0.0`: no signature walk (1-3
    /// extra intersections per pixel), because [`ViewportGpu::sync_path_sig`] would zero the
    /// signature anyway. The guide key carries the effective `n_d`, so the first frame after
    /// the camera stops sees a different key and regenerates the guides with the signature.
    pub(super) path_sig_wanted: bool,
    /// Whether the buffers the coming frame writes its guides into already hold this view's
    /// guides (`PassBudget::guides_valid`: a pass of the same epoch has committed them). The
    /// guides depend on the geometry and camera only, and any change of either resets the
    /// epoch, so a GPU pass of a valid epoch neither runs the prepass nor reads the guides
    /// back.
    pub(super) guides_valid: bool,
}

/// An explicit GPU choice waits for a kernel, never for a device that was lost.
const fn waits_for_card(explicit: bool, lost: bool) -> bool {
    explicit && !lost
}

/// The viewport's GPU backend: the shared [`GpuBackend`] plus the guide buffers it cannot
/// produce.
///
/// The GPU returns radiance only, with no first-hit depth, normal or facet id for the
/// A-Trous denoiser. These come from `bridge::frame_cache::guide_pass`, a primary-ray
/// prepass cached on pose and geometry.
pub(super) struct ViewportGpu {
    /// Shared with the startup shader cache build (`bridge::shader_cache`) once the preparation
    /// worker takes it from there.
    gpu: Arc<GpuBackend>,
    warmup: warmup::PathWarmup,
    /// The wake of the render loop; a finished preparation notifies it.
    wake: Arc<LoopWake>,
    shared_hdr: Option<std::sync::Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    guides: crate::bridge::frame_cache::guide_pass::GuideCache,
    /// The extent of the viewport's stone, measured once per design for the play-of-color decline.
    interior_extent: crate::bridge::frame_cache::interior_extent::InteriorExtentCache,
    /// Key of the guide buffers currently copied into the render loop's buffers. An
    /// unchanged pose copies nothing.
    applied_guide_key: Option<crate::bridge::frame_cache::guide_pass::GuideKey>,
    /// Key of the path signature currently held by the render loop's signature buffer
    /// (`None`: the buffer is zeroed or unset); see [`Self::sync_path_sig`].
    path_sig_key: Option<crate::bridge::frame_cache::guide_pass::GuideKey>,
    /// What the render loop asks of the guide work this frame; see [`GuideDemand`].
    guide_demand: GuideDemand,
    /// Whether the last GPU request was accepted. The guide prepass is only started
    /// speculatively, beside the GPU turn, while this holds, so a backend that keeps
    /// declining (lost device, oversized map) never pays a prepass for a CPU frame.
    last_gpu_ok: bool,
    /// Where a test build fails a pass; carries nothing in production.
    seam: PassSeam,
    /// What the passes since [`Self::take_solve_report`] lost to failed field solves, on the
    /// CPU and on the GPU; the render loop adds it to the accumulation it belongs to.
    solve_report: FrameSolveReport,
    /// The `(first sample, count)` ranges the CPU tracer added to a pass, in order. A test
    /// reads it as the ledger of the CPU fallback.
    #[cfg(all(test, feature = "gpu"))]
    cpu_ranges: Vec<(u32, u32)>,
    /// How many guide keys (each a hash of the stone) were built; one per GPU pass. A test
    /// seam, per instance.
    #[cfg(test)]
    guide_key_builds: std::sync::atomic::AtomicUsize,
    /// The facts behind the graphics-status banner (`ViewportModel.gpu_status_text`).
    ///
    /// `card.retired` is set when a panic of the GPU turn itself is observed (caught by the
    /// guarded pass, or seen through the joined `hybrid_frame` thread); a panic of the guide
    /// work alone does not set it. See [`CardStatus::retired`].
    card: CardStatus,
    /// The timing summary the last GPU request returned with its result (`None` when timing is
    /// off or the request never reached the GPU); taken by [`Self::take_pass_summary`].
    #[cfg(all(feature = "render-bench", feature = "gpu"))]
    pass_summary: Option<RequestTiming>,
    #[cfg(feature = "render-bench")]
    observation: BenchmarkObservation,
}

/// The status text while a GPU compiler/upload worker is running. It is no fault: the main
/// window keeps it out of the graphics-status banner.
pub const PREPARING_STATUS: &str = "Preparing GPU renderer";

impl ViewportGpu {
    pub(super) fn acquire(wake: Arc<LoopWake>) -> Self {
        #[cfg(not(test))]
        let gpu = GpuBackend::disabled();
        #[cfg(test)]
        let gpu = {
            #[cfg(feature = "ui-harness")]
            if crate::harness_support::viewport_rendering_disabled() {
                return Self::from_backend(GpuBackend::disabled(), true, wake);
            }
            GpuBackend::acquire()
        };
        Self::from_backend(gpu, cfg!(test), wake)
    }

    pub(super) fn from_backend(
        gpu: GpuBackend,
        already_acquired: bool,
        wake: Arc<LoopWake>,
    ) -> Self {
        Self {
            gpu: Arc::new(gpu),
            warmup: warmup::PathWarmup::new(already_acquired),
            wake,
            shared_hdr: None,
            guides: crate::bridge::frame_cache::guide_pass::GuideCache::new(),
            interior_extent: crate::bridge::frame_cache::interior_extent::InteriorExtentCache::new(
            ),
            applied_guide_key: None,
            path_sig_key: None,
            guide_demand: GuideDemand {
                path_sig_wanted: true,
                guides_valid: false,
            },
            last_gpu_ok: true,
            seam: PassSeam::default(),
            solve_report: FrameSolveReport::default(),
            #[cfg(all(test, feature = "gpu"))]
            cpu_ranges: Vec::new(),
            #[cfg(test)]
            guide_key_builds: std::sync::atomic::AtomicUsize::new(0),
            card: CardStatus::default(),
            #[cfg(all(feature = "render-bench", feature = "gpu"))]
            pass_summary: None,
            #[cfg(feature = "render-bench")]
            observation: BenchmarkObservation::default(),
        }
    }

    /// The timing summary of the last GPU request, once: the one that request returned with its
    /// own result, so a request that never reached the GPU leaves none behind.
    #[cfg(all(feature = "render-bench", feature = "gpu"))]
    pub(super) const fn take_pass_summary(&mut self) -> Option<RequestTiming> {
        self.pass_summary.take()
    }

    /// The wake of the render loop this viewport belongs to.
    pub(super) const fn wake(&self) -> &Arc<LoopWake> {
        &self.wake
    }

    /// Declares what the coming frame needs of the guide work. Whoever runs a pass calls it
    /// before every frame.
    pub(super) const fn ask_for_guides(&mut self, demand: GuideDemand) {
        self.guide_demand = demand;
    }

    /// What was last asked of the guide work.
    #[cfg(test)]
    pub(super) const fn guide_demand(&self) -> GuideDemand {
        self.guide_demand
    }

    /// The `n_d` the guide prepass runs with: the material's, or `0.0` ("no signature")
    /// while [`GuideDemand::path_sig_wanted`] is off. Depth, normal and facet id do not
    /// depend on it.
    fn guide_n_d(&self, frame: &BackendFrame<'_>) -> f32 {
        if self.guide_demand.path_sig_wanted {
            frame.material.dispersion.n_d()
        } else {
            0.0
        }
    }

    /// Gives the card up; see [`CardStatus::retired`].
    pub(super) const fn retire(&mut self) {
        self.card.retired = true;
    }

    /// Whether the card has been given up.
    pub(super) const fn retired(&self) -> bool {
        self.card.retired
    }

    /// Records that the CPU tracer added the samples `range` (`(first, count)`) to the pass,
    /// and keeps what it lost to failed field solves.
    pub(super) fn note_cpu_range(&mut self, report: FrameSolveReport, range: (u32, u32)) {
        self.solve_report.merge(report);
        #[cfg(all(test, feature = "gpu"))]
        self.cpu_ranges.push(range);
        #[cfg(not(all(test, feature = "gpu")))]
        let _ = range;
    }

    /// What the passes since the last call lost to failed field solves.
    pub(super) fn take_solve_report(&mut self) -> FrameSolveReport {
        std::mem::take(&mut self.solve_report)
    }

    /// The text of the graphics-status banner, `None` when there is nothing to say. Its
    /// sources are the fields of [`CardStatus`]. `Reports::gpu_status` pushes it when it
    /// changed.
    pub(super) fn status_message(&self) -> Option<&str> {
        self.card.text()
    }

    /// The Ray-Traced view is drawn and says `status`.
    pub(super) const fn set_ray_status(&mut self, status: Option<&'static str>) {
        self.card.show_ray(status);
    }

    /// The frame is Path-Traced again: the Ray-Traced view's text is not shown any more.
    pub(super) const fn clear_ray_status(&mut self) {
        self.card.show_path();
    }

    /// Drops "Preparing GPU renderer" when the frame runs on the CPU and nothing polls
    /// the preparation worker (CPU target, or a scene the GPU does not trace). Every other
    /// fact stays: it still describes the GPU.
    pub(super) fn clear_preparing_status(&mut self) {
        self.card.drop_preparing();
    }

    /// Forgets the applied guide key, so the next GPU frame copies its guide buffers even
    /// when the pose and geometry match the last copy.
    ///
    /// Call this whenever another writer has changed `depth`, `normal` or `facet_id`: a CPU
    /// scanline frame, or a reset in `frame_helpers::update_accumulation_state`. Otherwise
    /// the next GPU frame would skip the copy and feed the denoiser stale guides.
    pub(super) const fn invalidate_guide_cache(&mut self) {
        self.applied_guide_key = None;
    }

    /// Accumulates one frame's samples on the GPU and refreshes the guide buffers.
    ///
    /// Declines without touching `out` when the GPU cannot take the frame or this backend
    /// was already [`Self::retire`]d; the caller then runs the CPU path for this frame.
    /// Cancellation is told apart from a decline, since only a decline asks for that
    /// fallback. A cancelled guide pass may follow completed GPU radiance, so the caller
    /// discards its staged output rather than count those samples.
    ///
    /// # Lost devices
    ///
    /// Recovery belongs to [`GpuBackend`] alone. A lost device makes it decline, and at the
    /// start of a later request it re-acquires a device once its cool-down has passed
    /// (`GpuBackend::try_recover`). This wrapper only reports. An ordinary decline
    /// (unsupported material or environment, or no adapter) runs the frame on the CPU with
    /// no status change. A decline caused by a loss also sets `card.lost`, which clears when
    /// a GPU frame succeeds again.
    fn try_accumulate_cancellable(
        &mut self,
        frame: &BackendFrame<'_>,
        out: &mut FrameOutputs<'_>,
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        #[cfg(all(feature = "render-bench", feature = "gpu"))]
        {
            self.pass_summary = None;
        }
        debug_assert!(
            out.accum.iter().all(|sum| *sum == Vec3::ZERO),
            "a pass starts from a zeroed buffer"
        );
        if cancel.load(Ordering::Relaxed) {
            return GpuAccumulate::Cancelled;
        }
        // A frame the GPU cannot trace (fluorescence, a UV lamp, more tools than the kernels
        // trace) is the CPU tracer's alone, and that is no fault of the device: decline
        // without writing to `card` so the banner stays quiet.
        if self.card.retired || !frame.routes_to_gpu() {
            #[cfg(feature = "render-bench")]
            self.note_benchmark_gpu_decline();
            return GpuAccumulate::Declined(if self.card.retired {
                DECLINE_GPU_RETIRED
            } else {
                DECLINE_FRAME_ON_CPU
            });
        }
        if !self.poll_preparation(frame) {
            return GpuAccumulate::Declined(DECLINE_NOT_PREPARED);
        }
        // The crate's pass would try to get a lost device back on this thread.
        if self.gpu.is_lost() {
            self.last_gpu_ok = false;
            self.sync_device_loss();
            return GpuAccumulate::Declined(DECLINE_LOST);
        }
        let interior_extent = self.interior_extent.ensure(frame.planes, frame.material);
        let scene = frame.gpu_scene(interior_extent);
        // The guides do not depend on the GPU's result, so for a changed pose the prepass
        // runs beside the GPU turn. An unchanged pose has nothing to compute.
        let key = self.pass_guide_key(frame);
        let guides_stale =
            !self.guide_demand.guides_valid && self.applied_guide_key.as_ref() != Some(&key);
        let overlap = self.last_gpu_ok && guides_stale;
        #[cfg(feature = "render-bench")]
        let timer = PhaseTimer::start(
            if overlap {
                "path_gpu_radiance_and_parallel_guides_inclusive"
            } else {
                "path_gpu_radiance_inclusive"
            },
            overlap || self.observation.route == "hybrid",
        );
        // Kept beside the pass until it is accepted: a discarded pass is traced again, and the
        // retry reports only its own losses.
        let mut gpu_lost = FrameSolveReport::default();
        let Some((accepted, summary)) =
            self.gpu_turn(&scene, frame, out, (overlap, &key), cancel, &mut gpu_lost)
        else {
            return self.discard_panicked_pass();
        };
        #[cfg(all(feature = "render-bench", feature = "gpu"))]
        {
            self.pass_summary = summary;
        }
        #[cfg(not(all(feature = "render-bench", feature = "gpu")))]
        let _ = summary;
        #[cfg(feature = "render-bench")]
        {
            timer.finish(&mut self.observation);
            self.observation.adapter_label = self.gpu.adapter_label();
        }
        if accepted == GpuAccumulate::Cancelled || cancel.load(Ordering::Relaxed) {
            return GpuAccumulate::Cancelled;
        }
        self.last_gpu_ok = accepted == GpuAccumulate::Done;
        if self.last_gpu_ok {
            self.note_card_works();
            #[cfg(feature = "render-bench")]
            let timer = PhaseTimer::start(
                "path_guides_ensure_and_copy",
                self.observation.route == "hybrid",
            );
            let Some(copied) = guarded_pass(out, |out| {
                self.copy_guides(frame, &key, out, cancel)
            }) else {
                return self.discard_panicked_pass();
            };
            #[cfg(feature = "render-bench")]
            timer.finish(&mut self.observation);
            return if copied {
                self.solve_report.merge(gpu_lost);
                GpuAccumulate::Done
            } else {
                GpuAccumulate::Cancelled
            };
        }
        self.sync_device_loss();
        #[cfg(feature = "render-bench")]
        self.note_benchmark_gpu_decline();
        accepted
    }

    /// The state after [`guarded_pass`] discarded a panicked pass: the next frame recomputes
    /// its guides, and the caller's CPU retry starts from a zeroed buffer, as the pass did.
    fn discard_panicked_pass(&mut self) -> GpuAccumulate {
        tracing::error!("a GPU pass panicked; the partial pass is discarded");
        let reason = if self.card.retired {
            DECLINE_GPU_TURN_PANICKED
        } else {
            DECLINE_GUIDES_PANICKED
        };
        self.last_gpu_ok = false;
        self.invalidate_guide_cache();
        GpuAccumulate::Declined(reason)
    }

    /// Records for the graphics-status banner whether the device is lost. The backend
    /// recovers itself (cool-down, attempt budget) at the start of a later request, so this
    /// only reports: the frame that hit the loss, and every frame until recovery, runs on the CPU
    /// tracer. The log line is written once per loss, on the transition into the lost
    /// state, not on every declined frame.
    fn sync_device_loss(&mut self) {
        let reason = self.gpu.is_lost().then(|| {
            self.gpu
                .last_lost_reason()
                .unwrap_or_else(|| "unknown reason".to_owned())
        });
        if self.card.note_loss(reason.clone())
            && let Some(reason) = reason
        {
            tracing::warn!(%reason, "GPU renderer lost; rendering on the CPU tracer until it recovers");
        }
    }

    /// A GPU pass or preparation worked: a refused preparation thread and a loss that is over
    /// are not told any more.
    fn note_card_works(&mut self) {
        self.card.refused = None;
        self.sync_device_loss();
    }

    /// Copies the guide buffers for `frame`'s pose/geometry into `out` if they are not
    /// already the ones last applied -- see [`Self::applied_guide_key`]'s own doc
    /// comment. Split out of [`Self::try_accumulate_cancellable`] to keep it short.
    fn copy_guides(
        &mut self,
        frame: &BackendFrame<'_>,
        key: &crate::bridge::frame_cache::guide_pass::GuideKey,
        out: &mut FrameOutputs<'_>,
        cancel: &AtomicBool,
    ) -> bool {
        if self.guide_demand.guides_valid {
            // The buffers hold this view's guides already: nothing to read back.
            self.applied_guide_key = Some(key.clone());
            return !cancel.load(Ordering::Relaxed);
        }
        if self.applied_guide_key.as_ref() != Some(key) {
            let seam = self.seam;
            let Some(guides) = live_guides(|threads| {
                pass_checkpoint(seam, PassStage::GuideJoin);
                self.guides.ensure_geom_cancellable_threads(
                    key.clone(),
                    frame.stone(),
                    threads,
                    cancel,
                )
            }) else {
                return false;
            };
            out.depth.copy_from_slice(&guides.depth);
            out.normal.copy_from_slice(&guides.normal);
            out.facet_id.copy_from_slice(&guides.facet_id);
            self.applied_guide_key = Some(key.clone());
        }
        !cancel.load(Ordering::Relaxed)
    }

    /// The guide key of a GPU pass, built once and handed to every step of the pass (it
    /// hashes the whole stone).
    fn pass_guide_key(
        &self,
        frame: &BackendFrame<'_>,
    ) -> crate::bridge::frame_cache::guide_pass::GuideKey {
        #[cfg(test)]
        self.guide_key_builds
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self::guide_key(frame, self.guide_n_d(frame))
    }

    /// The guide-cache key for `frame`: pose, geometry and `n_d` (`0.0` = no signature).
    fn guide_key(
        frame: &BackendFrame<'_>,
        n_d: f32,
    ) -> crate::bridge::frame_cache::guide_pass::GuideKey {
        crate::bridge::frame_cache::guide_pass::GuideCache::key_for_camera(
            frame.width,
            frame.height,
            frame.camera,
            frame.stone(),
            n_d,
        )
    }

    /// Brings `sig` (the render loop's first-hit path-signature buffer, `width * height`
    /// long) in line with `frame`'s pose, geometry and material, for CPU and GPU frames
    /// alike: both take the signature from the same [`GuideCache`] the GPU copy above
    /// uses, so a GPU frame has already paid for it. Does nothing while the key is
    /// unchanged.
    ///
    /// With `compute == false` (denoiser off, or the camera moving, when a prepass per
    /// pose would cost more than the filter gains) the buffer is zeroed instead, which
    /// the denoiser treats as one constant region, i.e. no signature term.
    pub(super) fn sync_path_sig(
        &mut self,
        frame: &BackendFrame<'_>,
        sig: &mut Vec<u32>,
        compute: bool,
        cancel: &AtomicBool,
    ) -> bool {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let pixels = frame.width as usize * frame.height as usize;
        if !compute {
            if self.path_sig_key.take().is_some() || sig.len() != pixels {
                sig.clear();
                sig.resize(pixels, 0);
            }
            return true;
        }
        let n_d = frame.material.dispersion.n_d();
        let key = Self::guide_key(frame, n_d);
        if self.path_sig_key.as_ref() == Some(&key) && sig.len() == pixels {
            return true;
        }
        let Some(guides) = live_guides(|threads| {
            self.guides
                .ensure_geom_cancellable_threads(key.clone(), frame.stone(), threads, cancel)
        }) else {
            return false;
        };
        sig.clear();
        sig.extend_from_slice(&guides.path_sig);
        self.path_sig_key = Some(key);
        !cancel.load(Ordering::Relaxed)
    }
}

/// Runs `run` on `out`; a panic inside it zeroes the pass buffer, as the pass got it, and
/// returns `None`, so a retry on another backend counts each sample once. The buffer is the
/// pass's own (`PassBudget::begin`); the committed accumulation is not in it.
fn guarded_pass<R>(
    out: &mut FrameOutputs<'_>,
    run: impl FnOnce(&mut FrameOutputs<'_>) -> R,
) -> Option<R> {
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut *out)));
    if ran.is_err() {
        out.accum.fill(Vec3::ZERO);
    }
    ran.ok()
}

/// Runs the GPU half of a pass; a panic in it sets `panicked` (so the caller retires the GPU)
/// and unwinds on to the guarded pass. A panic of the guide thread beside it never passes here.
fn tracked_gpu_turn<R>(panicked: &mut bool, run: impl FnOnce() -> R) -> R {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(value) => value,
        Err(payload) => {
            *panicked = true;
            std::panic::resume_unwind(payload)
        }
    }
}

/// Guide prepasses share the tracing partition, including the hybrid GPU helper: `work` is
/// given the partition's thread count and runs under the leases.
fn live_guides<T>(work: impl FnOnce(usize) -> T) -> T {
    use pleochroma::renderer::tonemap::live_cpu_budget;
    let _lease = live_cpu_budget::single_core_lease();
    let _trace_lease = live_cpu_budget::trace_lease();
    work(live_cpu_budget::partition().0)
}

#[cfg(test)]
mod concave_routing_tests;
#[cfg(all(test, feature = "gpu"))]
mod lost_light_tests;
#[cfg(test)]
mod status_tests;
#[cfg(all(test, feature = "gpu"))]
mod test_seams;
#[cfg(test)]
mod transaction_tests;

#[cfg(all(test, feature = "gpu"))]
mod gpu_hardware_tests;
