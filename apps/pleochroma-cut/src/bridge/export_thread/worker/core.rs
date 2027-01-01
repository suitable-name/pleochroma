//! [`render_accumulation`]: the shared local/remote render core -- calibrates and runs
//! the local/remote concurrent phase and merges every engine's contribution exactly
//! once into a linear accumulation buffer, without writing anything to disk.

#[cfg(any(test, feature = "adaptive-sampling"))]
mod adaptive;
mod cache_writing;
#[cfg(test)]
mod calibration_tests;
#[cfg(test)]
mod cancel_split_tests;
#[cfg(test)]
mod cancel_tests;
#[cfg(all(test, feature = "gpu"))]
mod card_loss_tests;
#[cfg(test)]
mod decline_notice_tests;
mod frames;
mod lanes;
#[cfg(test)]
mod limit_note_tests;
mod notes;
mod shadow_steps;
mod share_end;
mod share_trace;
#[cfg(test)]
mod tray_note_tests;

#[cfg(any(test, feature = "adaptive-sampling"))]
pub(super) use adaptive::SweepLane;
use super::{
    taps::RenderTaps,
    types::{AccumulationCarry, AccumulationOutcome},
};
use crate::{
    bridge::{
        export_thread::{
            ExportProgress,
            batch::{
                ClaimSize, ExportCtx, HYBRID_MIN_SPP, LaneStop, MAX_LOCAL_CHUNK, PollHook, SharedLanes,
                calibrate_split_confirmed, local_chunk_size, run_local_batches,
            },
            cache_run::{self, CacheRun},
            params::{ComputeTarget, ExportParams},
            sample_cursor::SampleCursor,
            scene_snapshot::SceneSnapshot,
        },
        progress_note::ProgressNote,
    },
    settings::{LocalComputeTarget, WorkerSettings},
};
#[cfg(test)]
use crate::bridge::export_thread::batch::GpuProbe;
use cache_writing::while_writing_cache;
#[cfg(test)]
use cache_writing::writer_end;
use frames::{
    camera_of, frame_scene_of, gpu_scene_of, ray_finishes_of, ray_frame_of, ray_trace_of,
    upload_ray_frame, whitted_prep_of,
};
use glam::Vec3;
use lanes::{RenderJob, render_on_ctx};
use notes::{queue_tray_declines, told_tray_declines};
pub(in crate::bridge::export_thread) use share_end::LocalShareEnd;
use share_trace::trace_share;
use shadow_steps::ShadowSteps;
use pleochroma::{
    geometry::tool::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, build_plane_soa, environment::tray_shadow::TrayShadowOff,
            transport::PreparedMaterial,
        },
    },
    renderer::gpu_backend::{
        GpuBackend, GpuRouteDecline, scene_decline_with_tray_mirror,
        scene_decline_with_tray_shadow, scene_routes_to_gpu_with_tools,
    },
};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

/// What the scoped context of one render borrows: the frozen scene, the camera pose, the image
/// size, both independent GPU backends and the cancel flag.
#[derive(Clone, Copy)]
struct CtxBase<'a> {
    scene: &'a SceneSnapshot,
    /// The camera's `(yaw, pitch)`.
    pose: (f32, f32),
    /// The image's `(width, height)`.
    size: (u32, u32),
    gpu: &'a GpuBackend,
    ray_gpu: Option<&'a pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend>,
    cancel: &'a AtomicBool,
}

/// What a render adds to [`CtxBase`] when it may use the path cache or builds a stone shadow.
struct CtxTaps<'a> {
    /// `RenderTaps::path_cache` (path-traced engine) asks for the cache.
    cache: Option<&'a RenderTaps>,
    /// False for a render no local lane traces (remote only).
    build_shadow: bool,
    /// Receives the Final shadow build's fraction.
    shadow_progress: &'a mut dyn FnMut(f32),
    /// Receives what the cutter reads about a cache that was not kept whole.
    cache_end: &'a mut Option<String>,
}

