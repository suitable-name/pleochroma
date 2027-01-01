//! Converting between the live app's render types and the frozen job file.
//!
//! A job stores the scene as the remote wire's `SceneState` (the one serializable
//! description of a scene the program already has), the HDR map as a file path plus hash,
//! and the compute choices as small serde enums. This module is the only place those are
//! mapped to and from `SceneSnapshot`, `RemoteSelection`, `ColorSpace` and
//! `LocalComputeTarget`, so the mapping cannot drift between the queue and the CLI.

#[cfg(test)]
use crate::bridge::export_thread::scene_state_for_job_with;
use crate::{
    bridge::{
        export_thread::{
            ComputeTarget, ExportParams, RemoteSelection, SceneSnapshot, TrayOptions,
            facet_finishes_for, scene_state_for_job,
        },
        remote::hdr_asset,
    },
    gui::tilt::video_export::{
        metrics::{Metric, MetricCurves, MetricSelection},
        run::VideoExportRequest,
    },
    settings::{ExportTransfer, LocalComputeTarget, WorkerSettings},
};
#[cfg(feature = "adaptive-sampling")]
use pleochroma::renderer::adaptive::{NoiseMetric, TARGET_NOISE_PRESETS};
use pleochroma::{
    color::ColorSpace,
    render_setup::StonePose,
    renderer::{
        accel::{PathCacheSettings, RenderAccel},
        adaptive::AdaptiveSettings,
        env_map::EnvironmentMap,
    },
};
use pleochroma_net::{SceneState, messages::hash_hex};
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobColorSpace, JobKind, LocalEngines, RenderJobFile, StillJob,
    TiltVideoJob, TransferChoice,
    job::{
        DesignInfo, HdrSource, JobCompute, MetricCurvesData, OverlaySelection,
        TILT_CURVES_FIGURE_MODEL, new_job_token,
    },
    paths::path_text,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The words a job's detail line adds when adaptive sampling is on, with the leading separator:
/// ` · adaptive (Standard)`, naming the "Target Noise" entry the settings match, or `Custom` for
/// a target that is none of them (a job file written by hand or by the command line). Empty when
/// adaptive sampling is off, so the line of an ordinary job is what it was.
#[cfg(feature = "adaptive-sampling")]
#[must_use]
pub fn adaptive_detail(adaptive: Option<&AdaptiveSettings>) -> String {
    let Some(settings) = adaptive else {
        return String::new();
    };
    let name = if settings.metric == NoiseMetric::RelativeLstar {
        TARGET_NOISE_PRESETS
            .iter()
            .find(|(_, target)| target.to_bits() == settings.target_noise.to_bits())
            .map(|(label, _)| *label)
    } else {
        None
    };
    format!(" \u{b7} adaptive ({})", name.unwrap_or("Custom"))
}

/// Without the `adaptive-sampling` feature a build renders no adaptive pass, so the detail line
/// never names it: always empty (a job file that asks for adaptive sampling renders without it).
#[cfg(not(feature = "adaptive-sampling"))]
#[must_use]
pub const fn adaptive_detail(_adaptive: Option<&AdaptiveSettings>) -> String {
    String::new()
}

/// The words a job's detail line adds when the path cache is on, with the leading separator:
/// ` · path cache`. Empty when it is off, so the line of an ordinary job is what it was.
#[must_use]
pub fn path_cache_detail(path_cache: Option<&PathCacheSettings>) -> String {
    path_cache.map_or_else(String::new, |_| " \u{b7} path cache".to_string())
}

/// The words a job's detail line adds when the stone is posed, with the leading separator:
/// ` \u{b7} Stone Pose: tilt 90\u{b0}, turn 30\u{b0}, spin 0\u{b0}`. Empty for the stone as
/// designed, so the line of an ordinary job is what it was.
#[must_use]
pub fn stone_pose_detail(pose: StonePose) -> String {
    if pose.is_identity() {
        return String::new();
    }
    format!(
        " \u{b7} Stone Pose: tilt {:.0}\u{b0}, turn {:.0}\u{b0}, spin {:.0}\u{b0}",
        pose.tilt_deg, pose.turn_deg, pose.spin_deg
    )
}

