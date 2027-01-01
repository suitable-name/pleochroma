//! The rules a job must satisfy before it can be saved or rendered.

use super::{
    BACKDROP_MODEL_TRAY, CURVE_POINTS, JOB_FORMAT_VERSION, JobKind, LEGACY_CURVES_FIGURE_MODEL,
    LEGACY_OPTICAL_MODEL_VERSION, MAX_BOUNCES, MAX_DIM, MAX_FPS, MAX_FRAMES, MAX_SPP,
    MAX_TILT_AXES, MAX_TILT_DEG, MIN_DIM, MIN_STEP_DEG, MIN_TILT_DEG, RenderJobFile,
    SUPPORTED_OPTICAL_MODEL_VERSION, TILT_CURVES_FIGURE_MODEL, TiltVideoJob,
};
use crate::{codec::JobFileError, format::floor, tilt};
use pleochroma::{
    optics::{materials::AbsorptionUnit, raytracer::LightingPreset},
    renderer::{accel::RenderAccel, adaptive::AdaptiveSettings},
};
use pleochroma_net::SceneState;
use std::borrow::Cow;

/// Which of a job's rules a check applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// Everything a job must satisfy to be rendered.
    Runnable,
    /// Everything a job must satisfy to be listed, edited and written: stale tilt curves,
    /// which are measured again before the job renders, are allowed.
    Stored,
    /// What a file as it was written must satisfy before the reader upgrades anything.
    Original,
}

impl RenderJobFile {
    /// Checks every rule a job must satisfy before it can be rendered.
    ///
    /// # Errors
    ///
    /// [`JobFileError::Invalid`] with one plain sentence naming the first broken rule.
    pub fn validate(&self) -> Result<(), JobFileError> {
        self.check(Gate::Runnable)
    }

    /// [`Self::validate`] without the rule on stale tilt curves: what a job must satisfy to be
    /// listed, edited and written. A job with stale curves is measured again before it
    /// renders.
    ///
    /// # Errors
    ///
    /// As [`Self::validate`].
    pub fn validate_stored(&self) -> Result<(), JobFileError> {
        self.check(Gate::Stored)
    }

    /// The rules of a file as it was written, before the reader upgrades or cleans it: the
    /// legacy optical model is known, and a Grading tray scene with a lit backdrop may hold
    /// the Stone Shadow and the Tray Reflection, which were valid there.
    pub(crate) fn validate_original(&self) -> Result<(), JobFileError> {
        self.check(Gate::Original)
    }

