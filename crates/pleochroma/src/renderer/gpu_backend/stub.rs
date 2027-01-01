//! Stand-in for builds without the `gpu` feature. It has the same signatures as the
//! `gpu`-gated [`super::backend::GpuBackend`], so callers need no `#[cfg]`.

use std::{
    convert::Infallible,
    sync::{Arc, atomic::AtomicBool, mpsc::Receiver},
};

use glam::Vec3;

/// Decline reason: this build has no GPU support.
pub(super) const DECLINE_NO_GPU_BUILD: &str = "This build has no GPU support";

use super::{
    GpuAccumulate, GpuBatchItem, GpuPass, GpuPathCache, GpuPictureOutput, GpuPipelineKind,
    GpuPreparationKey, GpuSceneRef, GpuWarmFamilies, GpuWarmUp,
};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::{
        materials::GemMaterial,
        raytracer::{FrameSolveReport, surface::SurfaceScene},
    },
    renderer::adaptive::{LiveTiles, NoiseMetric, Pass, PendingCheck},
};

/// Always-declining `GpuBackend` for builds without the `gpu` feature.
pub struct GpuBackend;

/// One picture for the stream. This stand-in has no prepared picture: a build without the `gpu`
/// feature cannot prepare one, so no caller builds an item without its own `gpu` gate.
#[derive(Debug)]
pub struct StreamItem {
    /// The caller's key.
    pub id: u64,
    /// Absolute index of the first sample.
    pub first_sample: u32,
    /// Number of samples to trace.
    pub samples: u32,
    /// The picture's own cancel flag.
    pub cancel: Option<Arc<AtomicBool>>,
}

/// What became of one picture; never produced by this stand-in.
#[derive(Debug)]
pub enum StreamOutcome {
    /// Traced.
    Done {
        /// The item's `id`.
        id: u64,
        /// The summed XYZ of every pixel.
        accum: Vec<Vec3>,
        /// What this picture lost to crystal boundary solves.
        lost: FrameSolveReport,
    },
    /// The GPU did not trace this picture.
    Declined {
        /// The item's `id`.
        id: u64,
        /// Why the GPU declined it.
        reason: &'static str,
    },
    /// The item was cancelled.
    Cancelled {
        /// The item's `id`.
        id: u64,
    },
    /// The device was lost.
    DeviceLost {
        /// The item's `id`.
        id: u64,
    },
}

/// How to open a stream (the fields a build without the `gpu` feature has). Build it with
/// `StreamConfig { size_hint, ..StreamConfig::default() }`.
#[derive(Clone, Copy, Debug, Default)]
pub struct StreamConfig {
    /// Maximum number of outstanding pictures; `0` for the default.
    pub capacity: usize,
    /// The ring depth, 2 to 4; `None` for the automatic choice.
    pub ring: Option<u8>,
    /// `(width, height, spp)` of the largest picture expected.
    pub size_hint: Option<(u32, u32, u32)>,
}

/// Why [`GpuBackend::open_stream`] cannot give a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamUnavailable {
    /// No GPU: this build has none.
    NoGpu,
    /// The backend has work limits configured.
    Limited,
    /// The device is lost and has not recovered yet.
    Retired,
}

/// Why [`GpuStream::try_submit`] returned the item.
#[derive(Debug)]
pub enum TrySubmitError {
    /// The stream's admission budget is currently full.
    Full(Box<StreamItem>),
    /// The item exceeds the stream's accumulation budget.
    TooLarge(Box<StreamItem>),
    /// The stream is closed.
    Closed(Box<StreamItem>),
}

/// What a stream did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Pictures traced.
    pub pictures: u64,
    /// Chunks queued.
    pub chunks: u64,
    /// Nanoseconds the feeder waited on an empty input queue with nothing queued.
    pub wait_ns: u64,
    /// Nanoseconds since the stream opened that were not that wait.
    pub busy_ns: u64,
    /// Times a bigger picture made the feeder grow the ring.
    pub ring_barriers: u64,
    /// Failed outcome transfers.
    pub undelivered: u64,
}

/// Stand-in for the `gpu` build's stream: never constructed, because
/// [`GpuBackend::open_stream`] always answers [`StreamUnavailable::NoGpu`].
pub struct GpuStream {
    never: Infallible,
}

