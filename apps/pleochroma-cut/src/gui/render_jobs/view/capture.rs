//! Capture the loaded job's live view while keeping its frozen render settings.

use super::{load::video_roll_for_storage, session::HdrState};
use crate::{
    bridge::{
        export_thread::SceneSnapshot,
        render_thread::{RenderContext, remote_allowed},
    },
    gui::{
        render_jobs::{convert, edit::naming::automatic_label},
        tilt::video_export::frames::{TiltTrayEffects, apply_tray_effects},
        view_modes::EditViewMode,
    },
};
use pleochroma::renderer::{accel::RenderAccel, engine::EngineSpec};
use pleochroma_render_jobs::{
    ComputeChoice, JobKind, RenderJobFile,
    edit::label_after_edit,
    job::{BACKDROP_MODEL_TRAY, HdrSource, MAX_SPP, format_for},
};
use std::sync::Mutex;

/// The renderer an update writes: the one of the view when it traces, else the job's own.
pub(super) const fn engine_after(
    job: EngineSpec,
    live: EngineSpec,
    mode: EditViewMode,
) -> EngineSpec {
    EngineSpec {
        engine: if mode.is_traced() {
            mode.engine()
        } else {
            job.engine
        },
        ray: live.ray.sanitized(),
    }
}

/// The job with what the live view shows now, taken in the view mode `mode`.
///
/// Kept: the token, the output settings, the design record (its material name follows), the
/// size, the transfer, and for a video the sweep, axes, fps, overlay, curves and frame folder.
/// Changed: the scene with its bounce count, the engine in both copies, the HDR map, the zones,
/// the samples when the renderer changes, and the label while it is still the automatic one.
///
/// # Errors
///
/// The sentence of the diagnostics refusal, of a verified HDR map that left the view, of an HDR
/// map that was not loaded from a file, or of the job rule that refuses the result
/// (`RenderJobFile::validate_stored`).
pub(super) fn capture_update(
    ctx: &Mutex<RenderContext>,
    job: &RenderJobFile,
    hdr_state: HdrState,
    mode: EditViewMode,
    path_default: u32,
) -> Result<RenderJobFile, String> {
    let (engine, girdle, shadow, reflection) = {
        let live = RenderContext::lock(ctx);
        (
            engine_after(job.engine, live.engine, mode),
            live.switches.girdle_frosted,
            live.switches.stone_shadow,
            live.tray_reflection,
        )
    };
    let scene = SceneSnapshot::capture_finished_for_engine(ctx, None, engine)?;
    let current_hdr = convert::hdr_source(&scene)?;
    let hdr = if hdr_state == HdrState::Verified {
        if current_hdr.as_ref().map(|source| &source.sha256_hex)
            != job.hdr.as_ref().map(|source| &source.sha256_hex)
        {
            return Err(
                "The verified HDR map is no longer in this view. Load the job view again."
                    .to_string(),
            );
        }
        job.hdr.clone()
    } else {
        current_hdr
    };
    let scene = prepare_snapshot(job, scene, engine)?;
    let mut captured = convert::scene_from_snapshot(&scene, job.scene.width, job.scene.height);
    captured.estimator = job.scene.estimator;
    captured.girdle_frosted = girdle;
    captured
        .frosted_planes
        .clone_from(&job.scene.frosted_planes);
    captured.stone_shadow = shadow;
    captured.tray_reflection = reflection;
    // The app keeps the choice; the job carries only what the captured lighting applies.
    captured.drop_tray_options_out_of_scope();
    if matches!(job.kind, JobKind::TiltVideo(_)) {
        // Video framing uses the axis camera. Only roll is read from the capture.
        (captured.yaw, captured.pitch, captured.distance) =
            (job.scene.yaw, job.scene.pitch, job.scene.distance);
        captured.camera_pan = job.scene.camera_pan;
        captured.stone_pose = job.scene.stone_pose;
        captured.camera_roll = video_roll_for_storage(job, captured.camera_roll);
    }
    rebuild_job_from_scene(job, captured, engine, hdr, path_default)
}

/// The samples a Path-Traced render starts with at slider exponent `exponent` (2 to the power).
#[must_use]
pub(super) fn path_default_samples(exponent: u32) -> u32 {
    1_u32.checked_shl(exponent).unwrap_or(MAX_SPP).min(MAX_SPP)
}

