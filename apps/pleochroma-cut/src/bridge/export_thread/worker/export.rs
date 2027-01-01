//! [`run_export_tapped`]: the still-image export's thin wrapper around
//! [`super::final_picture::render_image_rgba`] -- render to RGBA8 (either transfer),
//! then PNG/ICC write. `run_export` is the same with no taps, for the tests.

use super::{
    core::RenderSetup,
    final_picture::{RenderedImage, render_image_rgba},
    taps::RenderTaps,
    types::AccumulationCarry,
};
use crate::{
    bridge::{
        export_thread::{
            ExportFailure, ExportOutcome, ExportProgress, SceneSnapshot,
            batch::HYBRID_MIN_SPP,
            params::{ComputeTarget, ExportParams, RemoteSelection},
            publication,
        },
        optical_overlay::export::DiagnosticError,
    },
    publish::check_folder,
    settings::LocalComputeTarget,
};
use pleochroma::{
    color::ColorSpace, render_setup::encode_png_with_icc, renderer::gpu_backend::GpuBackend,
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Why a Ray-Traced export with Optical Diagnostics is refused.
pub(super) const DIAGNOSTICS_NEED_PATH_TRACED: &str =
    "Optical Diagnostics require Path-Traced rendering.";

/// One still export's own identity: the frozen scene, the output parameters, the PNG's color
/// space and path, the remote selection and the local compute choice.
#[derive(Clone, Copy)]
pub struct StillExport<'a> {
    pub scene: &'a SceneSnapshot,
    pub params: ExportParams,
    pub color_space: ColorSpace,
    pub output_path: &'a Path,
    pub remote: &'a RemoteSelection,
    pub local_compute: LocalComputeTarget,
}

/// Renders one still image and writes it as PNG.
///
/// It selects this export's own [`GpuBackend`] and a fresh [`AccumulationCarry`] (a still export
/// is always a single call, so there is nothing to carry calibration between), delegates the render
/// to [`render_image_rgba`] (the local+remote full-data core, or the remote's own final picture),
/// then encodes and publishes the PNG, using the same ICC embedding whichever side tone-mapped. The tilt performance video (`gui::tilt::video_export`) calls [`render_image_rgba`]
/// directly instead, reusing ONE [`GpuBackend`]/[`AccumulationCarry`] pair across every frame of
/// the sweep (see that module's own doc comment).
///
/// Test-only: the app always renders through [`run_export_tapped`] (`spawn_export` and the
/// render jobs pass their taps), which is this with [`RenderTaps::default`].
#[cfg(test)]
pub fn run_export(
    request: StillExport<'_>,
    cancel: &AtomicBool,
    report_progress: impl FnMut(ExportProgress),
) -> ExportOutcome {
    run_export_tapped(request, &RenderTaps::default(), cancel, report_progress)
}

/// Applies the measurement switch `PLEOCHROMA_GPU_PIPELINE=wavefront` to the export's backend.
///
/// Not a user option: the export then traces through the legacy compacting wavefront kernels
/// instead of the megakernel, so the two can be timed on one job
/// (`scripts/eng_speed_experiments.sh`). A no-op without a GPU.
fn apply_gpu_pipeline_switch(gpu: &GpuBackend) {
    if matches!(
        std::env::var("PLEOCHROMA_GPU_PIPELINE").as_deref(),
        Ok("wavefront")
    ) {
        gpu.set_pipeline_kind(pleochroma::renderer::gpu_backend::GpuPipelineKind::Wavefront);
        tracing::info!(
            target: "pleochroma_cut::render_bench",
            "gpu pipeline: legacy wavefront requested by PLEOCHROMA_GPU_PIPELINE"
        );
    }
}

/// The export's GPU backend: disabled for the ray engine and for `LocalComputeTarget::Cpu`,
/// acquired for `CpuGpu` and `Gpu`.
fn acquire_backend(ray_engine: bool, local_compute: LocalComputeTarget) -> GpuBackend {
    if ray_engine {
        return GpuBackend::disabled();
    }
    match local_compute {
        LocalComputeTarget::Cpu => GpuBackend::disabled(),
        LocalComputeTarget::CpuGpu | LocalComputeTarget::Gpu => GpuBackend::acquire(),
    }
}