/// Stand-in for the `gpu` build's submit handle: never constructed.
#[derive(Clone)]
pub struct StreamSubmitter {
    never: Infallible,
}

/// The outcome receiver type for streams. This build cannot open a stream.
pub type StreamReceiver = Receiver<StreamOutcome>;

impl StreamSubmitter {
    /// Unreachable: no value of this type exists.
    ///
    /// # Errors
    ///
    /// Never returns.
    pub const fn submit_blocking(&self, _item: StreamItem) -> Result<(), TrySubmitError> {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    ///
    /// # Errors
    ///
    /// Never returns.
    pub const fn submit(&self, _item: StreamItem) -> Result<(), TrySubmitError> {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    ///
    /// # Errors
    ///
    /// Never returns.
    pub const fn try_submit(&self, _item: StreamItem) -> Result<(), TrySubmitError> {
        match self.never {}
    }
}

impl GpuStream {
    /// Unreachable: no value of this type exists.
    ///
    /// # Errors
    ///
    /// Never returns.
    pub const fn submit(&self, _item: StreamItem) -> Result<(), TrySubmitError> {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    ///
    /// # Errors
    ///
    /// Never returns.
    pub const fn try_submit(&self, _item: StreamItem) -> Result<(), TrySubmitError> {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn submitter(&self) -> StreamSubmitter {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn outcomes(&self) -> &StreamReceiver {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn take_outcomes(&mut self) -> StreamReceiver {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn stats(&self) -> StreamStats {
        match self.never {}
    }

    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn close(self) -> StreamStats {
        match self.never {}
    }
}

/// Stand-in for the `gpu` build's GPU-resident adaptive run: never constructed, because
/// [`GpuBackend::try_adaptive_resident`] always declines without the `gpu` feature.
pub struct GpuResidentRun<'a> {
    never: std::convert::Infallible,
    marker: std::marker::PhantomData<&'a ()>,
}

impl GpuResidentRun<'_> {
    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn pass(&mut self, _pass: &Pass, _cancel: &AtomicBool) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn tile_errors(
        &mut self,
        _check: &PendingCheck,
        _scale: f32,
        _metric: NoiseMetric,
    ) -> Option<Vec<f32>> {
        None
    }

    /// Unreachable: no value of this type exists.
    #[must_use]
    pub const fn finish(self) -> Option<(Vec<Vec3>, Vec<Vec3>, FrameSolveReport)> {
        match self.never {}
    }
}

impl GpuBackend {
    /// Whether the kernels are part of this build. Without them no backend ever has a renderer.
    pub const BUILT_IN: bool = false;

    /// Whether an adapter was acquired: never without the kernels.
    #[must_use]
    pub const fn has_renderer(&self) -> bool {
        false
    }

    /// A build without GPU support sends every shadowed scene to the CPU.
    #[must_use]
    pub const fn supports_tray_shadow(&self) -> bool {
        false
    }

    /// A build without GPU support sends every mirrored scene to the CPU.
    #[must_use]
    pub const fn supports_tray_mirror(&self) -> bool {
        false
    }

    /// Creates the backend (a no-op stand-in without the `gpu` feature) and logs at `info`
    /// that the CPU tracer renders, with the same message and reason field as the `gpu`
    /// build's acquire when it finds no usable adapter.
    #[must_use]
    pub fn acquire() -> Self {
        tracing::info!(
            reason = DECLINE_NO_GPU_BUILD,
            "GPU render backend unavailable, using CPU tracer"
        );
        Self
    }

    /// Creates a backend that never renders on the GPU.
    #[must_use]
    pub const fn disabled() -> Self {
        Self
    }

    /// There is no kernel to patch without a graphics card -- see the `gpu`-gated seam of the
    /// same name.
    #[cfg(feature = "field-solve-injection")]
    #[must_use]
    pub const fn count_channel_three_as_failed(&self) -> bool {
        false
    }

    /// Always `None`: with no `gpu` feature there is no adapter to name, so a caller
    /// advertising its backend correctly reports CPU.
    #[must_use]
    pub const fn adapter_label(&self) -> Option<String> {
        None
    }

    /// No-op: there is no renderer to select a kernel on. `_kind` is ignored only to match
    /// the `gpu`-gated [`super::backend::GpuBackend::set_pipeline_kind`].
    pub const fn set_pipeline_kind(&self, _kind: GpuPipelineKind) {}

    /// Always `false`: with no `gpu` feature there is no device to ever lose -- see the
    /// `gpu`-gated [`super::backend::GpuBackend::is_lost`].
    #[must_use]
    pub const fn is_lost(&self) -> bool {
        false
    }

    /// Always `0`: no device is ever acquired -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::renderer_epoch`].
    #[must_use]
    pub const fn renderer_epoch(&self) -> u64 {
        0
    }

    /// Always `false`: there is no device to lose -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::recovery_due`].
    #[must_use]
    pub const fn recovery_due(&self) -> bool {
        false
    }

    /// Always `true` ("not lost, nothing to recover"), since there is no device to lose.
    /// See the `gpu`-gated [`super::backend::GpuBackend::try_recover`].
    #[must_use]
    pub const fn try_recover(&self) -> bool {
        true
    }

    /// Always `None`, since [`Self::is_lost`] is always `false`.
    #[must_use]
    pub const fn last_lost_reason(&self) -> Option<String> {
        None
    }

    /// Always reports the GPU as unavailable, leaving `accum` untouched. Ignores every
    /// argument so the signature matches the `gpu` build.
    pub const fn try_accumulate(
        &self,
        _scene: &GpuSceneRef<'_>,
        _sample_offset: u32,
        _spp: u32,
        _accum: &mut [Vec3],
    ) -> bool {
        false
    }

    /// Always declines, leaving `accum` untouched. Arguments are ignored, as in
    /// [`Self::try_accumulate`]. See the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_cancellable`].
    pub const fn try_accumulate_cancellable(
        &self,
        _scene: &GpuSceneRef<'_>,
        _sample_offset: u32,
        _spp: u32,
        _accum: &mut [Vec3],
        _cancel: &AtomicBool,
    ) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// Always reports the GPU as unavailable -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_geom`] for what it stands in for.
    pub const fn try_accumulate_geom(
        &self,
        _scene: &GpuSceneRef<'_>,
        _tools: &[ToolPrimitive],
        _sample_offset: u32,
        _spp: u32,
        _accum: &mut [Vec3],
    ) -> bool {
        false
    }

    /// Always declines, leaving `accum` untouched -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_geom_cancellable`].
    pub const fn try_accumulate_geom_cancellable(
        &self,
        _scene: &GpuSceneRef<'_>,
        _tools: &[ToolPrimitive],
        _sample_offset: u32,
        _spp: u32,
        _accum: &mut [Vec3],
        _cancel: &AtomicBool,
    ) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// Always reports the GPU as unavailable -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_geom_surface`].
    pub const fn try_accumulate_geom_surface(
        &self,
        _scene: &GpuSceneRef<'_>,
        _tools: &[ToolPrimitive],
        _surface: &SurfaceScene<'_>,
        _sample_offset: u32,
        _spp: u32,
        _out: &mut GpuPictureOutput<'_>,
    ) -> bool {
        false
    }

    /// Always declines, leaving `accum` untouched -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_geom_surface_cancellable`].
    pub const fn try_accumulate_geom_surface_cancellable(
        &self,
        _pass: GpuPass<'_>,
        _accum: &mut [Vec3],
        _cancel: &AtomicBool,
        _lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// Always declines, with no timing -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_filtered_timed`].
    pub fn try_accumulate_filtered_timed(
        &self,
        _pass: GpuPass<'_>,
        _accum: &mut [Vec3],
        _cancel: &AtomicBool,
        _filter: impl FnOnce(&mut [Vec3]),
        _lost: &mut FrameSolveReport,
    ) -> (GpuAccumulate, Option<super::RequestTiming>) {
        (GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD), None)
    }

    /// A declined pass leaves the accumulated prefix untouched and never calls the filter.
    pub fn try_accumulate_filtered(
        &self,
        _pass: GpuPass<'_>,
        _accum: &mut [Vec3],
        _cancel: &AtomicBool,
        _filter: impl FnOnce(&mut [Vec3]),
        _lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// Always declines, leaving `accum` and `half_b` untouched -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_geom_surface_live_cancellable`].
    pub const fn try_accumulate_geom_surface_live_cancellable(
        &self,
        _pass: GpuPass<'_>,
        _live: &LiveTiles,
        _accum: &mut [Vec3],
        _half_b: &mut [Vec3],
        _cancel: &AtomicBool,
        _lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// Always declines, leaving `accum` and `half_b` untouched -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_cached_live_cancellable`].
    pub const fn try_accumulate_cached_live_cancellable(
        &self,
        _pass: GpuPass<'_>,
        _live: &LiveTiles,
        _cache: &GpuPathCache<'_, '_, '_>,
        _accum: &mut [Vec3],
        _half_b: &mut [Vec3],
        _cancel: &AtomicBool,
    ) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// Always declines, leaving `accum` untouched -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_accumulate_cached_cancellable`].
    pub const fn try_accumulate_cached_cancellable(
        &self,
        _pass: GpuPass<'_>,
        _live: &LiveTiles,
        _cache: &GpuPathCache<'_, '_, '_>,
        _accum: &mut [Vec3],
        _cancel: &AtomicBool,
    ) -> GpuAccumulate {
        GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD)
    }

    /// No-op: with no `gpu` feature a cache never reaches the GPU -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::release_path_cache`].
    pub const fn release_path_cache(&self, _cache: &GpuPathCache<'_, '_, '_>) {}

    /// Always `None`: there is no device to bind a slab on -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::path_cache_slab_limit`].
    #[must_use]
    pub const fn path_cache_slab_limit(&self) -> Option<u64> {
        None
    }

    /// Always `false`: there is no device -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::path_cache_shared_memory`].
    #[must_use]
    pub const fn path_cache_shared_memory(&self) -> bool {
        false
    }

    /// Always `None` (take the host path) -- see the `gpu`-gated
    /// [`super::backend::GpuBackend::try_adaptive_resident`].
    #[must_use]
    pub const fn try_adaptive_resident<'a>(
        &'a self,
        _scene: &GpuSceneRef<'a>,
        _tools: &'a [ToolPrimitive],
        _surface: &SurfaceScene<'_>,
        _pass_spp: u32,
    ) -> Option<GpuResidentRun<'a>> {
        None
    }

    /// One key for every scene: there is no kernel to compile.
    #[must_use]
    pub const fn preparation_key(_scene: &GpuSceneRef<'_>) -> GpuPreparationKey {
        GpuPreparationKey {
            class: 0,
            bounces: 0,
        }
    }

    /// Always fails background preparation when the GPU feature is disabled.
    pub const fn prepare_geom_surface_cancellable(
        &self,
        _scene: &GpuSceneRef<'_>,
        _tools: &[ToolPrimitive],
        _surface: &SurfaceScene<'_>,
        _cancel: &AtomicBool,
    ) -> GpuWarmUp {
        GpuWarmUp::Failed(DECLINE_NO_GPU_BUILD)
    }

    /// Always fails a shader warm-up when the GPU feature is disabled.
    pub const fn warm_pipelines_cancellable(
        &self,
        _scene: &GpuSceneRef<'_>,
        _tools: &[ToolPrimitive],
        _surface: &SurfaceScene<'_>,
        _families: GpuWarmFamilies,
        _cancel: &AtomicBool,
    ) -> GpuWarmUp {
        GpuWarmUp::Failed(DECLINE_NO_GPU_BUILD)
    }

    /// Never: a build without GPU support keeps no pipelines.
    #[must_use]
    pub const fn persists_pipelines(&self) -> bool {
        false
    }

    /// Always `0`: a build without GPU support compiles no pipelines.
    #[must_use]
    pub const fn fresh_pipeline_compiles() -> u64 {
        0
    }

    /// Always `0`: a build without GPU support compiles no pipelines.
    #[must_use]
    pub const fn fresh_pipeline_compiles_on_this_thread() -> u64 {
        0
    }

    /// Empty: a build without GPU support compiles no pipelines.
    #[must_use]
    pub const fn warm_up_materials(_first: Option<&GemMaterial>) -> Vec<GemMaterial> {
        Vec::new()
    }

    /// The ring depth a stream would use: always 2 here (there is no stream).
    #[must_use]
    pub const fn stream_ring(&self) -> u8 {
        2
    }

    /// Always [`StreamUnavailable::NoGpu`]: a build without GPU support has no stream -- see the
    /// `gpu`-gated [`super::backend::GpuBackend::open_stream`].
    ///
    /// # Errors
    ///
    /// Always.
    pub const fn open_stream(
        self: &Arc<Self>,
        _cfg: StreamConfig,
    ) -> Result<GpuStream, StreamUnavailable> {
        Err(StreamUnavailable::NoGpu)
    }

    /// Declines every item through `on_done`, leaving every `out` untouched -- see the
    /// `gpu`-gated [`super::backend::GpuBackend::try_accumulate_batch_cancellable`] for
    /// what it stands in for.
    pub fn try_accumulate_batch_cancellable(
        &self,
        items: &mut [GpuBatchItem<'_>],
        _cancel: &AtomicBool,
        on_done: &mut dyn FnMut(usize, GpuAccumulate, FrameSolveReport),
    ) {
        for index in 0..items.len() {
            on_done(
                index,
                GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD),
                FrameSolveReport::default(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use glam::Vec3;

    use super::{
        DECLINE_NO_GPU_BUILD, GpuAccumulate, GpuBackend, GpuPass, GpuSceneRef, LiveTiles,
        SurfaceScene,
    };
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, LightingPreset},
        },
    };

    mod cached;

    /// The stand-in declines an adaptive pass and leaves both buffers untouched, exactly like
    /// the `gpu` build's declines.
    #[test]
    fn the_stub_declines_a_live_pass_and_touches_nothing() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let scene = GpuSceneRef {
            interior_extent: None,
            camera: &camera,
            width: 16,
            height: 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            estimator: None,
        };
        let live = LiveTiles::all(16, 16, 8);
        let sentinel = Vec3::new(1.5, -2.5, 3.5);
        let mut accum = vec![sentinel; 256];
        let mut half_b = vec![sentinel; 256];
        let never_cancel = AtomicBool::new(false);
        let outcome = GpuBackend::acquire().try_accumulate_geom_surface_live_cancellable(
            GpuPass {
                scene: &scene,
                tools: &[],
                surface: &SurfaceScene::IDEAL,
                sample_offset: 0,
                spp: 4,
            },
            &live,
            &mut accum,
            &mut half_b,
            &never_cancel,
            &mut crate::optics::raytracer::FrameSolveReport::default(),
        );
        assert_eq!(outcome, GpuAccumulate::Declined(DECLINE_NO_GPU_BUILD));
        assert!(accum.iter().chain(&half_b).all(|p| *p == sentinel));
    }

    /// The stand-in declines a resident run (the run has only `pass`, `tile_errors`
    /// and `finish`).
    #[test]
    fn the_stub_declines_a_resident_run_without_the_restricted_entries() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let scene = GpuSceneRef {
            interior_extent: None,
            camera: &camera,
            width: 8,
            height: 8,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            estimator: None,
        };
        let backend = GpuBackend::acquire();
        assert!(
            backend
                .try_adaptive_resident(&scene, &[], &SurfaceScene::IDEAL, 4)
                .is_none(),
            "no run exists without the gpu feature"
        );
    }

    /// The stand-in's acquire says why the CPU tracer renders, as the `gpu` build's acquire
    /// does when it finds no adapter: an app built without GPU support logs it once at start.
    #[test]
    fn the_stub_acquire_logs_that_the_build_has_no_gpu_support() {
        use std::{
            io::Write,
            sync::{Arc, Mutex},
        };

        /// A log writer into a shared buffer.
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0
                    .lock()
                    .expect("the log buffer lock")
                    .extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let buffer = Arc::new(Mutex::new(Vec::new()));
        let writer = Arc::clone(&buffer);
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_ansi(false)
            .with_writer(move || Sink(Arc::clone(&writer)))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let _backend = GpuBackend::acquire();
        });
        let log = String::from_utf8(buffer.lock().expect("the log buffer lock").clone())
            .expect("the log is UTF-8");
        assert!(
            log.contains("GPU render backend unavailable, using CPU tracer"),
            "{log}"
        );
        assert!(log.contains(DECLINE_NO_GPU_BUILD), "{log}");
    }

    /// The stand-in never starts a GPU-resident run, so callers take the host path.
    #[test]
    fn the_stub_declines_a_resident_run() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let scene = GpuSceneRef {
            interior_extent: None,
            camera: &camera,
            width: 16,
            height: 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            estimator: None,
        };
        let backend = GpuBackend::acquire();
        let run = backend.try_adaptive_resident(&scene, &[], &SurfaceScene::IDEAL, 16);
        assert!(run.is_none());
    }
}