/// The job color space for `cs`.
///
/// # Errors
///
/// `AcesCg`, which a job cannot hold: it is scene-linear, and 8 bits per channel would
/// band badly. The export dialog never offers it either.
pub fn job_color_space(cs: ColorSpace) -> Result<JobColorSpace, String> {
    match cs {
        ColorSpace::Srgb => Ok(JobColorSpace::Srgb),
        ColorSpace::DisplayP3 => Ok(JobColorSpace::DisplayP3),
        ColorSpace::Rec2020 => Ok(JobColorSpace::Rec2020),
        ColorSpace::AcesCg => Err("ACEScg cannot be saved in an 8-bit picture.".to_string()),
    }
}

/// The renderer's color space for a job color space.
pub const fn color_space_of(cs: JobColorSpace) -> ColorSpace {
    match cs {
        JobColorSpace::Srgb => ColorSpace::Srgb,
        JobColorSpace::DisplayP3 => ColorSpace::DisplayP3,
        JobColorSpace::Rec2020 => ColorSpace::Rec2020,
    }
}

/// The app's local compute setting for the engines a command line asked for.
pub const fn local_target_of(engines: LocalEngines) -> LocalComputeTarget {
    match engines {
        LocalEngines::Cpu => LocalComputeTarget::Cpu,
        LocalEngines::CpuGpu => LocalComputeTarget::CpuGpu,
        LocalEngines::Gpu => LocalComputeTarget::Gpu,
    }
}

/// The engines for the app's local compute setting.
pub const fn engines_of(target: LocalComputeTarget) -> LocalEngines {
    match target {
        LocalComputeTarget::Cpu => LocalEngines::Cpu,
        LocalComputeTarget::CpuGpu => LocalEngines::CpuGpu,
        LocalComputeTarget::Gpu => LocalEngines::Gpu,
    }
}

/// The compute choices a remote selection holds, as a job freezes them.
pub const fn job_compute(remote: &RemoteSelection) -> JobCompute {
    JobCompute {
        target: match remote.compute_target {
            ComputeTarget::LocalOnly => ComputeChoice::Local,
            ComputeTarget::RemoteOnly => ComputeChoice::Remote,
            ComputeTarget::Both => ComputeChoice::Both,
        },
        transfer: match remote.transfer {
            ExportTransfer::FullData => TransferChoice::FullData,
            ExportTransfer::FinalPicture => TransferChoice::FinalPicture,
        },
        contribute_local: remote.contribute_local,
    }
}

/// The remote selection for a job's compute choices and the worker to use now.
///
/// The worker is not part of a job (it is machine configuration): the app reads it from
/// its settings when the job runs, the command line from its flags.
pub const fn remote_selection(
    compute: JobCompute,
    worker: Option<WorkerSettings>,
) -> RemoteSelection {
    RemoteSelection {
        compute_target: match compute.target {
            ComputeChoice::Local => ComputeTarget::LocalOnly,
            ComputeChoice::Remote => ComputeTarget::RemoteOnly,
            ComputeChoice::Both => ComputeTarget::Both,
        },
        worker,
        transfer: match compute.transfer {
            TransferChoice::FullData => ExportTransfer::FullData,
            TransferChoice::FinalPicture => ExportTransfer::FinalPicture,
        },
        contribute_local: compute.contribute_local,
    }
}

/// The HDR map file and hash a snapshot is lit by, `None` for the studio rig.
///
/// # Errors
///
/// A map that was not loaded from a file (built in memory) has no path to store.
pub fn hdr_source(snapshot: &SceneSnapshot) -> Result<Option<HdrSource>, String> {
    let Some(map) = &snapshot.env_map else {
        return Ok(None);
    };
    let asset = hdr_asset::asset_for(map).ok_or_else(|| {
        "This lighting uses an HDR map that was not loaded from a file, so it cannot be \
         saved in a job."
            .to_string()
    })?;
    Ok(Some(HdrSource {
        path: path_text(asset.path())?,
        sha256_hex: hash_hex(asset.content_hash()),
    }))
}

/// The serializable scene for `snapshot` at `width x height`, at the snapshot's camera.
pub fn scene_from_snapshot(snapshot: &SceneSnapshot, width: u32, height: u32) -> SceneState {
    scene_state_for_job(snapshot, width, height)
}