/// Builds the scene/camera/environment context ([`ExportCtx`]) that one render's batches
/// share, and calls `f` with it. [`render_local_share`] uses the same context, so the camera
/// pose, environment and `GpuSceneRef` wiring cannot differ between local and remote lanes.
fn with_export_ctx<R>(base: CtxBase<'_>, f: impl FnOnce(Result<&ExportCtx<'_>, String>) -> R) -> R {
    with_export_ctx_taps(
        base,
        CtxTaps {
            cache: None,
            build_shadow: true,
            shadow_progress: &mut |_| {},
            cache_end: &mut None,
        },
        f,
    )
}

/// What the viewer's share keeps from one picture of a sweep to the next.
pub(in crate::bridge::export_thread) struct ShareCarry<'a> {
    pub hybrid_frac: &'a mut Option<f64>,
    pub ray_gpu: &'a mut Option<
        std::sync::Arc<pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend>,
    >,
    /// Final pictures in a row that this computer had no share of.
    pub without_share: &'a mut u32,
}

/// The Whitted GPU backend of a ray-engine render on this computer's GPU. It is acquired once
/// and kept in `slot` for the following frames. `None` for any other render.
fn ray_gpu_of(
    scene: &SceneSnapshot,
    local_compute: LocalComputeTarget,
    compute_target: ComputeTarget,
    slot: &mut Option<
        std::sync::Arc<pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend>,
    >,
) -> Option<std::sync::Arc<pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend>> {
    if scene.engine.is_ray()
        && local_compute != LocalComputeTarget::Cpu
        && compute_target != ComputeTarget::RemoteOnly
    {
        Some(std::sync::Arc::clone(slot.get_or_insert_with(
            || {
                std::sync::Arc::new(
                    pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend::acquire(),
                )
            },
        )))
    } else {
        None
    }
}

/// The taps for the path cache's decision, cloned because the render borrows `carry` mutably.
///
/// `None` when the cache was not asked for, when an earlier frame of the sweep refused a
/// one-shot cache (`AccumulationCarry::one_shot_cache_refused`), or when only a remote worker
/// traces: the path cache belongs to the local lane.
fn cache_taps_of(carry: &AccumulationCarry, compute_target: ComputeTarget) -> Option<RenderTaps> {
    (carry.taps.path_cache.is_some()
        && !carry.one_shot_cache_refused
        && !matches!(compute_target, ComputeTarget::RemoteOnly))
    .then(|| carry.taps.clone())
}

/// The adaptive branch of [`render_accumulation`]. With `carry.taps.adaptive` set, adaptive sampling
/// runs its own loop, and `Some` ends the render with its result (image, cancel or failure).
/// `None` lets the ordinary render follow, since no adaptive sampling was asked for.
#[cfg(any(test, feature = "adaptive-sampling"))]
fn render_adaptive_first(
    ctx: &ExportCtx<'_>,
    job: &RenderJob<'_>,
    local_compute: LocalComputeTarget,
    carry: &mut AccumulationCarry,
    progress: &std::cell::RefCell<impl FnMut(ExportProgress)>,
) -> Option<Result<super::types::Accumulation, AccumulationOutcome>> {
    let settings = carry.taps.adaptive?;
    Some(adaptive::render_adaptive_on_ctx(
        ctx,
        job,
        local_compute,
        settings,
        carry,
        &mut *progress.borrow_mut(),
    ))
}

/// The stone-shadow map of an export and the note that says why it has none.
///
/// `(build_shadow, cancel, progress)` are the build's switch, cancellation and progress sink. A
/// shadow that cannot apply (HDR, As Lit, ASET, a preset only the `physical-color` feature
/// offers) or cannot be built renders without it and says why in the note; only a cancel is an
/// error (its message), which stops the render.
fn resolve_stone_shadow(
    scene: &SceneSnapshot,
    environment: EnvironmentSource<'_>,
    material: &GemMaterial,
    (build_shadow, cancel, progress): (bool, &AtomicBool, &mut dyn FnMut(f32)),
) -> Result<
    (
        Option<std::sync::Arc<pleochroma::optics::raytracer::environment::TrayShadowMap>>,
        Option<&'static str>,
    ),
    String,