    /// The scene the scene validator reads for `gate`.
    fn scene_to_check(&self, gate: Gate) -> Cow<'_, SceneState> {
        let scene = &self.scene;
        let stored_under_the_grading_tray = gate == Gate::Original
            && (scene.stone_shadow || scene.tray_reflection > 0.0)
            && scene.lighting_preset == LightingPreset::IsoHemisphere
            && scene.hdr().is_none()
            && scene.backdrop > 0.0;
        if !stored_under_the_grading_tray {
            return Cow::Borrowed(scene);
        }
        let mut without = scene.clone();
        without.drop_tray_options_out_of_scope();
        Cow::Owned(without)
    }

    fn check(&self, gate: Gate) -> Result<(), JobFileError> {
        // First, so that a hand-edited file with an impossible reflectance is told so rather than
        // that its format does not match (the format ladder reads the reflectance).
        if !(0.0..=1.0).contains(&self.scene.tray_reflection) {
            return Err(invalid("Tray reflection must be between 0 and 100 %."));
        }
        // The material's serde leaves zones out, so zones left on it would be written as a stone
        // of one color without a word (`move_scene_zoning_to_file` puts them in the file).
        if self.scene.material.zoning.is_some() {
            return Err(invalid(
                "The scene's material still carries color zones; they belong in the job's own zones, where they survive the file.",
            ));
        }
        // The same for the inclusion set the material carries (silk, play-of-color): its serde
        // leaves it out, and `scene.effects.material_inclusions` is where it travels
        // (`move_material_inclusions_to_effects`).
        if self.scene.material.inclusions.is_some() {
            return Err(invalid(
                "The scene's material still carries its own inclusions; they belong in the scene's effects, where they survive the file.",
            ));
        }
        // The scene validator every peer applies to a scene it receives, so a local render of a
        // job file accepts exactly what a worker accepts. The job file is read through
        // `from_text`, which has already converted a legacy backdrop (`upgrade_backdrop_model`).
        self.scene_to_check(gate).validate().map_err(invalid)?;
        self.validate_common(gate)?;
        match &self.kind {
            JobKind::Still(still) => {
                check_spp(still.samples_per_pixel)?;
                check_accel(&still.accel, still.samples_per_pixel)?;
            }
            JobKind::TiltVideo(video) => validate_video(video, gate)?,
        }
        if self.engine.is_ray() {
            if self.samples_per_pixel() != u32::from(self.engine.ray.aa_taps) {
                return Err(invalid(
                    "Ray-Traced samples must equal the anti-aliasing tap count.",
                ));
            }
            if self.optical_diagnostics.is_some() {
                return Err(invalid(
                    "Optical diagnostics require Path-Traced rendering.",
                ));
            }
            if self.accel().adaptive.is_some() {
                return Err(invalid("Adaptive sampling requires Path-Traced rendering."));
            }
        }
        self.validate_hdr()
    }

    fn validate_common(&self, gate: Gate) -> Result<(), JobFileError> {
        if let Some(d) = self.optical_diagnostics {
            let legacy = gate == Gate::Original && d.model_version == LEGACY_OPTICAL_MODEL_VERSION;
            if d.model_version != SUPPORTED_OPTICAL_MODEL_VERSION && !legacy {
                return Err(invalid(format!(
                    "The optical diagnostics use model version {}, but this version reads version {SUPPORTED_OPTICAL_MODEL_VERSION}.",
                    d.model_version
                )));
            }
            if !(0.0..=1.0).contains(&d.opacity) {
                return Err(invalid(
                    "The optical diagnostics opacity must be between 0 and 1.",
                ));
            }
        }
        if self.format > JOB_FORMAT_VERSION {
            return Err(invalid(format!(
                "This job file has format {}, which is newer than the format {JOB_FORMAT_VERSION} this version reads.",
                self.format
            )));
        }
        // The ladder's floor, not `format_for`: a file may say more than its content needs (a
        // newer writer, or a file that predates the rung of its content), never less.
        let needed = floor(self);
        if self.format < needed {
            return Err(invalid(format!(
                "This job file says format {}, but its content needs at least format {needed}.",
                self.format
            )));
        }
        if self.scene_backdrop_model > BACKDROP_MODEL_TRAY {
            return Err(invalid(format!(
                "This job file has backdrop model {}, but this version reads models 0 and {BACKDROP_MODEL_TRAY}.",
                self.scene_backdrop_model
            )));
        }
        if self.engine != self.scene.engine {
            return Err(invalid(
                "The job and its scene name different render engines.",
            ));
        }
        if self.engine.is_ray() && self.engine.ray != self.engine.ray.sanitized() {
            return Err(invalid(
                "Ray-Traced anti-aliasing must be 1, 4, 8 or 16 taps.",
            ));
        }
        if !is_token(&self.token) {
            return Err(invalid(
                "The job token must be 32 lowercase hexadecimal characters.",
            ));
        }
        if self.output.trim().is_empty() {
            return Err(invalid("The job has no output location."));
        }
        for path in std::iter::once(&self.output).chain(self.hdr.as_ref().map(|hdr| &hdr.path)) {
            if is_foreign_absolute(path, cfg!(windows)) {
                return Err(invalid(format!(
                    "The path {path} is written for another operating system and cannot be used here."
                )));
            }
        }
        let side = MIN_DIM..=MAX_DIM;
        if !side.contains(&self.scene.width) || !side.contains(&self.scene.height) {
            return Err(invalid(format!(
                "The picture size must be between {MIN_DIM} and {MAX_DIM} pixels."
            )));
        }
        if !(1..=MAX_BOUNCES).contains(&self.scene.max_bounces) {
            return Err(invalid(format!(
                "The bounce limit must be between 1 and {MAX_BOUNCES}."
            )));
        }
        if let Some(zoning) = &self.zoning {
            zoning
                .validate()
                .map_err(|error| invalid(format!("The color zones are not usable: {error}")))?;
            if self.scene.material.absorption_unit != AbsorptionUnit::PerMm {
                return Err(invalid(
                    "The color zones need a material with per-millimeter absorption.",
                ));
            }
        }
        Ok(())
    }

    fn validate_hdr(&self) -> Result<(), JobFileError> {
        match (&self.hdr, self.scene.hdr()) {
            (None, None) => Ok(()),
            (Some(_), None) => Err(invalid(
                "The job names an HDR map file, but its scene is not lit by an HDR map.",
            )),
            (None, Some(_)) => Err(invalid(
                "The scene is lit by an HDR map, but the job does not name the map file.",
            )),
            (Some(source), Some(env)) => {
                if source.sha256_hex == pleochroma_net::messages::hash_hex(&env.content_hash) {
                    Ok(())
                } else {
                    Err(invalid(
                        "The HDR map hash in the job does not match the hash in its scene.",
                    ))
                }
            }
        }
    }
}