/// [`scene_from_snapshot`] for the scene's `estimator` instead of the process default.
#[cfg(test)]
pub fn scene_from_snapshot_with(
    snapshot: &SceneSnapshot,
    width: u32,
    height: u32,
    estimator: pleochroma::optics::raytracer::Estimator,
) -> SceneState {
    scene_state_for_job_with(snapshot, width, height, estimator)
}

/// The snapshot a job's scene describes, built field by field so it matches what
/// `SceneSnapshot::capture_finished` made it from. The scene holds neither color zones nor
/// diagnostics; a whole job goes through [`snapshot_from_job`], which puts them back. The
/// lighting is the stored one, also one that this build does not offer for a new picture.
///
/// `env_map` is the decoded HDR map (see [`load_hdr`]) when the scene is lit by one.
pub fn snapshot_from_scene(
    scene: &SceneState,
    env_map: Option<Arc<EnvironmentMap>>,
) -> SceneSnapshot {
    let active_planes = scene.planes.clone();
    // Resolved once for the job's scene, as `capture_finished` does for a live one.
    let tray = TrayOptions::of(
        scene.stone_shadow,
        scene.tray_reflection,
        &active_planes,
        &scene.tools,
    );
    let facet_finishes = facet_finishes_for(
        &active_planes,
        &scene.frosted_planes,
        scene.girdle_frosted,
    );
    SceneSnapshot {
        engine: scene.engine,
        optical_diagnostics: None,
        yaw: scene.yaw,
        camera_roll: scene.camera_roll,
        // A job stored before the pan existed reads centred (`SceneState`'s serde default).
        camera_pan: scene.camera_pan,
        // The Stone Pose of the job's scene (identity for a job written before it existed).
        stone_pose: StonePose::from_array(scene.stone_pose),
        pitch: scene.pitch,
        distance: scene.distance,
        light_yaw: scene.light_yaw,
        light_pitch: scene.light_pitch,
        material: scene.material.clone(),
        lighting_preset: scene.lighting_preset,
        max_bounces: scene.max_bounces,
        exposure: scene.exposure,
        backdrop: scene.backdrop,
        surface_glare: scene.surface_glare,
        active_planes,
        tools: scene.tools.clone(),
        fluorescence: Arc::new(scene.fluorescence.clone()),
        head_shadow_deg: scene.head_shadow_deg,
        tray,
        facet_finishes,
        env_map,
        // The map's yaw and follow switch as stored with the job (the default for a studio job).
        hdr_orientation: scene.hdr_orientation,
        // The stone's render physics as stored with the job, machine included.
        effects: scene.effects.clone(),
    }
}

/// The snapshot a whole job describes: [`snapshot_from_scene`] of its scene, with the color
/// zones and the diagnostics the job file holds. The zones ([`RenderJobFile::zoning`]) go back
/// on the material, where the scene itself cannot carry them. The scene's material never holds zones of its own (a job
/// that does is refused by `validate`), so the command line moves the zones it sets in memory
/// into the job's own field, like every other writer.
///
/// This is the one place a job becomes a renderable scene, for the queue, the command line and
/// every script made from the queue alike.
pub fn snapshot_from_job(
    job: &RenderJobFile,
    env_map: Option<Arc<EnvironmentMap>>,
) -> SceneSnapshot {
    let mut snapshot = snapshot_from_scene(&job.scene, env_map);
    snapshot.material.zoning.clone_from(&job.zoning);
    snapshot.optical_diagnostics = job.optical_diagnostics.map(diagnostic_presentation);
    snapshot
}

/// Loads the HDR map a job names, checking it is still the file the job was made with.
///
/// `base_dir` is the folder relative paths in the job resolve against. Loading registers
/// the map as a protocol asset, so a remote worker that asks for it can be sent its bytes.
///
/// # Errors
///
/// `FailureKind::Input` with one plain sentence when the file is missing, changed since
/// the job was added, or cannot be decoded.
pub fn load_hdr(
    job: &RenderJobFile,
    base_dir: &Path,
) -> Result<Option<Arc<EnvironmentMap>>, (FailureKind, String)> {
    let (Some(source), Some(path)) = (&job.hdr, job.hdr_path(base_dir)) else {
        return Ok(None);
    };
    hdr_asset::load_verified_hdr_file(&path, Some(&source.sha256_hex))
        .map(|(map, _)| Some(map))
        .map_err(|error| (FailureKind::Input, error))
}

