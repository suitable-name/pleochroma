//! The `render` subcommand: trace a scene straight to a PNG, no networking.
//!
//! Runs the whole trace-and-encode path (scene loading, validation, parallel tracing,
//! tone-mapping, PNG output) with no networking, so it can batch-render stills without the
//! interactive viewer.

mod fault;
#[cfg(test)]
mod tests;

pub use fault::{CANCELLED, MAX_CLI_SAMPLES, ParamFault, RenderFault, check_render_params};

use crate::{
    cli::{ComputeMode, EngineChoice, RenderArgs, check_render_out},
    png_out, render_core, validate,
};
use pleochroma::{
    optics::raytracer::FrameSolveReport,
    renderer::gpu_backend::{GpuBackend, compile_hint},
};
use pleochroma_net::SceneState;
use std::sync::atomic::AtomicBool;

/// Validates `render`'s own `--width`/`--height`/`--samples` flags.
///
/// Independent of `--scene`; checked before the scene file is even read, so a bad flag
/// fails fast rather than after a possibly-slow file load and JSON parse.
///
/// # Errors
///
/// Returns a human-readable message describing the first thing wrong with the values, in the
/// words of the command line ([`check_render_params`] gives the fault as data).
pub fn validate_render_params(width: u32, height: u32, samples: u32) -> Result<(), String> {
    check_render_params(width, height, samples).map_err(ParamFault::cli_words)
}

/// Runs the `render` subcommand end to end.
///
/// Validates flags, loads and validates the scene, opens the output (the folder and a
/// temporary file next to `args.out`), traces `args.samples` total samples across the whole
/// frame, tone-maps, and writes a PNG to `args.out`. The picture is always a PNG, whatever
/// the extension of `args.out` is; an extension other than `.png` is refused first.
///
/// The scene keeps the estimator its file carries (absent means branching), not the process
/// default.
///
/// Acquires a [`GpuBackend`] once (`OnlyCpu` forces [`GpuBackend::disabled`]) and traces
/// through [`render_core::trace_samples_with_gpu_cancellable`], which falls back to the CPU
/// tracer whenever the GPU declines.
///
/// The whole sample budget is traced in one call, with no hybrid CPU+GPU split (that is for
/// `serve`'s streamed jobs, see `render_core::hybrid`). So [`ComputeMode::Hybrid`] and
/// [`ComputeMode::OnlyGpu`] behave the same here.
///
/// # Errors
///
/// Returns a human-readable message for any failure: bad flags, an output that cannot be
/// created, an unreadable or unparseable `--scene` file, a scene that fails
/// [`validate::validate_scene`], or a PNG-encoding failure.
pub fn run(args: &RenderArgs) -> Result<(), String> {
    run_cancellable(args, &AtomicBool::new(false))
}

/// Like [`run`], but stops early once `cancel` is set; the error is then [`CANCELLED`] and no
/// picture is written.
///
/// # Errors
///
/// The errors of [`run`], or [`CANCELLED`].
pub fn run_cancellable(args: &RenderArgs, cancel: &AtomicBool) -> Result<(), String> {
    run_typed(args, cancel).map_err(|fault| fault.cli_words())
}

/// [`run_cancellable`] with the fault as data, so the command line and the window each word it.
///
/// # Errors
///
/// What stopped the render ([`RenderFault::Cancelled`] when the flag was set).
pub fn run_typed(args: &RenderArgs, cancel: &AtomicBool) -> Result<(), RenderFault> {
    let result = run_with_fault(args, cancel);
    if result.is_err() && cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(RenderFault::Cancelled);
    }
    result
}

/// Reads, adjusts and validates the scene `args` name, and poses it. An HDR scene is refused:
/// its map comes only over the network.
fn load_scene(args: &RenderArgs) -> Result<SceneState, RenderFault> {
    let scene_text = std::fs::read_to_string(&args.scene)
        .map_err(|e| format!("could not read scene file {}: {e}", args.scene.display()))?;
    let mut scene: SceneState = serde_json::from_str(&scene_text).map_err(|e| {
        format!(
            "could not parse scene file {} as JSON: {e}",
            args.scene.display()
        )
    })?;

    // --width/--height are authoritative for the output image, overwriting whatever
    // scene.json serialized, so the same file can be re-rendered at other resolutions.
    scene.width = args.width;
    scene.height = args.height;
    if let Some(engine) = args.engine {
        scene.engine.engine = match engine {
            EngineChoice::Path => pleochroma::renderer::engine::RenderEngine::PathTraced,
            EngineChoice::Ray => pleochroma::renderer::engine::RenderEngine::RayTraced,
        };
    }
    if scene.engine.is_ray() {
        if ![1, 4, 8, 16].contains(&args.samples) {
            return Err(RenderFault::RaySamples);
        }
        scene.engine.ray.aa_taps = u8::try_from(args.samples).expect("1, 4, 8 or 16");
    }

    validate::validate_scene(&scene)?;
    // The picture is traced from the posed scene.
    render_core::pose::apply_pose(&mut scene);

    // An HDR scene names its map only by content hash and size (see
    // `pleochroma_net::scene::HdrEnvironment`); the bytes come only over the network
    // (`crate::assets::fetch`). This CLI cannot supply them, so the scene is refused here.
    if let Some(hdr) = scene.hdr() {
        return Err(RenderFault::HdrScene {
            scene: args.scene.clone(),
            hash: pleochroma_net::messages::hash_hex(&hdr.content_hash),
            width: hdr.width,
            height: hdr.height,
        });
    }
    Ok(scene)
}