> {
    if !scene.tray.stone_shadow() {
        return Ok((None, None));
    }
    if !scene.stone_shadow_enabled() {
        return Ok((None, Some(TrayShadowOff::AsLit.message())));
    }
    if !scene.tray.stone_closed() {
        return Ok((None, Some(TrayShadowOff::DegenerateStone.message())));
    }
    match pleochroma::render_setup::stone_shadow_for(
        pleochroma::render_setup::StoneShadowRequest {
            enabled: build_shadow,
            environment,
            geom: StoneGeometry {
                planes: &scene.active_planes,
                tools: &scene.tools,
            },
            material,
            max_bounces: scene.max_bounces,
            quality: pleochroma::optics::raytracer::environment::TrayShadowQuality::Final,
        },
        cancel,
        progress,
    ) {
        Ok(map) => Ok((map, None)),
        Err(TrayShadowOff::Cancelled) => Err(TrayShadowOff::Cancelled.message().to_owned()),
        Err(reason) => Ok((None, Some(reason.message()))),
    }
}

/// The tray mirror of an export and the note that says why a requested reflection has none.
///
/// The plane is a few vertex reads, so it is resolved here for every render that asks for one,
/// local or remote (a remote-only render never uses it, the worker resolves its own). A
/// reflection that cannot apply (HDR, As Lit, ASET, a preset only the `physical-color` feature
/// offers, a degenerate stone) renders without it and says why; a reflection of `0` is no
/// request and no note.
fn resolve_tray_mirror(
    scene: &SceneSnapshot,
    environment: EnvironmentSource<'_>,
) -> (
    Option<pleochroma::optics::raytracer::environment::TrayMirror>,
    Option<&'static str>,
) {
    match pleochroma::render_setup::tray_mirror_for(
        scene.tray.reflection(),
        environment,
        StoneGeometry {
            planes: &scene.active_planes,
            tools: &scene.tools,
        },
    ) {
        Ok(mirror) => (mirror, None),
        Err(reason) => (None, Some(reason.message())),
    }
}

/// The backend the export's GPU lanes use: `gpu` when the scene routes to the GPU kernels (and,
/// with a stone shadow or tray mirror, the backend can sample it). Otherwise `no_gpu`, whose
/// every attempt declines. With it, the tray effects that alone keep the scene off a device
/// that exists.
fn gpu_for_scene<'a>(
    gpu: &'a GpuBackend,
    no_gpu: &'a GpuBackend,
    scene: &SceneSnapshot,
    traced: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> (&'a GpuBackend, Vec<GpuRouteDecline>) {
    let routes = scene_routes_to_gpu_with_tools(
        traced,
        StoneGeometry {
            planes: &scene.active_planes,
            tools: &scene.tools,
        },
        &scene.fluorescence,
        environment.lighting_preset().unwrap_or_default(),
    );
    let declines = [
        scene_decline_with_tray_shadow(environment, gpu.supports_tray_shadow()),
        scene_decline_with_tray_mirror(environment, gpu.supports_tray_mirror()),
    ];
    let backend = if routes && declines.iter().all(Option::is_none) {
        gpu
    } else {
        no_gpu
    };
    let has_device = gpu.adapter_label().is_some();
    (backend, told_tray_declines(has_device, routes, declines))
}

/// The tray of one render: the shadow map and the mirror its environment gets, and why a wanted
/// one is missing.
struct TrayLight {
    map: Option<std::sync::Arc<pleochroma::optics::raytracer::environment::TrayShadowMap>>,
    mirror: Option<pleochroma::optics::raytracer::environment::TrayMirror>,
    note: Option<ProgressNote>,
}

/// Resolves [`resolve_stone_shadow`] and [`resolve_tray_mirror`]; the shadow's reason comes
/// first in the note. Only a cancel is an error.
fn resolve_tray(
    scene: &SceneSnapshot,
    environment: EnvironmentSource<'_>,
    material: &GemMaterial,
    build: (bool, &AtomicBool, &mut dyn FnMut(f32)),
) -> Result<TrayLight, String> {
    let (map, shadow_note) = resolve_stone_shadow(scene, environment, material, build)?;
    let (mirror, mirror_note) = resolve_tray_mirror(scene, environment);
    let note = ProgressNote::joined(
        shadow_note.map(ProgressNote::new),
        mirror_note.map(ProgressNote::new),
    );
    Ok(TrayLight { map, mirror, note })
}