/// Everything `build_still_job` freezes for one picture.
pub struct StillJobInputs<'a> {
    /// The finished stone, material and lighting, already carrying the export's bounce cap
    /// and the preset overlay.
    pub scene: &'a SceneSnapshot,
    /// Size, samples per pixel and bounce cap.
    pub params: ExportParams,
    /// The color space of the PNG.
    pub color_space: ColorSpace,
    /// The compute choices (the remote endpoint is read when the job runs).
    pub remote: &'a RemoteSelection,
    /// Where the PNG goes.
    pub output: &'a Path,
    /// The one-line name shown in the job list.
    pub label: String,
    /// Where the design came from.
    pub design: DesignInfo,
    /// The lighting preset this picture was added with, empty for the current view.
    pub preset_label: String,
    /// The export dialog's "Adaptive Sampling" choice; `None` freezes the ordinary job.
    pub adaptive: Option<AdaptiveSettings>,
    /// The export dialog's "Path Cache" choice (`persist` = "Keep for Re-Renders"); `None`
    /// freezes the ordinary job.
    pub path_cache: Option<PathCacheSettings>,
}

/// Freezes one still picture as a job.
///
/// # Errors
///
/// An HDR map with no file, a color space a job cannot hold, or a value the job rules
/// refuse.
pub fn build_still_job(inputs: &StillJobInputs<'_>, now: i64) -> Result<RenderJobFile, String> {
    let color_space = job_color_space(inputs.color_space)?;
    let hdr = hdr_source(inputs.scene)?;
    let output = path_text(inputs.output)?;
    let mut scene = scene_from_snapshot(inputs.scene, inputs.params.width, inputs.params.height);
    scene.max_bounces = inputs.params.max_bounces;
    scene.engine = inputs.params.engine;
    let mut job = RenderJobFile {
        engine: inputs.params.engine,
        optical_diagnostics: inputs.scene.optical_diagnostics.map(job_diagnostics),
        zoning: None,
        format: 0,
        token: new_job_token(),
        label: inputs.label.clone(),
        created_at: now,
        design: inputs.design.clone(),
        scene,
        // `scene.backdrop` is the resolved tray radiance (`SceneSnapshot::backdrop`).
        scene_backdrop_model: pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY,
        hdr,
        compute: job_compute_for_engine(inputs.remote, inputs.params.engine),
        output,
        kind: JobKind::Still(StillJob {
            samples_per_pixel: inputs.params.samples_per_pixel,
            color_space,
            preset_label: inputs.preset_label.clone(),
            accel: RenderAccel {
                adaptive: inputs.adaptive,
                path_cache: inputs.path_cache,
            },
        }),
    };
    // The stone's color zones leave the scene's material (the wire form cannot hold them) for
    // the job's own field, which makes the job format 5.
    job.move_scene_zoning_to_file();
    freeze_scene_for_file(&mut job)?;
    job.format = pleochroma_render_jobs::job::format_for(&job);
    job.validate().map_err(|e| e.to_string())?;
    Ok(job)
}

/// What a job's scene needs so that the file holds it: the inclusions the material carries go
/// to the effects record that already holds them, the Ray options of a Path-Traced job take
/// their one canonical value, and a Stone Shadow or Tray Reflection the lighting cannot apply
/// is left out. The choice itself stays with whoever made it (the Render tab, a stored view).
/// Every writer of a job calls this before it stamps the format.
///
/// # Errors
///
/// A sentence when the material's inclusions are not carried by the effects.
pub(super) fn freeze_scene_for_file(job: &mut RenderJobFile) -> Result<(), String> {
    job.move_material_inclusions_to_effects()
        .map_err(|error| error.to_string())?;
    job.normalise_engine();
    job.normalise_tray_scope();
    Ok(())
}