pub(super) fn invalid(message: impl Into<String>) -> JobFileError {
    JobFileError::Invalid(message.into())
}

/// Whether `path` is written for the other family of systems: on Windows a rooted path with
/// forward slashes only (a UNC path `//server/share` is Windows's own), elsewhere a drive
/// prefix (`C:`) or a backslash. Such a path would be joined to the job's folder and become a
/// file of that odd name instead of the place the file's author meant.
///
/// A pure function of the text; `on_windows` says which family reads the job.
pub(super) fn is_foreign_absolute(path: &str, on_windows: bool) -> bool {
    if on_windows {
        path.starts_with('/') && !path.starts_with("//")
    } else {
        path.contains('\\')
            || matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
    }
}

pub(super) fn is_token(token: &str) -> bool {
    token.len() == 32
        && token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn check_spp(spp: u32) -> Result<(), JobFileError> {
    if (1..=MAX_SPP).contains(&spp) {
        Ok(())
    } else {
        Err(invalid(format!(
            "The samples per pixel must be between 1 and {MAX_SPP}."
        )))
    }
}

/// Checks the adaptive settings of a job against the job's own sample count, which is their cap.
fn check_accel(accel: &RenderAccel, spp: u32) -> Result<(), JobFileError> {
    if let Some(adaptive) = accel.adaptive {
        let capped = AdaptiveSettings {
            max_spp: spp,
            ..adaptive
        };
        capped
            .validate()
            .map_err(|error| invalid(format!("Adaptive sampling: {error}.")))?;
    }
    Ok(())
}

fn validate_video(video: &TiltVideoJob, gate: Gate) -> Result<(), JobFileError> {
    let known = [LEGACY_CURVES_FIGURE_MODEL, TILT_CURVES_FIGURE_MODEL];
    if !known.contains(&video.curves_model) {
        return Err(invalid(format!(
            "This job file has tilt curves of figure model {}, but this version reads models {LEGACY_CURVES_FIGURE_MODEL} and {TILT_CURVES_FIGURE_MODEL}.",
            video.curves_model
        )));
    }
    check_spp(video.samples_per_pixel)?;
    check_accel(&video.accel, video.samples_per_pixel)?;
    if !(1..=MAX_FPS).contains(&video.fps) {
        return Err(invalid(format!(
            "The frame rate must be between 1 and {MAX_FPS} frames per second."
        )));
    }
    if !is_plain_name(&video.video_name) {
        return Err(invalid(
            "The video name must be a plain folder name: not empty, not \".\" or \"..\", and without a folder separator.",
        ));
    }
    validate_sweep(video)?;
    for curves in video.curves.iter().chain(&video.more_curves) {
        let short = [&curves.brilliance, &curves.windowing, &curves.extinction]
            .into_iter()
            .any(|curve| curve.len() < CURVE_POINTS);
        if short {
            return Err(invalid(format!(
                "Each metric curve must hold at least {CURVE_POINTS} values."
            )));
        }
        // The writer refuses such a number as unencodable; a file read is refused here.
        let finite = [&curves.brilliance, &curves.windowing, &curves.extinction]
            .into_iter()
            .all(|curve| curve.iter().all(|value| value.is_finite()));
        if gate == Gate::Original && !finite {
            return Err(invalid("Each metric curve must hold finite numbers."));
        }
    }
    if video.overlay.count() > 0
        && (video.curves.is_none() || video.more_curves.len() != video.more_axes.len())
    {
        return Err(invalid(
            "The video overlay needs the metric curves of its axes: one set for each axis.",
        ));
    }
    if gate == Gate::Runnable && video.curves_are_stale() {
        return Err(invalid(
            "The tilt curves of this video were measured for an older definition of the figures; they must be measured again.",
        ));
    }
    Ok(())
}

/// Whether `name` can be the name of a video's folder.
///
/// It is not empty, not `.` or `..`, and has no folder separator of either system. This is the least a job file must keep; the job editor
/// asks for a name that every system can store.
#[must_use]
pub fn is_plain_name(name: &str) -> bool {
    !matches!(name.trim(), "" | "." | "..") && !name.contains(['/', '\\'])
}

/// The sweep of a tilt video: the axes, the angles, the step, and the frame count they give.
fn validate_sweep(video: &TiltVideoJob) -> Result<(), JobFileError> {
    if !video.start_deg.is_finite() || !video.end_deg.is_finite() {
        return Err(invalid("The tilt start and end angles must be numbers."));
    }
    if !(video.step_deg.is_finite() && video.step_deg > 0.0) {
        return Err(invalid("The tilt step must be a number above zero."));
    }
    if video.step_deg < MIN_STEP_DEG {
        return Err(invalid(format!(
            "The tilt step must be at least {MIN_STEP_DEG} degrees."
        )));
    }
    let angles = MIN_TILT_DEG..=MAX_TILT_DEG;
    if !angles.contains(&video.start_deg) || !angles.contains(&video.end_deg) {
        return Err(invalid(format!(
            "The tilt angles must be between {MIN_TILT_DEG} and {MAX_TILT_DEG} degrees."
        )));
    }
    if video.start_deg > video.end_deg {
        return Err(invalid(
            "The tilt start angle must not be above the end angle.",
        ));
    }
    // An index outside the table first, so the list is bounded by the table's length before the
    // duplicate rule reads it.
    let axes: Vec<u32> = video.axes_iter().collect();
    if let Some(axis) = axes
        .iter()
        .find(|axis| !usize::try_from(**axis).is_ok_and(|index| index < MAX_TILT_AXES))
    {
        return Err(invalid(format!(
            "The tilt axis {axis} does not exist; the stone has {MAX_TILT_AXES} axes, numbered from 0."
        )));
    }
    if axes
        .iter()
        .enumerate()
        .any(|(i, axis)| axes[..i].contains(axis))
    {
        return Err(invalid("A tilt video names the same axis twice."));
    }
    // The step and angle bounds above keep one axis at `MAX_FRAMES` frames or fewer: 180 degrees
    // at the finest step, plus one. No refusal is possible here; the longest sweep is pinned by
    // `the_longest_sweep_fills_the_per_axis_cap_exactly`.
    debug_assert!(
        u32::try_from(tilt::frame_count(
            video.start_deg,
            video.end_deg,
            video.step_deg
        ))
        .is_ok_and(|frames| (1..=MAX_FRAMES).contains(&frames))
    );
    let expected = tilt::pose_count(&axes, video.start_deg, video.end_deg, video.step_deg);
    if usize::try_from(video.total_frames) != Ok(expected) {
        return Err(invalid(format!(
            "The video says {} frames, but its tilt sweep gives {expected}.",
            video.total_frames
        )));
    }
    Ok(())
}