/// [`with_export_ctx`] for a render that may use the path cache. With `cache_taps` set
/// (`RenderTaps::path_cache`, path-traced engine) the context carries the chosen cache, or the
/// note saying why there is none. A persisting render fills its cache folder on a background
/// thread beside `f`. With `None` this is [`with_export_ctx`].
///
/// `build_shadow` is false for a render no local lane traces (remote only). `shadow_progress`
/// receives the Final build's fraction. A declined or failed shadow renders without it and
/// queues its reason as the context's note.
fn with_export_ctx_taps<R>(
    base: CtxBase<'_>,
    taps: CtxTaps<'_>,
    f: impl FnOnce(Result<&ExportCtx<'_>, String>) -> R,
) -> R {
    let CtxBase {
        scene,
        pose: (cam_yaw, cam_pitch),
        size: (width, height),
        gpu,
        ray_gpu,
        cancel,
    } = base;
    let CtxTaps {
        cache: cache_taps,
        build_shadow,
        shadow_progress,
        cache_end,
    } = taps;
    // The stone as it stands on the tray (the scene's Stone Pose; the scene itself is
    // untouched for the identity). The shadow, the mirror, the camera frame, the planes and tools
    // of every local lane, the path cache and the material all read this posed scene, with the
    // material and the finishes resolved first. A remote lane sends the original scene and its
    // pose, which the worker applies itself.
    let posed = scene.posed();
    let scene: &SceneSnapshot = &posed;
    let camera = match camera_of(scene, (cam_yaw, cam_pitch)) {
        Ok(camera) => camera,
        Err(error) => return f(Err(format!("The render's camera is not valid: {error}"))),
    };

    // A loaded HDR panorama (`SceneSnapshot::env_map`) replaces the analytic studio rig as
    // this render's environment, as in the live render loop. The GPU traces it like any other
    // environment and falls back to the CPU only on the generic per-frame decline.
    // The map turns with this call's camera yaw, as the live view turns it, and a viewer
    // lighting stays with this frame's camera.
    let environment = scene.lighting_for(&camera, cam_yaw);
    // The silk and play-of-color ride on the traced material, which the GPU kernels read too.
    let traced = scene.traced_material();
    // Prepared once for every CPU batch of this call; a material the preparation refuses ends
    // the render with the typed reason instead of reaching a tracer.
    let prepared = match prepare_traced_material(&traced) {
        Ok(prepared) => prepared,
        Err(message) => return f(Err(message)),
    };
    // A shadow that cannot apply (HDR, As Lit, ASET, a UV lamp) or cannot be built renders
    // without it and says why in the note. Only a cancel stops the render. A remote-only render
    // builds no local map: the worker builds its own.
    // The tray reflection is resolved from the plain lighting and attached with the shadow map.
    let build = (build_shadow, cancel, shadow_progress);
    let tray = match resolve_tray(scene, environment, &traced, build) {
        Ok(tray) => tray,
        Err(message) => return f(Err(message)),
    };
    let environment = environment
        .with_tray_shadow(tray.map.as_deref())
        .with_tray_mirror(tray.mirror);
    let gpu_scene = gpu_scene_of(scene, &camera, (width, height), &traced, environment);
    // Shared by every batch of this call (via `ExportCtx::gpu_retired`), so a GPU-thread panic
    // retires the backend for the rest of the call (see `batch::hybrid_batch`). Per call, not
    // in `AccumulationCarry`, so each frame of a sweep retries the GPU.
    let gpu_retired = AtomicBool::new(false);
    // A scene the GPU cannot trace (fluorescence, a UV lamp, too many tools) is the CPU
    // tracer's alone. A backend with no device makes every GPU attempt decline, and each batch
    // then traces its full share on the CPU.
    let no_gpu = GpuBackend::disabled();
    // The facet surfaces ride to the GPU kernels with every request (`ExportCtx::try_gpu`)
    // and to the CPU tracer in `render_batch`.
    let facet_surfaces = scene.facet_surfaces();
    let surface = scene.surface_scene(&facet_surfaces);
    let (gpu, tray_declines) = gpu_for_scene(gpu, &no_gpu, scene, &traced, environment);
    let ray_finishes = ray_finishes_of(scene, surface);
    let ray_frame = ray_frame_of(scene, &camera, (width, height), environment, &ray_finishes);
    let ray_prep = match whitted_prep_of(scene, &ray_frame) {
        Ok(prep) => prep,
        Err(reason) => return f(Err(reason)),
    };
    let ray_soa = ray_prep
        .as_ref()
        .map(|_| build_plane_soa(&scene.active_planes));
    // The frozen frame owns these uploads until all local and remote claims finish. A decline
    // means CPU for this frame; the next frame may use the backend again.
    let ray_uploaded = upload_ray_frame(ray_gpu, ray_prep.as_ref(), &ray_frame, scene, cancel);
    // The path cache (guide section 8) is built only for a path-traced render that asked for it.
    // It is built from the GPU scene's own fields, so it sees the same stone, material and light
    // as every batch.
    let cache_frame = frame_scene_of(scene, &camera, (width, height), &traced, environment);
    let cache_taps = cache_taps.filter(|taps| taps.path_cache.is_some() && !scene.engine.is_ray());
    let cache_soa = cache_taps.map(|_| build_plane_soa(&scene.active_planes));
    let choice = cache_run::choose(
        cache_taps.zip(cache_soa.as_ref()),
        &cache_frame,
        scene,
        surface,
        gpu.path_cache_shared_memory(),
        &prepared,
    );
    let cache_note = ProgressNote::joined(tray.note, choice.note.map(ProgressNote::new));
    let chosen = choice.chosen;
    let gpu_cache = chosen
        .as_ref()
        .and_then(|chosen| cache_run::gpu_cache(gpu, &chosen.frame, &chosen.placement));
    let path_cache = chosen
        .as_ref()
        .zip(cache_soa.as_ref())
        .map(|(chosen, soa)| CacheRun::new(&chosen.frame, gpu_cache, &cache_frame, soa));
    let ctx = ExportCtx {
        width,
        height,
        camera: &camera,
        scene,
        prepared,
        gpu,
        gpu_scene: &gpu_scene,
        tray_declines,
        surface,
        gpu_retired: &gpu_retired,
        ray: ray_trace_of(&ray_frame, ray_prep.as_ref(), ray_soa.as_ref()),
        ray_gpu: ray_gpu.zip(ray_uploaded.as_ref()),
        path_cache,
        cache_note: Mutex::new(cache_note),
        cache_not_kept: choice.not_kept,
        lost_light: AtomicBool::new(false),
        lost_light_waiting: AtomicBool::new(false),
        polls: PollHook::default(),
        #[cfg(test)]
        gpu_probe: GpuProbe::default(),
    };
    // A render that keeps its cache fills the folder on a background thread while it renders;
    // the writer is joined before the context goes away.
    let work = choice
        .persist
        .zip(chosen.as_ref().map(|chosen| &chosen.frame));
    while_writing_cache(work, cancel, cache_end, || f(Ok(&ctx)))
}

/// Prepares the traced material for every CPU batch of one render; the error text is the
/// message the render ends with when the preparation refuses the material.
pub(super) fn prepare_traced_material(
    traced: &GemMaterial,
) -> Result<PreparedMaterial<'_>, String> {
    PreparedMaterial::try_new(traced)
        .map_err(|error| {
            format!(
                "The material \"{}\" cannot be rendered: {error}.",
                traced.name
            )
        })
}