/// What a Ray-Traced render runs on, for the log line: the small GPU kernel with the complete
/// CPU fallback only in a build with the `gpu` feature and without `--only-cpu`; the CPU
/// tracer alone otherwise (no GPU is touched then).
fn ray_backend_description(gpu_build: bool, mode: ComputeMode, threads: usize) -> String {
    if gpu_build && mode != ComputeMode::OnlyCpu {
        "Ray-Traced small GPU kernel with complete CPU fallback".to_owned()
    } else {
        format!("Ray-Traced on the CPU across {threads} threads")
    }
}

/// What the render runs on, for the log line.
fn backend_description(
    args: &RenderArgs,
    scene: &SceneState,
    gpu: &GpuBackend,
    threads: usize,
) -> String {
    if scene.engine.is_ray() {
        ray_backend_description(cfg!(feature = "gpu"), args.compute_mode, threads)
    } else {
        gpu.adapter_label().map_or_else(
            || format!("CPU across {threads} threads"),
            |label| format!("GPU: {label} (CPU fallback across {threads} threads if needed)"),
        )
    }
}

/// Traces `scene` and returns the summed radiance, or the reason it could not complete.
fn trace_scene(
    args: &RenderArgs,
    scene: &SceneState,
    gpu: &GpuBackend,
    cancel: &AtomicBool,
) -> Result<Vec<glam::Vec3>, String> {
    // Stone shadow and tray reflection are resolved once for the whole picture (the final
    // map). A scene whose shadow or mirror cannot be built is refused, not rendered without it.
    let tray = crate::assets::resolve_tray(scene, None, cancel)
        .map_err(|stop| stop.message().to_owned())?;
    if scene.engine.is_ray() {
        let mut out = vec![glam::Vec3::ZERO; args.width as usize * args.height as usize];
        return match render_core::whitted::trace(
            scene,
            tray.view(),
            (0, args.samples),
            args.threads,
            args.compute_mode != ComputeMode::OnlyCpu,
            cancel,
            &mut out,
        ) {
            render_core::whitted::TraceOutcome::Done => Ok(out),
            render_core::whitted::TraceOutcome::Cancelled => Err(CANCELLED.to_owned()),
            render_core::whitted::TraceOutcome::Refused(reason) => Err(format!(
                "Ray-Traced rendering could not complete the requested AA taps: {reason}"
            )),
        };
    }
    // The first GPU render after an install or an update compiles its shaders, which can take
    // a minute with nothing else to show; the watcher says so once, on standard error.
    let watching = args.compute_mode != ComputeMode::OnlyCpu && gpu.adapter_label().is_some();
    let mut lost = FrameSolveReport::default();
    // Nothing tells this command when the first sample is traced, so the line may come at any
    // time of the render.
    let sum = compile_hint::while_rendering(
        watching,
        &AtomicBool::new(false),
        &|line| eprintln!("{line}"),
        || {
            render_core::trace_samples_with_gpu_cancellable(
                gpu,
                scene,
                (0, args.samples),
                args.threads,
                cancel,
                (tray.view(), &mut lost),
            )
        },
    )
    .map_err(|stop| match stop {
        render_core::TraceStop::Cancelled => CANCELLED.to_owned(),
        render_core::TraceStop::Refused(reason) => reason,
    })?;
    if let Some(line) = solve_line(&lost) {
        eprintln!("{line}");
    }
    Ok(sum)
}

/// The line standard error gets after a trace that lost light to failed field solves.
fn solve_line(lost: &FrameSolveReport) -> Option<String> {
    (!lost.is_clean()).then(|| {
        format!(
            "note: {} pixel(s) are missing light because a crystal boundary solve failed",
            lost.pixel_count()
        )
    })
}

/// [`run_with_fault`] in the words of the command line (the tests' view of the run).
#[cfg(test)]
fn run_with_flag(args: &RenderArgs, cancel: &AtomicBool) -> Result<(), String> {
    run_with_fault(args, cancel).map_err(|fault| fault.cli_words())
}

/// The line standard error gets before a Ray-Traced trace: `note:` and the sentence naming what
/// the engine leaves out of `scene`; `None` for the Path-Traced engine or when nothing is left
/// out.
fn notice_line(scene: &SceneState) -> Option<String> {
    crate::jobs::ray_note(scene.engine, scene).map(|sentence| format!("note: {sentence}"))
}

fn run_with_fault(args: &RenderArgs, cancel: &AtomicBool) -> Result<(), RenderFault> {
    check_render_out(&args.out)?;
    check_render_params(args.width, args.height, args.samples)?;
    let scene = load_scene(args)?;
    // The output is opened before the trace, so an unusable folder or name is found now and not
    // after hours of work; the picture is moved into place only once it is complete.
    let target = png_out::PngTarget::open(&args.out)?;

    let gpu = match args.compute_mode {
        _ if scene.engine.is_ray() => GpuBackend::disabled(),
        ComputeMode::OnlyCpu => GpuBackend::disabled(),
        ComputeMode::Hybrid | ComputeMode::OnlyGpu => GpuBackend::acquire(),
    };
    let threads = render_core::effective_thread_count(args.threads);
    tracing::info!(
        "pleochroma-worker render: {}x{} @ {} spp -> {} ({})",
        args.width,
        args.height,
        args.samples,
        args.out.display(),
        backend_description(args, &scene, &gpu, threads)
    );

    if let Some(line) = notice_line(&scene) {
        eprintln!("{line}");
    }
    let sums = trace_scene(args, &scene, &gpu, cancel)?;
    let rgba = png_out::tonemap_to_rgba(args.width, args.height, args.samples, &sums);
    target.write(args.width, args.height, &rgba)?;

    tracing::info!("wrote {}", args.out.display());
    Ok(())
}
