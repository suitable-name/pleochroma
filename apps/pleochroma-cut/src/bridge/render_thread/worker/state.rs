//! The state of the live render thread, grouped by what changes together.
//!
//! [`LiveLoop`] owns five groups: the scene caches ([`SceneCaches`]), the accumulation
//! buffers ([`Progressive`]), the tracing engines ([`Tracer`]), the UI reports ([`Reports`]) and the
//! few loop-level values. The groups are separate fields so one step can borrow several of
//! them at once.

#[cfg(any(test, feature = "adaptive-sampling"))]
use super::super::adaptive_view::AdaptiveView;
use super::{
    super::{
        RenderContext,
        display_thread::DisplayHandle,
        engine,
        gpu_backend::{HybridPacing, ViewportGpu},
        interactive::PassBudget,
        local_preview::{DragGesture, PreviewState},
        metrics_worker::MetricsWorker,
        posed_stone,
        reshade_view::ReshadeView,
        trace_state::TraceStamp,
        tray_shadow_worker,
        viewport_cache::ViewportCache,
    },
    retreat::Retreat,
    ui::ViewportUi,
};
use crate::bridge::frame_cache::{girdle_finish::GirdleFinishCache, stone_width::StoneWidthCache};
use glam::Vec3;
#[cfg(test)]
use pleochroma::optics::raytracer::{FacetFinish, surface::FacetSurface};
use pleochroma::optics::{
    materials::GemMaterial,
    raytracer::{
        FrameSolveReport,
        environment::{TrayMirror, tray_shadow::TrayShadowKey},
    },
};
use std::{
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Instant,
};

/// The adaptive view of a shipped build without the `adaptive-sampling` feature (test builds
/// compile the real one): it never engages, so the
/// viewport accumulates as usual whatever the saved "Adaptive Sampling in the Viewport" switch
/// says.
#[cfg(not(any(test, feature = "adaptive-sampling")))]
pub(super) struct AdaptiveView {
    /// The run the real view would hold. [`std::convert::Infallible`] has no value, so this
    /// is always `None`: no run is ever engaged, and each answer below is read from it.
    run: Option<std::convert::Infallible>,
}

#[cfg(not(any(test, feature = "adaptive-sampling")))]
impl AdaptiveView {
    /// The view with no run, the only one there is.
    const fn new() -> Self {
        Self { run: None }
    }

    /// No run is ever engaged, so no pass lost light.
    pub(super) const fn has_solve_failures(&self) -> bool {
        self.run.is_some()
    }

    /// No run is ever engaged, so none has finished.
    pub(super) const fn is_finished(&self) -> bool {
        self.run.is_some()
    }

    /// No run is ever engaged, so it has shown no samples.
    pub(super) fn samples_shown(&self) -> u32 {
        self.run.map_or(0, |never| match never {})
    }

    /// No run is ever engaged, so its picture holds no samples.
    pub(super) fn picture_samples(&self) -> u32 {
        self.run.map_or(0, |never| match never {})
    }

    /// No run is ever engaged, so there is no picture to write.
    pub(super) fn write_sum(&self, out: &mut Vec<Vec3>) {
        match self.run {
            Some(never) => match never {},
            None => out.clear(),
        }
    }
}

/// The Tray Reflection resolved for one scene generation: the glossy plane under the stone, or
/// the reason the requested reflection is not available.
pub(super) struct TrayMirrorPlan {
    /// The scene generation the plane was resolved for.
    pub(super) generation: u64,
    /// The plane and its head-on reflectance; `None` when the reflection is off or declined.
    pub(super) mirror: Option<TrayMirror>,
    /// The note that says why a requested reflection is not available.
    pub(super) refusal: Option<&'static str>,
}