/// One render's own identity: the frozen scene, the camera pose `(yaw, pitch)`, the output
/// parameters, this computer's GPU backend and the local compute choice.
///
/// [`render_accumulation`], [`render_local_share`] and
/// [`super::final_picture::render_image_rgba`] all take it, so the three describe the same frame
/// the same way.
#[derive(Clone, Copy)]
pub struct RenderSetup<'a> {
    pub scene: &'a SceneSnapshot,
    /// The camera's `(yaw, pitch)`. It is separate from `scene`'s stored pose, so a caller
    /// sweeping the camera over many calls against one `scene` passes each call's own pose.
    pub pose: (f32, f32),
    pub params: ExportParams,
    pub gpu: &'a GpuBackend,
    pub local_compute: LocalComputeTarget,
}

/// Renders `scene` from the camera pose `(cam_yaw, cam_pitch)` into a linear accumulation buffer.
///
/// It traces `params.samples_per_pixel` samples per pixel in small batches, so progress is
/// reported and cancellation checked between batches. There is no tone-mapping or disk I/O: see
/// [`super::export::run_export_tapped`] for the still-image wrapper that adds both.
///
/// `cam_yaw`/`cam_pitch` are separate from `scene`'s stored pose, so a caller sweeping the
/// camera over many calls against one `scene` (the tilt video, one call per angle) passes each
/// call's own pose. This is the one place where the local `Camera` and the remote `SceneState`
/// get their pose, so local, GPU and remote engines always trace the same frame.
///
/// `gpu` and `carry` are owned by the caller, so a multi-frame caller reuses the same
/// [`GpuBackend`] and [`AccumulationCarry`] instead of re-acquiring the adapter and re-probing
/// the remote on every frame.
///
/// # Local and remote share one claim point
///
/// `compute_target` and `worker` add the remote endpoint next to the CPU/GPU hybrid split.
/// Remote samples are claimed from the same [`SampleCursor`] as the local lanes, for the whole
/// concurrent phase. A shared atomic claim point never leaves an engine with a fixed slice
/// that runs out early. `ComputeTarget::LocalOnly` skips every remote code path, so its output
/// is identical to a purely local render.
///
/// Remote is dispatched as a sequence of chunk requests sized to a target duration (see
/// `ChunkPolicy::EXPORT`). If a chunk's connection drops partway, the samples it
/// completed are its valid prefix. The unfinished remainder goes back to the shared cursor for
/// the local lanes (`ComputeTarget::Both`). With `RemoteOnly`, which has no local lane, the
/// remote lane sends it again; `REMOTE_ONLY_ATTEMPTS` failures in a row, or a refusal that
/// cannot change, fail the render.
pub fn render_accumulation(
    setup: RenderSetup<'_>,
    compute_target: ComputeTarget,
    worker: Option<&WorkerSettings>,
    carry: &mut AccumulationCarry,
    cancel: &AtomicBool,
    report_progress: impl FnMut(ExportProgress),
) -> AccumulationOutcome {
    let RenderSetup {
        scene,
        pose: (cam_yaw, cam_pitch),
        params,
        gpu,
        local_compute,
    } = setup;
    // `max_bounces` is not used here: `scene.max_bounces` is already the resolved cap, set
    // right after `SceneSnapshot::capture`. `ExportParams::max_bounces` only validates the
    // dialog's choice with the other parameters.
    let ExportParams {
        width,
        height,
        samples_per_pixel,
        ..
    } = params;
    let job = RenderJob {
        scene,
        cam_yaw,
        cam_pitch,
        width,
        height,
        samples_per_pixel,
        sample_offset: carry.taps.sample_offset,
        compute_target,
        worker,
        cancel,
    };

    if scene.engine.is_ray() && cancel.load(Ordering::Acquire) {
        return AccumulationOutcome::Cancelled;
    }
    let ray_gpu = ray_gpu_of(scene, local_compute, compute_target, &mut carry.ray_gpu);
    let cache_taps = cache_taps_of(carry, compute_target);
    // The shadow build and the render share one progress sink; the build finishes before the
    // render's closure runs, so the cell is never borrowed twice at once.
    let progress = std::cell::RefCell::new(report_progress);
    let shadow = std::cell::RefCell::new(ShadowSteps::default());
    // A remote-only render builds no local map: the worker builds its own.
    let build_shadow = compute_target != ComputeTarget::RemoteOnly;
    let mut cache_end = None;
    let shadow_step = |fraction: f32| {
        if let Some(message) = shadow.borrow_mut().step(fraction) {
            (*progress.borrow_mut())(message);
        }
    };
    if build_shadow && scene.stone_shadow_enabled() {
        shadow_step(0.0);
    }
    let rendered = with_export_ctx_taps(
        CtxBase {
            scene,
            pose: (cam_yaw, cam_pitch),
            size: (width, height),
            gpu,
            ray_gpu: ray_gpu.as_deref(),
            cancel,
        },
        CtxTaps {
            cache: cache_taps.as_ref(),
            build_shadow,
            shadow_progress: &mut |fraction| shadow_step(fraction),
            cache_end: &mut cache_end,
        },
        |ctx| {
            // Every end of the build closes the stage, also a refused or cancelled one.
            if let Some(end) = shadow.borrow_mut().finish() {
                (*progress.borrow_mut())(end);
            }
            if (scene.engine.is_ray() || scene.stone_shadow_enabled())
                && cancel.load(Ordering::Acquire)
            {
                return Err(AccumulationOutcome::Cancelled);
            }
            let ctx = ctx.map_err(AccumulationOutcome::Failed)?;
            // A path cache asked for without being kept is refused with one note. Later frames
            // of the sweep skip the decision.
            if ctx.cache_not_kept {
                carry.one_shot_cache_refused = true;
            }
            // Say when only the graphics card's missing tray support sends this picture to the
            // CPU.
            if local_compute != LocalComputeTarget::Cpu
                && compute_target != ComputeTarget::RemoteOnly
                && !scene.engine.is_ray()
            {
                queue_tray_declines(ctx, &ctx.tray_declines);
            }
            // Adaptive sampling is its own loop and never reaches the remote probing or the
            // shared claim cursor.
            #[cfg(any(test, feature = "adaptive-sampling"))]
            {
                if let Some(early) =
                    render_adaptive_first(ctx, &job, local_compute, carry, &progress)
                {
                    return early;
                }
            }
            render_on_ctx(ctx, &job, local_compute, carry, &mut *progress.borrow_mut())
        },
    );
    match rendered {
        Ok(done) => {
            // Only a finished picture says what became of its cache.
            if let Some(note) = cache_end {
                (*progress.borrow_mut())(ExportProgress::Note(note));
            }
            AccumulationOutcome::Completed(done)
        }
        Err(early) => early,
    }
}

