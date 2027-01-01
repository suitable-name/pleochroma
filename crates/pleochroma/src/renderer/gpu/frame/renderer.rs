//! [`GpuFrameRenderer`] itself: the struct definition plus construction and
//! capacity-management methods (`new`, `set_pipeline_kind`, the `ensure_*` buffer-growth
//! methods, and `abandon_in_flight`). The per-frame accumulate loop and per-chunk
//! dispatch live in sibling modules ([`super::accumulate`]/[`super::dispatch`]) since
//! both need `&mut self`/`&self` access to the fields defined here.

use std::{collections::HashMap, sync::OnceLock};

use wgpu::BufferUsages;

use crate::renderer::gpu::{
    GpuContext, MEGAKERNEL_STORAGE_BUFFERS, WAVEFRONT_BOUNCE_TOTAL_BUFFERS,
    WAVEFRONT_STORAGE_BUFFERS,
};

#[cfg(not(target_arch = "wasm32"))]
use super::bind_groups::WavefrontPipelines;
#[cfg(not(target_arch = "wasm32"))]
use super::tables_buffer::OpticsTablesGpu;
use super::{
    CHUNK_BUDGET_BYTES, GpuFrameError, GpuPipelineKind, REDUCE_SHADER_SRC,
    kernel_patch::KernelPatch,
    live::LiveState,
    readback::{GpuReduceParams, PixelXyzOutput, StagingSlot, staging_needs_growth},
    scene_buffers::{FrameSceneBuffers, TransportOutputs},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::buffers::{studio_model, transport_env_mode};
use crate::{
    optics::raytracer::{Estimator, FrameSolveReport},
    renderer::{buffers::GpuSurfaceScene, gpu::compute},
};

/// The estimator a frame asks for, in order of precedence: the request's own (`asked`), this
/// renderer's own choice (`own`), the process default (`process`).
///
/// Only the megakernel family implements exit collection, so the legacy bounce wavefront
/// (`kind`) always resolves to [`Estimator::Branching`]; a frame that would collect there
/// (asked, own or process) is declined by the turn preparation instead (see
/// `collect_applies`). Whether the
/// resolved estimator is honoured is decided per dispatch by
/// `GpuTransportParams::with_estimator`.
pub const fn resolve_estimator(
    asked: Option<Estimator>,
    own: Option<Estimator>,
    process: Estimator,
    kind: GpuPipelineKind,
) -> Estimator {
    if matches!(kind, GpuPipelineKind::Wavefront) {
        return Estimator::Branching;
    }
    match (asked, own) {
        (Some(estimator), _) | (None, Some(estimator)) => estimator,
        (None, None) => process,
    }
}

/// Whether exit collection applies to a frame with these properties, by the rule
/// `GpuTransportParams::with_estimator` and the CPU tracer share: over an ideal surface, without
/// a light-sampling technique (neither an HDR map nor the Daylight + Sun rig), for a convex stone
/// (`tool_count` zero) and without a Tray Reflection (`tray_mirror`).
///
/// Native only: the web build runs the megakernel and the turn preparation that asks is native.
#[cfg(not(target_arch = "wasm32"))]
pub const fn collect_applies(
    env_mode: u32,
    studio_model: u32,
    ideal_surface: bool,
    tool_count: usize,
    tray_mirror: bool,
) -> bool {
    let no_light_sampling = env_mode != transport_env_mode::HDR_MAP
        && !(env_mode == transport_env_mode::STUDIO_RIG
            && studio_model == studio_model::DAYLIGHT_SUN);
    ideal_surface && no_light_sampling && tool_count == 0 && !tray_mirror
}

/// The chunk ring depth every renderer starts with, and the shallowest [`GpuFrameRenderer::set_ring`]
/// accepts.
pub(super) const DEFAULT_RING: usize = 2;

/// The deepest chunk ring [`GpuFrameRenderer::set_ring`] accepts.
pub(super) const MAX_RING: usize = 4;

/// A per-slot vector of `count` empty slots (`Option` of a non-`Clone` buffer type, so no `vec![None; n]`).
pub(super) fn empty_slots<T>(count: usize) -> Vec<Option<T>> {
    std::iter::repeat_with(|| None).take(count).collect()
}

/// Whether the most recently prepared turn used the optics lookup tables.
///
/// Native only: the web build prepares no turn through `prepare_tables`.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TablesUse {
    /// The class carries no tables (or no turn was prepared yet).
    Unused,
    /// The turn compiled and bound the tables.
    InUse,
}