/// What the loop keeps per scene: the geometry-keyed caches, the posed stone,
/// and the Stone Shadow and Tray Reflection plans.
pub(super) struct SceneCaches {
    /// Recomputed only when the active design's geometry actually changes.
    pub(super) stone_width_cache: StoneWidthCache,
    /// The finish list of the frosted girdle and the authored frosted planes.
    pub(super) girdle_cache: GirdleFinishCache,
    /// The Stone Shadow's pause around a pose drag.
    pub(super) pose_hold: posed_stone::PoseDragHold,
    /// The posed stone of the traced frame (turned once per scene generation).
    pub(super) traced_pose: posed_stone::PosedFrameCache,
    /// The background builder of the Stone Shadow's map.
    pub(super) shadow_worker: tray_shadow_worker::TrayShadowWorker,
    /// The key of the map the last frame was lit with, to see a new one arrive.
    pub(super) last_shadow_key: Option<TrayShadowKey>,
    /// The shadow request of the scene generation it was built for (`None` inside: no shadow
    /// wanted), so the idle loop does not re-resolve the material or re-hash keys.
    pub(super) shadow_plan: Option<(u64, Option<tray_shadow_worker::Planned>)>,
    /// The Tray Reflection's plane of the scene generation it was resolved for. The plane is a
    /// few vertex reads, so it is computed on the render thread, once per scene generation.
    pub(super) mirror_plan: Option<TrayMirrorPlan>,
    /// The resolved frame material with the material generation it was resolved for: an
    /// unchanged stone and material resolve it once, not on every pass.
    pub(super) material_memo: Option<(u64, Arc<GemMaterial>)>,
    /// How many times the frame material was resolved (a test seam, per instance).
    #[cfg(test)]
    pub(super) material_resolves: usize,
}

/// The progressive accumulation: the running sum, the first-hit guides of the denoiser, and
/// when the picture was last published.
pub(super) struct Progressive {
    /// The raw running radiance sum, owned outright by this thread.
    pub(super) accum_buffer: Vec<Vec3>,
    /// First-hit depth guide, reused across progressive passes.
    pub(super) first_hit_depth: Vec<f32>,
    /// First-hit normal guide.
    pub(super) first_hit_normal: Vec<Vec3>,
    /// First-hit facet id guide.
    pub(super) first_hit_facet_id: Vec<i32>,
    /// Denoiser path signatures, copied from the guide cache.
    pub(super) first_hit_path_sig: Vec<u32>,
    /// How many samples `accum_buffer` holds.
    pub(super) accum_samples: u32,
    /// The width the buffers were last sized for.
    pub(super) last_width: u32,
    /// The height the buffers were last sized for.
    pub(super) last_height: u32,
    /// The last remote contribution sent to the display thread.
    pub(super) last_displayed_remote_samples: u32,
    /// Whether the picture has to be published even without a new pass.
    pub(super) publication_pending: bool,
    /// When the last display cycle was sent; `None` forces a display at the next chance.
    pub(super) last_cycle_at: Option<Instant>,
    /// How many samples one pass may take.
    pub(super) pass_budget: PassBudget,
    /// What the passes in `accum_buffer` lost to failed field solves; the note line says so
    /// while it is not clean.
    pub(super) solve_report: FrameSolveReport,
}

/// The surface input [`LiveLoop::trace`] handed to one claimed pass (a test record).
#[cfg(test)]
pub(super) struct PassRecord {
    /// The requested surface words of the engine's frame.
    pub(super) frame_words: Vec<FacetSurface>,
    /// The requested surface words of the view the instant lighting reads.
    pub(super) view_words: Vec<FacetSurface>,
    /// The surface scene of the engine's frame.
    pub(super) surface_words: Vec<FacetSurface>,
    /// The finish list the Ray-Traced engine derives from the frame.
    pub(super) finishes: Vec<FacetFinish>,
    /// The sky axis of the lighting in the engine's frame.
    pub(super) sky_axis: Vec3,
    /// The sky axis of the lighting in the view the instant lighting reads.
    pub(super) view_sky_axis: Vec3,
    /// Whether the pass was re-lit from the stored light paths.
    pub(super) relit: bool,
}