/// The capture made ready for the job: its engine, the job's optical diagnostics, and for a
/// video the way a queued video prepares its scene.
///
/// The order is that of the tilt video section's request: the Stone Pose cleared, the tray
/// effects of the live capture (a video draws the effects the view shows), then the optical
/// diagnostics refusal.
///
/// # Errors
///
/// The sentence of the diagnostics refusal.
fn prepare_snapshot(
    job: &RenderJobFile,
    mut scene: SceneSnapshot,
    engine: EngineSpec,
) -> Result<SceneSnapshot, String> {
    scene.engine = engine;
    if matches!(job.kind, JobKind::TiltVideo(_)) {
        scene.clear_stone_pose();
        let effects = TiltTrayEffects {
            stone_shadow: scene.tray.stone_shadow(),
            tray_reflection: scene.tray.reflection() > 0.0,
        };
        apply_tray_effects(&mut scene, effects);
    }
    scene.optical_diagnostics = if engine.is_ray() {
        None
    } else {
        job.optical_diagnostics
            .map(convert::diagnostic_presentation)
    };
    if let Some(reason) = crate::bridge::optical_overlay::export::refusal(&scene) {
        return Err(reason.to_string());
    }
    Ok(scene)
}

/// The samples per pixel of a job of the renderer `was` that now renders with `now`.
///
/// Ray-Traced samples are the tap count. From Ray-Traced back to Path-Traced the count is the
/// Path-Traced default the dialogs would start with now (`path_default`); Path-Traced to
/// Path-Traced keeps the job's number.
#[must_use]
pub(super) fn samples_after(was: EngineSpec, now: EngineSpec, old: u32, path_default: u32) -> u32 {
    if now.is_ray() {
        u32::from(now.ray.sanitized().aa_taps)
    } else if was.is_ray() {
        path_default
    } else {
        old
    }
}

/// Clears the accelerations a Ray-Traced job cannot use.
fn strip_accel(accel: &mut RenderAccel, engine: EngineSpec) {
    if engine.is_ray() {
        *accel = RenderAccel::default();
    }
}

/// The job with the scene `capture` in place of its own ([`capture_update`] says what stays).
fn rebuild_job_from_scene(
    job: &RenderJobFile,
    capture: pleochroma_net::SceneState,
    engine: EngineSpec,
    hdr: Option<HdrSource>,
    path_default: u32,
) -> Result<RenderJobFile, String> {
    let lighting_changed = !same_lighting(&job.scene, &capture);
    let mut new = job.clone();
    new.scene = capture;
    // A remote worker reads `scene.engine`, the executor `engine`: both are always set together.
    new.engine = engine;
    new.scene.engine = engine;
    new.scene_backdrop_model = BACKDROP_MODEL_TRAY;
    new.hdr = hdr;
    new.zoning = None;
    new.optical_diagnostics = if engine.is_ray() {
        None
    } else {
        job.optical_diagnostics
    };
    if !remote_allowed(engine) {
        new.compute.target = ComputeChoice::Local;
    }
    let samples = samples_after(job.engine, engine, job.samples_per_pixel(), path_default);
    match &mut new.kind {
        JobKind::Still(still) => {
            still.samples_per_pixel = samples;
            if lighting_changed {
                still.preset_label.clear();
            }
            strip_accel(&mut still.accel, engine);
        }
        JobKind::TiltVideo(video) => {
            video.samples_per_pixel = samples;
            strip_accel(&mut video.accel, engine);
            if engine.is_ray() {
                video.keep_path_cache = false;
            }
        }
    }
    // The zones leave the scene's material for the job's own field.
    new.move_scene_zoning_to_file();
    convert::freeze_scene_for_file(&mut new)?;
    new.format = format_for(&new);
    new.design.material.clone_from(&new.scene.material.name);
    new.label = label_after_edit(&job.label, &automatic_label(job), &automatic_label(&new));
    if new.label.trim().is_empty() {
        new.label = automatic_label(&new);
    }
    // Stale curves of a video are measured again before the job is written (`prepare_update`,
    // whose write checks the whole rule).
    new.validate_stored().map_err(|error| error.to_string())?;
    Ok(new)
}

fn same_lighting(a: &pleochroma_net::SceneState, b: &pleochroma_net::SceneState) -> bool {
    a.lighting_preset == b.lighting_preset
        && a.environment == b.environment
        && a.hdr_orientation == b.hdr_orientation
        && a.light_yaw.to_bits() == b.light_yaw.to_bits()
        && a.light_pitch.to_bits() == b.light_pitch.to_bits()
        && a.exposure.to_bits() == b.exposure.to_bits()
        && a.backdrop.to_bits() == b.backdrop.to_bits()
        && a.surface_glare.to_bits() == b.surface_glare.to_bits()
        && a.head_shadow_deg.to_bits() == b.head_shadow_deg.to_bits()
        && a.stone_shadow == b.stone_shadow
        && a.tray_reflection.to_bits() == b.tray_reflection.to_bits()
}