/// A GPU-backed renderer for arbitrary scenes, owning its device and pipeline across
/// frames.
///
/// Construct once and keep it: [`GpuFrameRenderer::new`] acquires an adapter and
/// compiles the small reduction kernel; the megakernel for a material class compiles on
/// that class's first frame. Both take long enough to be worth doing off the frame loop.
pub struct GpuFrameRenderer {
    /// The GENERIC (`MATERIAL_CLASS = 0`) pipeline, compiled on first request through
    /// [`Self::pipeline_for_class`](super::specialisation): only the self-tests and the
    /// equivalence checks ask for it, because `classify_material` never returns GENERIC
    /// for a real material, so a production session never pays its compile. A `OnceLock`
    /// because the dispatch paths that request it hold only `&self`. See the parent
    /// module's doc comment's "Material-class kernel specialisation" section.
    pub(super) pipeline_generic: OnceLock<wgpu::ComputePipeline>,
    /// The specialised pipelines by class value (class plus the feature bits, see
    /// `material_class`), built LAZILY (see
    /// [`Self::ensure_specialized_pipeline`](super::specialisation)) on first use of that
    /// value, so a session that only renders one class never pays the others' compile cost.
    pub(super) pipelines_specialised: HashMap<u32, wgpu::ComputePipeline>,
    /// `reduce_xyz_main`'s pipeline (see `reduce_xyz.wgsl`'s header comment) -- built
    /// eagerly in [`Self::new`]/`Self::new_async`, since every production dispatch
    /// (`dispatch_chunk` and wasm32's `accumulate_async`) uses it unconditionally and it
    /// is small.
    pub(super) reduce_pipeline: wgpu::ComputePipeline,
    pub(super) adapter_label: String,
    /// The chunk ring depth R (2 to 4, see [`Self::set_ring`]): how many output slots every
    /// per-slot vector below holds. Two unless a streaming caller raised it between pictures.
    pub(super) ring: usize,
    /// R chunk-output buffer sets, indexed by `chunk_index % ring` so one chunk's dispatch
    /// can be queued into another slot while an earlier chunk's readback is still in
    /// flight -- see the parent module's doc comment's "Overlapped chunk pipeline"
    /// section.
    pub(super) outputs: Vec<Option<TransportOutputs>>,
    /// R [`PixelXyzOutput`]s, indexed in lockstep with `outputs` --
    /// `reduce_xyz_main`'s destination, and what `Self::dispatch_chunk`'s readback copy
    /// reads from instead of `outputs[..].xyz()` directly (see `Self::dispatch_chunk`'s
    /// "Why a second dispatch" doc comment).
    pub(super) pixel_outputs: Vec<Option<PixelXyzOutput>>,
    /// R persistent staging buffers, indexed by chunk index in lockstep with
    /// `outputs` -- reused across every chunk of every frame and grown (never shrunk)
    /// only when [`Self::ensure_staging_capacity`] finds one too small. See the parent
    /// module's doc comment's "Per-frame uploads, persistent staging" section.
    pub(super) staging: Vec<Option<StagingSlot>>,
    /// R persistent per-output-slot `GpuTransportParams` uniform buffers, written via
    /// `queue.write_buffer` immediately before that slot's dispatch rather than recreated
    /// every chunk (see `Self::dispatch_chunk`). Safe to overwrite a
    /// slot's buffer R chunks later because `wgpu` executes queue operations in
    /// submission order: the write is submitted strictly after the earlier chunk that
    /// read the same slot, matching `outputs`/`staging`'s own ring depth.
    pub(super) params_buffers: Vec<Option<wgpu::Buffer>>,
    /// R persistent per-output-slot [`GpuReduceParams`] uniform buffers for
    /// `reduce_xyz_main`, mirroring `params_buffers`' same write-before-dispatch,
    /// ring-deep-safe reuse policy.
    pub(super) reduce_params_buffers: Vec<Option<wgpu::Buffer>>,
    /// The four scene-input buffers, persistent across every `accumulate` call (not just
    /// within one) -- see [`FrameSceneBuffers::ensure`]. `None` only before this
    /// renderer's very first `accumulate` call.
    pub(super) scene_buffers: Option<FrameSceneBuffers>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) stream_source: Option<std::sync::Arc<()>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) picture_device: std::sync::Arc<()>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) stream_pipeline_revision: u64,
    /// Reusable scratch buffers for `Self::drain_pending_chunk`'s per-chunk GPU-reduced
    /// XYZ readback, one per ring slot -- avoids a fresh `Vec` allocation every chunk (see
    /// `compute::finish_map_read_into`). Safe to reuse across chunks: the overlapped
    /// pipeline's pending queue is at most R-1 chunks deep (see the parent module's doc
    /// comment's "Overlapped chunk pipeline" section), and a drain only touches the scratch
    /// of its own chunk's slot, which no other queued chunk shares.
    pub(super) xyz_scratch: Vec<Vec<f32>>,
    /// What the frames summed since the last [`Self::take_solve_report`] lost to crystal
    /// boundary solves.
    pub(super) lost: FrameSolveReport,
    /// The line a test replaces in the transport kernels; empty outside tests.
    pub(super) kernel_patch: KernelPatch,
    pub(super) chunk_budget_bytes: usize,
    /// Running exponential moving average of nanoseconds-per-(pixel,sample)-tuple,
    /// measured in `Self::drain_pending_chunk` from the later of the chunk's submission and the
    /// previous chunk's read-back to its own read-back -- `None` until the first chunk has drained.
    /// `Self::next_chunk_pixels` sizes every later chunk toward `TARGET_CHUNK_MS`
    /// from this estimate.
    pub(super) ns_per_tuple_ema: Option<f64>,
    /// Hash of geometry, resolution, encoded material/surfaces, lighting, bounce
    /// limit and pipeline kind. A changed cost identity discards the old estimate.
    pub(super) last_scene_key: Option<u64>,
    /// Tuple count of the most recently completed chunk, used to bound growth.
    pub(super) measured_chunk_tuples: Option<usize>,
    /// Which identity `Self::last_scene_key` is made of -- see `super::workload::TimingKeyMode`.
    /// Fine unless [`Self::set_timing_mode`] chose otherwise.
    pub(super) timing_mode: super::workload::TimingKeyMode,
    /// The fine identity of the picture whose chunks the current timing belongs to. Under the
    /// coarse key it tells a new picture of the same cost class from a later turn of the same one.
    pub(super) timing_owner: Option<u64>,
    /// `true` while the current timing was taken over from another picture and its own first
    /// chunk has not been measured yet: the estimate then predicts half a chunk (the cold seed).
    pub(super) timing_inherited: bool,
    /// The chunk timings of the scenes this renderer served just before the current one, most
    /// recent last, so scenes that take turns keep their own estimates (see
    /// [`Self::note_workload`]). Native only: the web build keeps no per-scene memory.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) timing_memory: Vec<super::workload::TimingMemory>,
    /// Books the busy time of each drained frame chunk. The next chunk was queued behind the
    /// last one, so its GPU work cannot have started before that one's read-back: its busy time
    /// runs from the later of its own submission and that read-back (see
    /// `super::readback::DrainClock`), which keeps the previous chunk's run out of the estimate.
    /// Native only: the web build drains no chunk through it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) drain_clock: super::readback::DrainClock,
    /// Marks a chunk wait that outran the first bound, which the next timing booked answers by
    /// forgetting the estimate; every blocking chunk wait goes through
    /// `super::readback::wait_slow_chunk` with it. Native only: the web build never blocks.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) slow_chunk: super::readback::SlowChunk,
    /// Which kernel `Self::dispatch_chunk` dispatches through --
    /// see [`GpuPipelineKind`]'s own doc comment. `Default::default()` (`Megakernel`)
    /// until [`Self::set_pipeline_kind`] is called.
    pub(super) pipeline_kind: GpuPipelineKind,
    /// Legacy wavefront pipelines, built lazily per complete material/feature key.
    /// Preparing a scene supplies the same overrides as the megakernel and event wavefront.
    /// Native only: the web build runs no legacy wavefront.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) wavefront_pipelines: HashMap<u32, WavefrontPipelines>,
    /// Set once, permanently, by [`Self::abandon_in_flight`] -- never cleared.
    /// A `true` here means a previous chunk readback failed (or a previous turn
    /// unwound, see `Self::turn_in_progress`) and this renderer's staging slots were
    /// dropped rather than `unmap()`d, so any state a resumed dispatch would depend on
    /// (persistent buffers, the chunk-timing EMA) is no longer trustworthy. Checked at
    /// the very top of `Self::accumulate_turn`, before touching anything else, so a
    /// poisoned renderer declines every later call instead of ever dispatching into it
    /// again -- mirrors `GpuFrameError::DeviceLost`'s "stop using this renderer" contract:
    /// `GpuBackend` suspends GPU rendering and, after its recovery cool-down, replaces the
    /// renderer with a freshly acquired one.
    pub(super) poisoned: bool,
    /// `true` for exactly the duration of one `Self::accumulate_turn` call
    /// -- set at entry, cleared just before that call returns. Exists to catch a panic
    /// that unwinds OUT of `accumulate_turn` (a wgpu validation panic this module did
    /// not manage to intercept via `GpuContext::failure`, or any other
    /// unexpected panic mid-chunk): the unwind skips the "clear" step, so the NEXT call
    /// into `accumulate_turn` finds this still `true`, knows the previous call never
    /// finished, and poisons the renderer via [`Self::abandon_in_flight`] before doing
    /// anything else -- a `catch_unwind`-free way to detect "the last turn didn't
    /// complete" without needing `std::panic::catch_unwind` (which this crate avoids: it
    /// would need `UnwindSafe` bounds on every `wgpu` type this module touches).
    pub(super) turn_in_progress: bool,
    /// The surface finish (facet surfaces, faceting machine, abraded edge) every later frame
    /// is traced with; ideal until [`Self::set_surface_scene`].
    pub(super) surface: GpuSurfaceScene,
    /// The pipelines and buffers of adaptive (live-tile) passes -- see `super::live`. Empty
    /// (nothing allocated, nothing compiled) until the first such pass, so a session that
    /// never asks for adaptive sampling is untouched by it.
    pub(super) live: LiveState,
    /// The optics lookup table buffer of the material being rendered -- empty (nothing built)
    /// until a class with `material_class::OPTICS_TABLES` is prepared, see `super::tables_buffer`.
    /// Native only: the web build binds no table buffer through it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) optics_tables: OpticsTablesGpu,
    /// Whether the most recently prepared turn used the optics lookup tables. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) tables_in_use: TablesUse,
    /// Cached tray buffer of the scene (the shadow map and the mirror words), empty until a turn
    /// with a Stone Shadow or a Tray Reflection. Native only: the web build binds no tray buffer
    /// through it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) tray_shadow: super::tray_shadow_buffer::TrayShadowGpu,
    /// The estimator of every later frame; `None` follows the process default
    /// (`optics::raytracer::default_estimator`). See [`Self::set_estimator`].
    pub(super) estimator: Option<Estimator>,
    /// The staged megakernel's pipelines and buffers -- see `super::staged`. Empty until a chunk
    /// runs with stage ends: the default ends (except in the browser, on Android and on Apple
    /// systems), `PLEOCHROMA_STAGED` or [`Self::set_stage_ends`]. Native only: the browser runs
    /// the single megakernel.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) staged: super::staged::StagedState,
    /// The sorted wavefront's switch, pipelines and buffers -- see `super::sorted`. Empty until a
    /// chunk runs sorted (`PLEOCHROMA_SORTED` or [`Self::set_sorted`]).
    pub(super) sorted: super::sorted::SortedState,
    /// The engines that ran out of device memory while growing their buffers, which this renderer
    /// no longer uses -- see `super::failure::EngineMemory`. A re-acquired device is a new
    /// renderer and starts clean. Native only: the web build runs neither engine.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) engine_memory: super::failure::EngineMemory,
    /// The timing counters of the request whose turn this renderer runs; `None` between turns
    /// and while timing is off. See [`crate::renderer::gpu::timing::PassTiming`].
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) pass_timing: Option<crate::renderer::gpu::timing::PassTiming>,
    /// How many chunks `Self::dispatch_chunk` has dispatched on this renderer, for the
    /// equivalence checks that must observe the chunking they force.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(super) chunks_dispatched: std::sync::atomic::AtomicUsize,
    /// Whether a frame of the browser path is open: a frame that begins while this is still set
    /// found one whose future was dropped, and repairs its staging slots.
    #[cfg(target_arch = "wasm32")]
    pub(super) async_frame: super::open_frame::OpenFrame,
    /// Test seam: the chunk index of the next turn chunk after whose engine preparation an
    /// out-of-memory error is recorded on the context, as the device's uncaptured-error
    /// handler records it. Taken when it fires.
    #[cfg(test)]
    pub(super) test_oom_at_chunk: Option<usize>,
    /// Test seam of the legacy wavefront: which round loop runs, and the host waits it made.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) wavefront_seam: super::dispatch_wavefront::WavefrontSeam,
    /// Test seam: the next specialised pipeline built is followed by one invalid device call, so
    /// the preparation it belongs to ends in a validation error; `Some` is taken once.
    #[cfg(test)]
    pub(super) test_invalid_call_in_preparation: Option<()>,
    /// Test seam: the fault of an early exit of the next chunk (`super::failure::ExitFault`).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) test_exit_fault: super::failure::ExitFault,
    /// The device. Declared last on purpose: fields drop in declaration order, so every
    /// pipeline and buffer above is gone when the context's last clone tears the device down
    /// inside its lifecycle turn (`gpu::lifecycle`).
    pub(super) ctx: GpuContext,
}