/// Traces absolute samples `[first, first + samples)` of `scene` with this computer's local
/// lanes only (CPU, or CPU+GPU under `LocalComputeTarget::CpuGpu`), and no remote lane. It is
/// the viewer's share of a final-picture export that reserved this tail. It runs beside the
/// server's `FinalImageRequest` (see `worker::final_picture::final_picture`).
///
/// Returns [`LocalShareEnd::Done`] with exactly `samples` samples per pixel: a `width * height`
/// radiance sum, not yet divided by `samples`, ready to upload as one `CONTRIBUTION`; else why
/// there is none.
///
/// `done` is updated after every batch (relative to `first`), so a polling caller can report
/// combined progress. `kept` holds the carried split estimate, read and written back, and the
/// Ray-Traced backend of the sweep.
///
/// Sample identity matches the server: `run_local_batches` and the worker's tracer derive each
/// sample's stratification from the absolute pixel and sample index. A tail traced on either
/// side gives the same bits.
pub(in crate::bridge::export_thread) fn render_local_share(
    setup: RenderSetup<'_>,
    first: u32,
    samples: u32,
    kept: &mut ShareCarry<'_>,
    stop: &AtomicBool,
    done: &AtomicU32,
    // Set to whether this share lost light to a failed solve; the share has no progress
    // channel of its own to carry it.
    lost_light: &mut bool,
) -> LocalShareEnd {
    let RenderSetup {
        scene,
        pose,
        params,
        gpu,
        local_compute,
    } = setup;
    let ExportParams { width, height, .. } = params;

    if scene.engine.is_ray() && stop.load(Ordering::Acquire) {
        return LocalShareEnd::Stopped;
    }
    let ray_gpu = ray_gpu_of(scene, local_compute, ComputeTarget::Both, kept.ray_gpu);
    with_export_ctx(
        CtxBase {
            scene,
            pose,
            size: (width, height),
            gpu,
            ray_gpu: ray_gpu.as_deref(),
            cancel: stop,
        },
        |ctx| match ctx {
            Ok(ctx) => trace_share(
                ctx,
                (first, samples),
                local_compute,
                kept.hybrid_frac,
                (stop, done),
                lost_light,
            ),
            Err(reason) => LocalShareEnd::refused(reason, stop.load(Ordering::Acquire)),
        },
    )
}

#[cfg(test)]
mod prepared_ray_tests;

#[cfg(all(test, not(feature = "adaptive-sampling")))]
mod adaptive_off_tests;