/// The engines that trace and the opt-in accelerators of a still view.
pub(super) struct Tracer {
    /// Acquired once; material pipelines are compiled lazily and cached.
    pub(super) gpu_backend: ViewportGpu,
    /// The CPU and GPU split of a hybrid pass.
    pub(super) hybrid_pacing: HybridPacing,
    /// The Ray-Traced engine's prepared scene.
    pub(super) engine_cache: engine::EngineAccumulator,
    /// The opt-in adaptive sampling of a still view; idle while the preference is off.
    pub(super) adaptive_view: AdaptiveView,
    /// The opt-in path cache of a still view (memory only); idle while the preference is off.
    pub(super) viewport_cache: ViewportCache,
    /// The opt-in stored light paths of a still Ray-Traced view: a lighting-only change
    /// re-lights them at once; idle while the preference is off.
    pub(super) reshade_view: ReshadeView,
    /// How the loop backs off after a pass that cannot run.
    pub(super) retreat: Retreat,
    /// Where a re-lit or cached pass is built before it lands in the sum.
    pub(super) stage: Vec<Vec3>,
    /// The render configuration, read for the scene generation a pass lands under.
    pub(super) ctx: Arc<Mutex<RenderContext>>,
    /// What each claimed pass was handed (a test record, per instance).
    #[cfg(test)]
    pub(super) passes: Vec<PassRecord>,
}

/// What the loop has told the UI, so an unchanged value costs one comparison and no write.
pub(super) struct Reports {
    /// The UI callbacks.
    pub(super) ui: Rc<dyn ViewportUi>,
    /// The metrics run independently of interactive tracing.
    pub(super) metrics_worker: MetricsWorker,
    /// Publish each metrics version once, including while idle.
    pub(super) pushed_metrics_version: u64,
    /// The last GPU status message pushed to the UI.
    pub(super) last_gpu_status: Option<String>,
    /// `None` ensures the initial refusal status is published once.
    pub(super) last_trace_refusal: Option<String>,
    /// The non-blocking trace note last pushed; same convention as `last_trace_refusal`.
    pub(super) last_trace_note: Option<String>,
    /// The scene generation and engine `approx_note` was computed for.
    pub(super) approx_key: Option<(u64, bool)>,
    /// What the Ray-Traced engine leaves out of the requested scene (`None`: nothing, or the
    /// Path-Traced engine).
    pub(super) approx_note: Option<String>,
    /// The window shows, or is about to show, a trace that has not ended. A converged picture
    /// ends it when its receipt says `Shown`.
    pub(super) trace_running: bool,
    /// The newest display cycle that has not answered yet.
    pub(super) sent: Option<SentCycle>,
    /// The stamp of the newest announcement.
    pub(super) announced: TraceStamp,
    /// How many display cycles in a row lost their picture.
    pub(super) display_failures: u32,
}

/// A display cycle handed to the display thread.
#[derive(Clone, Copy, Debug)]
pub(super) struct SentCycle {
    /// The stamp of its picture.
    pub(super) stamp: TraceStamp,
    /// Whether it carries the finished picture.
    pub(super) converged: bool,
}

/// What a test runs inside an iteration.
#[cfg(test)]
type IterationProbe = Rc<dyn Fn(&super::super::context::FrameInputs)>;

/// The live render loop's whole state; one [`Self::step_once`] is one iteration.
pub(super) struct LiveLoop {
    /// The render configuration the GUI writes into.
    pub(super) ctx: Arc<Mutex<RenderContext>>,
    /// The per-scene caches and plans.
    pub(super) scene: SceneCaches,
    /// The accumulation buffers.
    pub(super) accum: Progressive,
    /// The engines.
    pub(super) tracer: Tracer,
    /// What was pushed to the UI.
    pub(super) reports: Reports,
    /// The bootstrap and final phases of the scene.
    pub(super) preview: PreviewState,
    /// Whether a held camera button has moved the scene.
    pub(super) drag_gesture: DragGesture,
    /// Denoise, tone-map and push run on a dedicated thread behind this handle.
    pub(super) display: DisplayHandle,
    /// Single choke point for releasing stale remote-image ownership -- see
    /// `resolve_remote_ownership`. `false` matches `RenderContext::remote.active`'s
    /// `Default`, so the first iteration never misfires as a release.
    pub(super) prev_remote_active: bool,
    /// The epoch `prev_remote_active` was true for: a `dirty` that
    /// arrives with a different epoch is that epoch's own hand-off, not a foreign scene change.
    /// Weak, so an address is never reused while this is held.
    pub(super) prev_remote_epoch: Option<std::sync::Weak<crate::bridge::sample_cursor::LiveEpoch>>,
    /// The cancel token of the iteration that runs; every committed edit replaces it.
    pub(super) in_hand: Option<Arc<AtomicBool>>,
    /// The token of the input that panicked: the loop waits until another one arrives.
    pub(super) halted: Option<Arc<AtomicBool>>,
    /// A test's way to panic inside an iteration.
    #[cfg(test)]
    pub(super) probe: Option<IterationProbe>,
    /// How many iterations were held to the frame pace.
    #[cfg(test)]
    pub(super) paced: u32,
}