/// GPU device setup and the first dispatch can dominate an unsplittable local Path-Traced
/// still. Limit the CPU shortcut to one maximum renderer tile's worth of primary samples,
/// regardless of aspect ratio or sample count.
fn prefers_cpu_for_small_still(
    params: ExportParams,
    target: ComputeTarget,
    local_compute: LocalComputeTarget,
    taps: &RenderTaps,
) -> bool {
    let edge = u64::from(pleochroma::renderer::adaptive::MAX_TILE);
    let primary_samples = u64::from(params.width)
        .saturating_mul(u64::from(params.height))
        .saturating_mul(u64::from(params.samples_per_pixel));
    matches!(target, ComputeTarget::LocalOnly)
        && local_compute == LocalComputeTarget::CpuGpu
        && !params.engine.is_ray()
        && params.samples_per_pixel < HYBRID_MIN_SPP
        && (1..=edge * edge).contains(&primary_samples)
        && taps.adaptive.is_none()
        && taps.path_cache.is_none()
}

/// How a still export ends when its diagnostic pass stops with `error`.
pub(super) fn diagnostics_outcome(error: DiagnosticError) -> ExportOutcome {
    match error {
        DiagnosticError::Cancelled => ExportOutcome::Cancelled,
        DiagnosticError::Refused(reason) => ExportOutcome::Failed(ExportFailure::input(reason)),
        DiagnosticError::Failed(reason) => ExportOutcome::Failed(ExportFailure::render(reason)),
    }
}

/// Draws the diagnostic layers of `scene` on the finished picture and reports the second half
/// of the bar; returns the text of the report file, if there is one.
fn draw_diagnostics(
    scene: &SceneSnapshot,
    params: ExportParams,
    color_space: ColorSpace,
    rgba: &mut [u8],
    cancel: &AtomicBool,
    report_progress: &mut impl FnMut(ExportProgress),
) -> Result<Option<String>, DiagnosticError> {
    let mut report_diagnostics = |fraction: f32| {
        report_progress(ExportProgress::Diagnostics {
            fraction: fraction.mul_add(0.5, 0.5),
        });
    };
    crate::bridge::optical_overlay::export::apply_still(
        scene,
        [scene.yaw, scene.pitch],
        crate::bridge::optical_overlay::export::Picture {
            width: params.width,
            height: params.height,
            color_space,
            rgba,
        },
        cancel,
        &mut report_diagnostics,
    )
}

/// The still-image export with the optional [`RenderTaps`]: the render starts at
/// `taps.sample_offset` and publishes its linear image to `taps.sink`. With
/// [`RenderTaps::default`] it is the plain export (`run_export`), byte for byte.
pub fn run_export_tapped(
    request: StillExport<'_>,
    taps: &RenderTaps,
    cancel: &AtomicBool,
    report_progress: impl FnMut(ExportProgress),
) -> ExportOutcome {
    run_export_on(request, taps, cancel, report_progress, acquire_backend)
}

/// [`run_export_tapped`] with the start of the graphics adapter as an argument.
pub(super) fn run_export_on(
    request: StillExport<'_>,
    taps: &RenderTaps,
    cancel: &AtomicBool,
    mut report_progress: impl FnMut(ExportProgress),
    acquire: impl FnOnce(bool, LocalComputeTarget) -> GpuBackend,
) -> ExportOutcome {
    let StillExport {
        scene,
        params,
        color_space,
        output_path,
        remote,
        local_compute,
    } = request;
    if params.engine.is_ray() && scene.optical_diagnostics.is_some() {
        return ExportOutcome::Failed(ExportFailure::input(DIAGNOSTICS_NEED_PATH_TRACED));
    }
    // Refused before the beauty render, not after it: the pass is costly and the answer
    // does not depend on it.
    let size = [params.width, params.height];
    if let Some(reason) = crate::bridge::optical_overlay::export::still_refusal(scene, size) {
        return ExportOutcome::Failed(ExportFailure::input(reason));
    }
    // Starting an adapter takes seconds; a cancelled export needs none.
    if cancel.load(Ordering::Acquire) {
        return ExportOutcome::Cancelled;
    }
    let parent = output_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if let Err(error) = check_folder(parent) {
        return folder_refused(&error);
    }
    // Start the backend at most once for this frame. Remote-only exports trace nothing locally.
    // Small local hybrid stills can render on the CPU before a GPU can start a dispatch.
    let local_compute = if remote.compute_target.pauses_live_viewport() {
        local_compute
    } else {
        LocalComputeTarget::Cpu
    };
    let (gpu, local_compute) =
        if prefers_cpu_for_small_still(params, remote.compute_target, local_compute, taps) {
            (GpuBackend::disabled(), LocalComputeTarget::Cpu)
        } else {
            (acquire(params.engine.is_ray(), local_compute), local_compute)
        };
    apply_gpu_pipeline_switch(&gpu);
    let mut carry = AccumulationCarry::with_taps(taps.clone());
    // With diagnostics the beauty render fills the first half of the bar and the
    // diagnostic pass the second half.
    let beauty_share = [1.0_f32, 0.5][usize::from(scene.optical_diagnostics.is_some())];
    let mut report_beauty = |mut progress: ExportProgress| {
        if let ExportProgress::Tracing(tick) = &mut progress {
            tick.fraction *= beauty_share;
        }
        report_progress(progress);
    };
    let mut rgba = match render_image_rgba(
        RenderSetup {
            scene,
            pose: (scene.yaw, scene.pitch),
            params,
            gpu: &gpu,
            local_compute,
        },
        color_space,
        remote,
        &mut carry,
        cancel,
        &mut report_beauty,
    ) {
        RenderedImage::Cancelled => return ExportOutcome::Cancelled,
        RenderedImage::Failed(message) => {
            return ExportOutcome::Failed(ExportFailure::render(message));
        }
        RenderedImage::Rgba(rgba) => rgba,
    };

    if cancel.load(Ordering::Acquire) {
        return ExportOutcome::Cancelled;
    }
    if let Err(error) = std::fs::create_dir_all(parent) {
        return folder_refused(&error);
    }

    let metadata = match draw_diagnostics(
        scene,
        params,
        color_space,
        &mut rgba,
        cancel,
        &mut report_progress,
    ) {
        Ok(metadata) => metadata,
        Err(error) => return diagnostics_outcome(error),
    };
    if cancel.load(Ordering::Acquire) {
        return ExportOutcome::Cancelled;
    }
    store_still(
        output_path,
        encode_png_with_icc(&rgba, params.width, params.height, color_space),
        metadata.as_deref(),
        cancel,
    )
}