/// Freezes one tilt video as a job. The output is the frame folder, which is not created.
///
/// The metric curves are stored only when an overlay is selected. The stone shadow and the tray
/// reflection are whatever the request's scene draws (the video's own switches decided them,
/// `video_export::frames::apply_tray_effects`), so the frozen scene carries them like a still's
/// and the job format follows (3 with the shadow, 4 with the reflection). A job without them is
/// the file it always was.
///
/// # Errors
///
/// An HDR map with no file, a color space a job cannot hold, or a value the job rules
/// refuse.
pub fn build_video_job(
    request: &VideoExportRequest,
    label: String,
    design: DesignInfo,
    video_name: String,
    now: i64,
) -> Result<RenderJobFile, String> {
    let color_space = job_color_space(request.color_space)?;
    let hdr = hdr_source(&request.scene)?;
    let scene = scene_from_snapshot(&request.scene, request.width, request.height);
    let total_frames = u32::try_from(request.total_frames)
        .map_err(|_| "The tilt video has too many frames.".to_string())?;
    let overlay =
        OverlaySelection::from_flags(Metric::ALL.map(|metric| request.selection.contains(metric)));
    let freeze = |curves: &MetricCurves| MetricCurvesData {
        brilliance: curves.brilliance.clone(),
        windowing: curves.windowing.clone(),
        extinction: curves.extinction.clone(),
    };
    // One set per axis.
    let all_curves: Vec<MetricCurvesData> = if request.selection.count() > 0 {
        request.curves.iter().map(freeze).collect()
    } else {
        Vec::new()
    };
    // Sets, and their absence, are stamped with the model the jobs are drawn with.
    let curves_model = TILT_CURVES_FIGURE_MODEL;
    let mut axes = request.axes.iter().map(|&axis| {
        u32::try_from(axis).map_err(|_| format!("The tilt axis {axis} does not exist."))
    });
    let axis_index = axes.next().unwrap_or(Ok(0))?;
    let more_axes = axes.collect::<Result<Vec<u32>, String>>()?;
    let output = path_text(&request.out_dir)?;
    let mut video = TiltVideoJob {
        axis_index,
        more_axes,
        start_deg: request.start_deg,
        end_deg: request.end_deg,
        step_deg: request.step_deg,
        total_frames,
        fps: request.fps,
        samples_per_pixel: request.samples_per_pixel,
        color_space,
        overlay,
        curves: None,
        more_curves: Vec::new(),
        curves_model,
        keep_frames: request.keep_frames,
        video_name,
        accel: RenderAccel {
            adaptive: request.adaptive,
            path_cache: request.path_cache,
        },
        // "Keep Path Cache for This Video": the frames' caches reach the disk.
        keep_path_cache: request.path_cache.is_some_and(|cache| cache.persist),
    };
    video.set_curves(all_curves, curves_model);
    let mut job = RenderJobFile {
        engine: request.scene.engine,
        optical_diagnostics: request.scene.optical_diagnostics.map(job_diagnostics),
        zoning: None,
        format: 0,
        token: new_job_token(),
        label,
        created_at: now,
        design,
        scene,
        // `scene.backdrop` is the resolved tray radiance (`SceneSnapshot::backdrop`).
        scene_backdrop_model: pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY,
        hdr,
        compute: job_compute_for_engine(&request.remote, request.scene.engine),
        output,
        kind: JobKind::TiltVideo(video),
    };
    job.move_scene_zoning_to_file();
    freeze_scene_for_file(&mut job)?;
    job.format = pleochroma_render_jobs::job::format_for(&job);
    job.validate().map_err(|e| e.to_string())?;
    Ok(job)
}

/// The frame loop's request for a tilt video job.
///
/// `scene` is the job's scene rebuilt by [`snapshot_from_job`]; `out_dir` is the
/// resolved frame folder; `remote` and `local_compute` are the machine's choices now.
pub fn video_request_from_job(
    job: &RenderJobFile,
    video: &TiltVideoJob,
    scene: SceneSnapshot,
    out_dir: PathBuf,
    remote: RemoteSelection,
    local_compute: LocalComputeTarget,
) -> VideoExportRequest {
    let selection = MetricSelection::of(
        Metric::ALL
            .into_iter()
            .zip(video.overlay.flags())
            .filter(|&(_, shown)| shown)
            .map(|(metric, _)| metric),
    );
    // The curves are read only for a selected overlay, and a job with one always holds them,
    // one set per axis.
    let curves = video
        .curves
        .iter()
        .chain(&video.more_curves)
        .map(|curves| MetricCurves {
            brilliance: curves.brilliance.clone(),
            windowing: curves.windowing.clone(),
            extinction: curves.extinction.clone(),
        })
        .collect();
    VideoExportRequest {
        scene,
        axes: video.axes_iter().map(|axis| axis as usize).collect(),
        start_deg: video.start_deg,
        end_deg: video.end_deg,
        step_deg: video.step_deg,
        total_frames: video.total_frames as usize,
        fps: video.fps,
        width: job.scene.width,
        height: job.scene.height,
        samples_per_pixel: video.samples_per_pixel,
        color_space: color_space_of(video.color_space),
        out_dir,
        out_name: video.video_name.clone(),
        selection,
        curves,
        keep_frames: video.keep_frames,
        remote,
        local_compute,
        adaptive: super::execute::job_adaptive_settings(job),
        path_cache: super::execute::job_path_cache_settings(job),
    }
}