impl GpuFrameRenderer {
    /// The device this renderer runs on, for kernels that share the renderer's device, queue
    /// and lost-device handling.
    #[must_use]
    pub const fn context(&self) -> &GpuContext {
        &self.ctx
    }

    /// Acquires a GPU device and compiles `reduce_xyz_main`; `transport_main` compiles
    /// lazily per material class (see [`Self::pipeline_generic`]'s field doc comment).
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::Acquire`] if this machine has no usable adapter or device --
    /// an expected outcome, not a bug; the caller should fall back to the CPU tracer.
    pub fn new() -> Result<Self, GpuFrameError> {
        let ctx = GpuContext::acquire().map_err(GpuFrameError::Acquire)?;
        Self::with_context(ctx)
    }

    /// Builds a renderer on the already acquired device `ctx` (a clone of it: the renderer and
    /// its caller share the one device) and compiles `reduce_xyz_main`.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::DeviceLimits`] if the device binds too few storage buffers for the
    /// megakernel.
    pub fn with_context(ctx: GpuContext) -> Result<Self, GpuFrameError> {
        let available = ctx.device.limits().max_storage_buffers_per_shader_stage;
        if available < MEGAKERNEL_STORAGE_BUFFERS {
            return Err(GpuFrameError::DeviceLimits {
                needed: MEGAKERNEL_STORAGE_BUFFERS,
                available,
            });
        }
        let info = ctx.adapter.get_info();
        let adapter_label = format!("{} ({:?})", info.name, info.backend);
        let reduce_pipeline = compute::create_persisted_compute_pipeline(
            &ctx.device,
            &info,
            "reduce_xyz_main",
            REDUCE_SHADER_SRC,
            "reduce_xyz_main",
            &[],
        );
        Ok(Self {
            ctx,
            pipeline_generic: OnceLock::new(),
            pipelines_specialised: HashMap::new(),
            reduce_pipeline,
            adapter_label,
            ring: DEFAULT_RING,
            outputs: empty_slots(DEFAULT_RING),
            pixel_outputs: empty_slots(DEFAULT_RING),
            staging: empty_slots(DEFAULT_RING),
            params_buffers: empty_slots(DEFAULT_RING),
            reduce_params_buffers: empty_slots(DEFAULT_RING),
            scene_buffers: None,
            #[cfg(not(target_arch = "wasm32"))]
            stream_source: None,
            #[cfg(not(target_arch = "wasm32"))]
            picture_device: std::sync::Arc::new(()),
            #[cfg(not(target_arch = "wasm32"))]
            stream_pipeline_revision: 0,
            xyz_scratch: vec![Vec::new(); DEFAULT_RING],
            lost: FrameSolveReport::default(),
            kernel_patch: KernelPatch::default(),
            chunk_budget_bytes: CHUNK_BUDGET_BYTES,
            ns_per_tuple_ema: None,
            last_scene_key: None,
            measured_chunk_tuples: None,
            timing_mode: super::workload::TimingKeyMode::default(),
            timing_owner: None,
            timing_inherited: false,
            #[cfg(not(target_arch = "wasm32"))]
            timing_memory: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            drain_clock: super::readback::DrainClock::default(),
            #[cfg(not(target_arch = "wasm32"))]
            slow_chunk: super::readback::SlowChunk::default(),
            pipeline_kind: GpuPipelineKind::default(),
            #[cfg(not(target_arch = "wasm32"))]
            wavefront_pipelines: HashMap::new(),
            poisoned: false,
            turn_in_progress: false,
            surface: GpuSurfaceScene::default(),
            live: LiveState::default(),
            #[cfg(not(target_arch = "wasm32"))]
            optics_tables: OpticsTablesGpu::default(),
            #[cfg(not(target_arch = "wasm32"))]
            tables_in_use: TablesUse::Unused,
            #[cfg(not(target_arch = "wasm32"))]
            tray_shadow: super::tray_shadow_buffer::TrayShadowGpu::default(),
            estimator: None,
            #[cfg(not(target_arch = "wasm32"))]
            staged: super::staged::StagedState::default(),
            sorted: super::sorted::SortedState::default(),
            #[cfg(not(target_arch = "wasm32"))]
            engine_memory: super::failure::EngineMemory::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pass_timing: None,
            #[cfg(any(test, feature = "gpu-self-test"))]
            chunks_dispatched: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(target_arch = "wasm32")]
            async_frame: super::open_frame::OpenFrame::default(),
            #[cfg(test)]
            test_oom_at_chunk: None,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            wavefront_seam: super::dispatch_wavefront::WavefrontSeam::default(),
            #[cfg(test)]
            test_invalid_call_in_preparation: None,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            test_exit_fault: super::failure::ExitFault::default(),
        })
    }

    /// Hands the renderer the timing counters of the request whose turn it is about to run
    /// (`None` after the turn): every probe of the turn and every chunk it dispatches books there.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_pass_timing(
        &mut self,
        pass: Option<crate::renderer::gpu::timing::PassTiming>,
    ) {
        self.pass_timing = pass;
    }

    /// Whether a request's timing counters are on the renderer (tests only).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) const fn has_pass_timing(&self) -> bool {
        self.pass_timing.is_some()
    }

    /// How many chunks the renderer has dispatched so far.
    ///
    /// A check reads it before and after a frame to learn how many chunks the frame really ran.
    #[cfg(any(test, feature = "gpu-self-test"))]
    #[must_use]
    pub fn chunks_dispatched(&self) -> usize {
        self.chunks_dispatched
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Sets the surface finish of every LATER frame: the per-facet surfaces (indexed like the
    /// planes), the faceting machine the scratch directions come from, and the abraded edge.
    /// The GPU twin of passing a `SurfaceScene` to the CPU tracer; an ideal scene (the
    /// default) leaves a frame byte-identical to one without the feature. Takes effect on the
    /// next `accumulate` call, which re-encodes the material and the facet words.
    pub fn set_surface_scene(
        &mut self,
        scene: &crate::optics::raytracer::surface::SurfaceScene<'_>,
    ) {
        self.surface = GpuSurfaceScene::from_scene(scene);
    }

    /// Chooses the estimator of every LATER frame at the partial Fresnel events: the GPU twin
    /// of `PreparedMaterial::with_estimator`. `None` (the default) follows the process default,
    /// `optics::raytracer::default_estimator`, which the applications and the command line set at
    /// start-up.
    /// [`Estimator::ExitCollection`] runs on the megakernel and its live, table and
    /// tray-shadow variants, for a convex stone over an ideal surface without a
    /// light-sampling technique (`GpuTransportParams::with_estimator`); every other frame, the
    /// bounce wavefront, the path cache's passes and every frame with a
    /// Tray Reflection (a collected leaf cannot follow a floor bounce) run
    /// [`Estimator::Branching`].
    pub const fn set_estimator(&mut self, estimator: Option<Estimator>) {
        self.estimator = estimator;
    }

    /// The estimator the next frame of the browser path asks for: this renderer's own choice,
    /// else the process default. That path always runs the megakernel, the only engine that
    /// implements exit collection, whatever [`Self::pipeline_kind`] says. Native frames go
    /// through [`Self::frame_estimator_for`] with the request's own estimator.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn frame_estimator(&self) -> Estimator {
        resolve_estimator(
            None,
            self.estimator,
            crate::optics::raytracer::default_estimator(),
            GpuPipelineKind::Megakernel,
        )
    }

    /// The estimator a frame asks for: the request's own (`asked`) wins over this renderer's
    /// choice, which wins over the process default; see [`resolve_estimator`].
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn frame_estimator_for(&self, asked: Option<Estimator>) -> Estimator {
        resolve_estimator(
            asked,
            self.estimator,
            crate::optics::raytracer::default_estimator(),
            self.pipeline_kind,
        )
    }

    /// Overrides the per-dispatch output-buffer budget (default [`CHUNK_BUDGET_BYTES`]).
    ///
    /// Exists so a check can force a frame through many small chunks and confirm the
    /// result is identical to the single-chunk one -- see
    /// `run_chunk_equivalence`. Lowering it trades more dispatches for less
    /// peak VRAM; it never changes what a frame renders.
    pub const fn set_chunk_budget_bytes(&mut self, bytes: usize) {
        self.chunk_budget_bytes = bytes;
    }

    /// Selects which kernel every LATER chunk dispatches through --
    /// see [`GpuPipelineKind`]'s own doc comment. Takes effect from the next
    /// `dispatch_chunk` call onward; a chunk already dispatched (or in flight in the
    /// overlapped pipeline) is unaffected. The accumulate entry points
    /// (`Self::accumulate`, `Self::accumulate_cancellable`) take no kind argument; the kind is
    /// an opt-in setter.
    ///
    /// Checks device limits here. Pipeline compilation is deferred until scene preparation,
    /// when the complete material/feature key is known.
    pub fn set_pipeline_kind(&mut self, kind: GpuPipelineKind) {
        let device_limits = self.ctx.device.limits();
        let available = device_limits.max_storage_buffers_per_shader_stage;
        // A device can grant enough storage bindings and still fall short of the combined
        // uniform+storage+acceleration-structure count that `wavefront_bounce`'s derived
        // pipeline layout needs (see `WAVEFRONT_BOUNCE_TOTAL_BUFFERS`). Checked here, before
        // `WavefrontPipelines::new` can fail with "Unable to derive an implicit layout", so
        // such a device falls back to the megakernel.
        let available_total =
            device_limits.max_buffers_and_acceleration_structures_per_shader_stage;
        if kind == GpuPipelineKind::Wavefront
            && (available < WAVEFRONT_STORAGE_BUFFERS
                || available_total < WAVEFRONT_BOUNCE_TOTAL_BUFFERS)
        {
            tracing::warn!(
                available,
                needed = WAVEFRONT_STORAGE_BUFFERS,
                available_total,
                needed_total = WAVEFRONT_BOUNCE_TOTAL_BUFFERS,
                "device cannot bind enough buffers for the wavefront pipeline; staying on \
                 the megakernel"
            );
            self.apply_pipeline_kind(GpuPipelineKind::Megakernel);
            return;
        }
        self.apply_pipeline_kind(kind);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn apply_pipeline_kind(&mut self, kind: GpuPipelineKind) {
        if self.pipeline_kind != kind {
            self.stream_pipeline_revision = self.stream_pipeline_revision.wrapping_add(1);
        }
        self.pipeline_kind = kind;
    }

    #[cfg(target_arch = "wasm32")]
    const fn apply_pipeline_kind(&mut self, kind: GpuPipelineKind) {
        self.pipeline_kind = kind;
    }

    /// Builds the legacy wavefront's pipelines before immutable chunk dispatch begins. The
    /// megakernels are built per chunk by [`Self::ensure_chunk_engine`], which compiles only the
    /// engine the chunk runs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn ensure_transport_pipeline(&mut self, class: u32) {
        if self.pipeline_kind == GpuPipelineKind::Wavefront {
            let patch = self.kernel_patch;
            self.wavefront_pipelines
                .entry(class)
                .or_insert_with(|| WavefrontPipelines::new(&self.ctx.device, class, patch));
        }
    }

    /// Which kernel `Self::dispatch_chunk` currently dispatches through -- see
    /// [`Self::set_pipeline_kind`].
    #[must_use]
    pub const fn pipeline_kind(&self) -> GpuPipelineKind {
        self.pipeline_kind
    }

    /// Human-readable adapter name and backend, for logging and for telling the user
    /// which device is actually rendering.
    #[must_use]
    pub fn adapter_label(&self) -> &str {
        &self.adapter_label
    }

    /// Drops every persistent staging slot and marks this renderer unusable for good.
    ///
    /// A staging buffer `compute::finish_map_read_into` failed to finish reading (a
    /// poll timeout, a `recv_timeout` failure, or a `get_mapped_range` error -- see that
    /// function's `# Errors`) is left in wgpu's `Waiting`/`Active` map state, because that
    /// function does not unmap on failure. `Buffer::unmap` is legal in both states in
    /// wgpu-core: on a `Waiting` buffer it aborts the pending map (the callback gets
    /// `MapAborted`) and on an `Active` one it unmaps; only an `Idle` buffer is an error
    /// (`NotMapped`). The next `dispatch_chunk` that reused the slot while it is still
    /// mapped would submit a write into a mapped buffer, which panics with the exact
    /// `"transport out xyz staging (persistent)" ... still mapped` text wgpu produces
    /// for a buffer still mapped when reused. This renderer drops the slots instead of
    /// unmapping them: dropping is legal even mid-map (the pending callback
    /// is never delivered) and immediately releases the GPU allocation.
    ///
    /// Never rebuilds the dropped slots: `self.poisoned = true` here is permanent for
    /// this renderer (no method ever clears it) exactly because a renderer this was
    /// called on has no trustworthy way to know how much of a chunk's work actually
    /// completed before the failure -- matching [`GpuFrameError::DeviceLost`]'s "stop
    /// using this renderer" contract. `renderer::gpu_backend::GpuBackend` recovers by
    /// replacing the whole renderer after a cool-down, never by reviving this one.
    ///
    /// `pub(crate)`: lets this crate's own `#[cfg(all(test, feature =
    /// "gpu"))]` hardware tests simulate "a previous chunk readback already failed"
    /// directly, without needing to actually wedge a real GPU dispatch to reach this
    /// state -- see `renderer::gpu::frame`'s test module.
    pub(crate) fn abandon_in_flight(&mut self) {
        self.staging.fill_with(|| None);
        self.timing_inherited = false;
        self.poisoned = true;
    }

    /// The chunk ring depth R: how many chunks can be dispatched before the oldest one's slot is
    /// reused (2 unless [`Self::set_ring`] raised it).
    #[must_use]
    pub const fn ring(&self) -> usize {
        self.ring
    }

    /// Sets the chunk ring depth R to `ring`, clamped to 2..=4 (two is what every renderer starts
    /// with and what the interactive path keeps).
    ///
    /// Only legal between pictures, with no chunk pending: the pending queue belongs to the
    /// caller (a batch cursor), so the renderer can only assert that no turn is running; the
    /// caller must have drained its queue. A deeper ring grows lazily: the new slots start empty
    /// and the `ensure_*` growers of the next picture (or [`Self::grow_ring`]) allocate them. A
    /// shallower one drops the surplus slots' buffers.
    ///
    /// # Panics
    ///
    /// If called while a turn or a batch step is running (`turn_in_progress`).
    pub fn set_ring(&mut self, ring: u8) {
        assert!(
            !self.turn_in_progress,
            "the chunk ring depth can only change between pictures, with nothing pending"
        );
        let ring = usize::from(ring).clamp(DEFAULT_RING, MAX_RING);
        #[cfg(not(target_arch = "wasm32"))]
        if self.ring != ring {
            self.stream_source = None;
        }
        self.outputs.resize_with(ring, || None);
        self.pixel_outputs.resize_with(ring, || None);
        self.staging.resize_with(ring, || None);
        self.params_buffers.resize_with(ring, || None);
        self.reduce_params_buffers.resize_with(ring, || None);
        self.xyz_scratch.resize_with(ring, Vec::new);
        self.ring = ring;
    }

    /// Whether every ring slot already holds `max_pixels` pixels and `max_tuples` tuples per chunk.
    ///
    /// Binding a picture of that size then replaces no buffer.
    ///
    /// The ring barrier of a stream asks this before binding a picture: when it is `false`, the
    /// feeder drains every pending chunk and then calls [`Self::grow_ring`].
    #[must_use]
    pub fn ring_holds(&self, max_pixels: usize, max_tuples: usize) -> bool {
        if max_pixels == 0 && max_tuples == 0 {
            return true;
        }
        let outputs = self
            .outputs
            .iter()
            .all(|slot| slot.as_ref().is_some_and(|o| o.capacity >= max_tuples));
        let pixel_outputs = self
            .pixel_outputs
            .iter()
            .all(|slot| slot.as_ref().is_some_and(|o| o.capacity >= max_pixels));
        let staging = self.staging.iter().all(|slot| {
            slot.as_ref()
                .is_some_and(|s| !staging_needs_growth(s.capacity, max_pixels))
        });
        let params = self.params_buffers.iter().all(Option::is_some)
            && self.reduce_params_buffers.iter().all(Option::is_some);
        outputs && pixel_outputs && staging && params
    }

    /// Grows every slot of the ring to hold `max_pixels` pixels and `max_tuples` tuples per chunk
    /// (never shrinks), replacing the buffers that are too small.
    ///
    /// Legal only with nothing in flight: a staging buffer replaced while its chunk is pending
    /// would be read in the wrong buffer. `pending_chunks` is the caller's queue length and must
    /// be zero. It may run inside a batch step (the step marks its turn in progress).
    ///
    /// # Panics
    ///
    /// If `pending_chunks` is not zero.
    pub fn grow_ring(&mut self, max_pixels: usize, max_tuples: usize, pending_chunks: usize) {
        assert!(
            pending_chunks == 0,
            "the ring can only grow with no chunk pending"
        );
        self.ensure_capacity(max_tuples);
        self.ensure_pixel_capacity(max_pixels);
        self.ensure_staging_capacity(max_pixels);
        self.ensure_params_buffers();
        self.ensure_reduce_params_buffers();
    }

    /// Grows the cached output buffers to hold at least `tuples`, reusing them when
    /// already large enough (the common case: a progressive render re-dispatches the same
    /// resolution until the camera moves). Grows EVERY ring slot identically,
    /// since a chunk can land in any of them.
    pub(super) fn ensure_capacity(&mut self, tuples: usize) {
        for slot in &mut self.outputs {
            let big_enough = slot.as_ref().is_some_and(|o| o.capacity >= tuples);
            if !big_enough {
                *slot = Some(TransportOutputs::new_production(&self.ctx.device, tuples));
            }
        }
    }

    /// Grows the persistent staging buffers to hold at least `pixels` pixels' worth of
    /// (GPU-reduced) XYZ floats, reusing them when already large enough. Mirrors
    /// [`Self::ensure_capacity`]'s policy for `outputs` -- grow every slot identically,
    /// never shrink -- via the same pure predicate, [`staging_needs_growth`]. Sized in
    /// PIXELS, not (pixel, sample) tuples, since `Self::dispatch_chunk`'s readback copy
    /// reads from [`PixelXyzOutput`], not `TransportOutputs::xyz`
    /// directly -- see [`StagingSlot`]'s own doc comment.
    pub(super) fn ensure_staging_capacity(&mut self, pixels: usize) {
        for slot in &mut self.staging {
            let current_capacity = slot.as_ref().map_or(0, |s| s.capacity);
            if staging_needs_growth(current_capacity, pixels) {
                *slot = Some(StagingSlot::new(
                    &self.ctx.device,
                    "transport out xyz staging (persistent)",
                    pixels,
                ));
            }
        }
    }

    /// Grows the cached [`PixelXyzOutput`] buffers to hold at least `pixels` pixels,
    /// reusing them when already large enough. Mirrors [`Self::ensure_capacity`]'s policy
    /// for `outputs` exactly, just sized in pixels rather than (pixel, sample) tuples.
    pub(super) fn ensure_pixel_capacity(&mut self, pixels: usize) {
        for slot in &mut self.pixel_outputs {
            let big_enough = slot.as_ref().is_some_and(|o| o.capacity >= pixels);
            if !big_enough {
                *slot = Some(PixelXyzOutput::new(&self.ctx.device, pixels));
            }
        }
    }

    /// Creates every persistent `GpuTransportParams` uniform buffer on first use --
    /// see [`Self::params_buffers`]'s doc comment. Fixed-size (the struct never changes
    /// size), so unlike [`Self::ensure_capacity`] this only ever creates, never grows.
    pub(super) fn ensure_params_buffers(&mut self) {
        for slot in &mut self.params_buffers {
            if slot.is_none() {
                *slot = Some(self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("transport params (persistent)"),
                    size: size_of::<crate::renderer::buffers::GpuTransportParams>()
                        as wgpu::BufferAddress,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
        }
    }

    /// Like [`Self::ensure_params_buffers`], for [`Self::reduce_params_buffers`].
    pub(super) fn ensure_reduce_params_buffers(&mut self) {
        for slot in &mut self.reduce_params_buffers {
            if slot.is_none() {
                *slot = Some(self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("reduce xyz params (persistent)"),
                    size: size_of::<GpuReduceParams>() as wgpu::BufferAddress,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
        }
    }
}