/// The failure of an export whose output folder cannot be made.
fn folder_refused(error: &std::io::Error) -> ExportOutcome {
    ExportOutcome::Failed(ExportFailure::output(format!(
        "Could not create output directory: {error}"
    )))
}

fn store_still(
    output_path: &Path,
    picture: Result<Vec<u8>, String>,
    legend: Option<&str>,
    cancel: &AtomicBool,
) -> ExportOutcome {
    let picture = match picture {
        Ok(picture) => picture,
        Err(error) => {
            return ExportOutcome::Failed(ExportFailure::render(format!(
                "Could not publish still output: {error}"
            )));
        }
    };
    if cancel.load(Ordering::Acquire) {
        return ExportOutcome::Cancelled;
    }
    match publication::publish(output_path, &picture, legend, cancel) {
        Ok(Some(path)) => ExportOutcome::Completed(path),
        Ok(None) => ExportOutcome::Cancelled,
        Err(error) => ExportOutcome::Failed(ExportFailure::output(format!(
            "Could not publish still output: {error}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::RenderContext;
    use pleochroma_render_jobs::FailureKind;
    use std::{fs, sync::Mutex};

    #[test]
    fn small_still_policy_respects_work_and_render_route() {
        let taps = RenderTaps::default();
        let tile = pleochroma::renderer::adaptive::MAX_TILE;
        let mut params = ExportParams {
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            width: tile,
            height: tile / 2,
            samples_per_pixel: 2,
            max_bounces: 4,
        };
        let local = ComputeTarget::LocalOnly;
        let hybrid = LocalComputeTarget::CpuGpu;
        let chooses_cpu = |params| prefers_cpu_for_small_still(params, local, hybrid, &taps);
        assert!(chooses_cpu(params), "one tile's samples");
        assert!(!prefers_cpu_for_small_still(params, local, LocalComputeTarget::Gpu, &taps));
        assert!(!prefers_cpu_for_small_still(params, ComputeTarget::Both, hybrid, &taps));
        assert!(!prefers_cpu_for_small_still(params, ComputeTarget::RemoteOnly, hybrid, &taps));
        let adaptive = RenderTaps {
            adaptive: Some(pleochroma::renderer::adaptive::AdaptiveSettings::provisional(8)),
            ..RenderTaps::default()
        };
        assert!(!prefers_cpu_for_small_still(params, local, hybrid, &adaptive));
        let cached = RenderTaps {
            path_cache: Some(pleochroma::renderer::accel::PathCacheSettings::default()),
            ..RenderTaps::default()
        };
        assert!(!prefers_cpu_for_small_still(params, local, hybrid, &cached));
        params.width += 1;
        assert!(!chooses_cpu(params), "above the work limit");
        params.width = tile / HYBRID_MIN_SPP;
        params.samples_per_pixel = HYBRID_MIN_SPP - 1;
        assert!(chooses_cpu(params), "just below the split threshold");
        params.samples_per_pixel += 1;
        assert!(!chooses_cpu(params), "enough samples to split");
        params.samples_per_pixel = 1;
        params.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
        assert!(!chooses_cpu(params), "Ray-Traced uses its own backend");
        params.engine = pleochroma::renderer::engine::EngineSpec::default();
        params.width = u32::MAX;
        params.height = u32::MAX;
        params.samples_per_pixel = HYBRID_MIN_SPP - 1;
        assert!(!chooses_cpu(params), "overflow cannot make large work appear small");
    }

    #[test]
    fn a_small_hybrid_still_matches_cpu_without_starting_an_adapter() {
        let dir = tempfile::tempdir().expect("export directory");
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("capture a scene");
        let params = ExportParams {
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            width: 32,
            height: 32,
            samples_per_pixel: 1,
            max_bounces: 4,
        };
        let remote = RemoteSelection::local_only();
        let request = |output_path, local_compute| StillExport {
            scene: &scene,
            params,
            color_space: ColorSpace::Srgb,
            output_path,
            remote: &remote,
            local_compute,
        };
        let hybrid = dir.path().join("hybrid.png");
        let cpu = dir.path().join("cpu.png");
        let cancel = AtomicBool::new(false);
        let outcome = run_export_on(
            request(&hybrid, LocalComputeTarget::CpuGpu),
            &RenderTaps::default(),
            &cancel,
            |_| {},
            |_, _| panic!("the tiny hybrid still must not start an adapter"),
        );
        assert!(matches!(outcome, ExportOutcome::Completed(path) if path == hybrid));
        let outcome = run_export(request(&cpu, LocalComputeTarget::Cpu), &cancel, |_| {});
        assert!(matches!(outcome, ExportOutcome::Completed(path) if path == cpu));
        let decode = |path| image::open(path).expect("a decodable PNG").into_rgba8();
        let (hybrid, cpu) = (decode(hybrid), decode(cpu));
        assert_eq!(hybrid.dimensions(), (32, 32));
        assert_eq!(hybrid, cpu);
    }

    #[test]
    fn an_export_says_why_it_wrote_nothing() {
        let dir = tempfile::tempdir().expect("export directory");
        let target = dir.path().join("a.png");
        let no = AtomicBool::new(false);
        let raised = AtomicBool::new(true);

        let bad_size = store_still(&target, Err("bad size".to_owned()), None, &no);
        assert!(matches!(bad_size, ExportOutcome::Failed(error) if error == ExportFailure::render("Could not publish still output: bad size")));
        let cancelled = store_still(&target, Ok(b"PNG".to_vec()), None, &raised);
        assert!(matches!(cancelled, ExportOutcome::Cancelled));
        assert_eq!(fs::read_dir(dir.path()).expect("list outputs").count(), 0);

        let complete = store_still(&target, Ok(b"PNG".to_vec()), Some("optics"), &no);
        assert!(matches!(complete, ExportOutcome::Completed(path) if path == target));
        assert_eq!(fs::read(&target).expect("picture"), b"PNG");
        assert_eq!(fs::read(target.with_extension("optical.txt")).expect("legend"), b"optics");

        let wanted = target.join("child.png");
        let blocked = store_still(&wanted, Ok(b"other PNG".to_vec()), None, &no);
        assert!(matches!(blocked, ExportOutcome::Failed(error) if error.kind == FailureKind::Output));
        assert_eq!(fs::read(&target).expect("existing file"), b"PNG");
        assert_eq!(fs::read_dir(dir.path()).expect("list outputs").count(), 2);
    }

    #[test]
    fn an_unwritable_parent_is_reported_before_any_tracing() {
        let dir = tempfile::tempdir().expect("export directory");
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("capture a scene");
        let params = ExportParams {
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            width: 8,
            height: 8,
            samples_per_pixel: 2,
            max_bounces: 4,
        };
        let remote = RemoteSelection::local_only();
        let cancel = AtomicBool::new(false);
        let request = |output_path| StillExport {
            scene: &scene,
            params,
            color_space: ColorSpace::Srgb,
            output_path,
            remote: &remote,
            local_compute: LocalComputeTarget::Cpu,
        };

        let file = dir.path().join("file.txt");
        fs::write(&file, b"kept").expect("file in the way");
        let blocked = file.join("a.png");
        let mut calls = 0;
        let outcome = run_export(request(&blocked), &cancel, |_| calls += 1);
        assert!(matches!(outcome, ExportOutcome::Failed(error) if error.kind == FailureKind::Output));
        assert_eq!(calls, 0);
        assert_eq!(fs::read(file).expect("file in the way"), b"kept");

        let new = dir.path().join("new/a.png");
        assert!(!new.parent().is_some_and(Path::exists));
        let outcome = run_export(request(&new), &cancel, |_| {});
        assert!(matches!(outcome, ExportOutcome::Completed(path) if path == new));
        assert!(fs::metadata(new).expect("finished image").len() > 0);
    }
}