/// The frozen options of a job for the presentation the live app shows.
pub(super) const fn job_diagnostics(
    d: pleochroma::renderer::optical_overlay::OpticalPresentation,
) -> pleochroma_render_jobs::job::OpticalDiagnosticOptions {
    pleochroma_render_jobs::job::OpticalDiagnosticOptions {
        model_version: pleochroma::color::metrics::OPTICAL_MODEL_VERSION,
        layers: d.layers,
        opacity: d.opacity,
        map_mode: d.map_mode,
        high_contrast: d.high_contrast,
        scintillation: d.scintillation,
    }
}

/// The presentation a job's frozen diagnostic options describe.
pub const fn diagnostic_presentation(
    d: pleochroma_render_jobs::job::OpticalDiagnosticOptions,
) -> pleochroma::renderer::optical_overlay::OpticalPresentation {
    pleochroma::renderer::optical_overlay::OpticalPresentation {
        layers: d.layers,
        opacity: d.opacity,
        map_mode: d.map_mode,
        high_contrast: d.high_contrast,
        scintillation: d.scintillation,
    }
}

/// Freeze the selected compute target using the shared transport capability rule.
pub const fn job_compute_for_engine(
    remote: &RemoteSelection,
    engine: pleochroma::renderer::engine::EngineSpec,
) -> JobCompute {
    let mut compute = job_compute(remote);
    if !crate::bridge::render_thread::remote_allowed(engine) {
        compute.target = ComputeChoice::Local;
    }
    compute
}

/// The word the vault stores for a job state of the render queue.
pub const fn vault_state(
    state: pleochroma_render_jobs::state::JobState,
) -> pleochroma_vault::db::sqlite::RenderJobState {
    use pleochroma_render_jobs::state::JobState as J;
    use pleochroma_vault::db::sqlite::RenderJobState as S;
    match state {
        J::Queued => S::Queued,
        J::Running => S::Running,
        J::Paused => S::Paused,
        J::Done => S::Done,
        J::Failed => S::Failed,
        J::Cancelled => S::Cancelled,
    }
}

/// The kind the vault stores for a job file: a still, or a tilt video.
pub const fn vault_kind(
    job: &pleochroma_render_jobs::RenderJobFile,
) -> pleochroma_vault::db::sqlite::RenderJobKind {
    use pleochroma_render_jobs::JobKind;
    use pleochroma_vault::db::sqlite::RenderJobKind as K;
    match job.kind {
        JobKind::Still(_) => K::Still,
        JobKind::TiltVideo(_) => K::TiltVideo,
    }
}

/// The job state of the render queue for a state the vault read from a row (the inverse of
/// [`vault_state`]).
pub const fn job_state(
    state: pleochroma_vault::db::sqlite::RenderJobState,
) -> pleochroma_render_jobs::state::JobState {
    use pleochroma_render_jobs::state::JobState as J;
    use pleochroma_vault::db::sqlite::RenderJobState as S;
    match state {
        S::Queued => J::Queued,
        S::Running => J::Running,
        S::Paused => J::Paused,
        S::Done => J::Done,
        S::Failed => J::Failed,
        S::Cancelled => J::Cancelled,
    }
}

#[cfg(test)]
mod job_state_tests {
    use super::{job_state, vault_state};
    use pleochroma_vault::db::sqlite::RenderJobState;

    /// The two state conversions are inverse over every state the vault knows, and the
    /// words agree.
    #[test]
    fn job_state_and_vault_state_are_inverse() {
        // (the kind conversion is covered by `vault_kind` being an exhaustive match)
        for state in RenderJobState::ALL {
            let job = job_state(state);
            assert_eq!(vault_state(job), state);
            assert_eq!(job.as_str(), state.as_str());
        }
    }
}