impl LiveLoop {
    /// The state of a fresh loop. `spawn_display` starts the display thread; it runs last, after
    /// the GPU and the workers, as the loop always started them.
    pub(super) fn new(
        ctx: Arc<Mutex<RenderContext>>,
        ui: Rc<dyn ViewportUi>,
        spawn_display: impl FnOnce() -> DisplayHandle,
    ) -> Self {
        let accum = Progressive {
            accum_buffer: Vec::new(),
            first_hit_depth: Vec::new(),
            first_hit_normal: Vec::new(),
            first_hit_facet_id: Vec::new(),
            first_hit_path_sig: Vec::new(),
            accum_samples: 0,
            last_width: 0,
            last_height: 0,
            last_displayed_remote_samples: 0,
            publication_pending: true,
            last_cycle_at: None,
            pass_budget: PassBudget::default(),
            solve_report: FrameSolveReport::default(),
        };
        // The workers wake a parked loop when a result is ready.
        let (wake, view_closed) = {
            let context = RenderContext::lock_for_loop(&ctx);
            (Arc::clone(&context.wake), Arc::clone(&context.view_closed))
        };
        let metrics_worker = MetricsWorker::for_view(Arc::clone(&wake), view_closed);
        let shadow_worker = tray_shadow_worker::TrayShadowWorker::spawn(Arc::clone(&wake));
        let gpu_backend = ViewportGpu::acquire(Arc::clone(&wake));
        let tracer = Tracer {
            gpu_backend,
            hybrid_pacing: HybridPacing::new(),
            engine_cache: engine::EngineAccumulator::default(),
            #[cfg(any(test, feature = "adaptive-sampling"))]
            adaptive_view: AdaptiveView::default(),
            #[cfg(not(any(test, feature = "adaptive-sampling")))]
            adaptive_view: AdaptiveView::new(),
            viewport_cache: ViewportCache::default(),
            reshade_view: ReshadeView::default(),
            retreat: Retreat::new(wake),
            stage: Vec::new(),
            ctx: Arc::clone(&ctx),
            #[cfg(test)]
            passes: Vec::new(),
        };
        let scene = SceneCaches {
            stone_width_cache: StoneWidthCache::new(),
            girdle_cache: GirdleFinishCache::new(),
            pose_hold: posed_stone::PoseDragHold::default(),
            traced_pose: posed_stone::PosedFrameCache::default(),
            shadow_worker,
            last_shadow_key: None,
            shadow_plan: None,
            mirror_plan: None,
            material_memo: None,
            #[cfg(test)]
            material_resolves: 0,
        };
        let reports = Reports {
            ui,
            metrics_worker,
            pushed_metrics_version: 0,
            last_gpu_status: None,
            last_trace_refusal: None,
            last_trace_note: None,
            approx_key: None,
            approx_note: None,
            trace_running: false,
            sent: None,
            announced: TraceStamp::NONE,
            display_failures: 0,
        };
        let display = spawn_display();
        Self {
            ctx,
            scene,
            accum,
            tracer,
            reports,
            preview: PreviewState::default(),
            drag_gesture: DragGesture::default(),
            display,
            prev_remote_active: false,
            prev_remote_epoch: None,
            in_hand: None,
            halted: None,
            #[cfg(test)]
            probe: None,
            #[cfg(test)]
            paced: 0,
        }
    }
}
