//! The job file format ladder: which format a job is written in, and the lowest format a
//! reader accepts for its content.
//!
//! A format number exists so that an older reader refuses a file whose content it would draw
//! wrongly, instead of drawing it without that content. Each rung names the content that
//! needs it. The writer stamps exactly [`format_for`]; the reader accepts a file whose format
//! lies between [`floor`] and [`JOB_FORMAT_VERSION`].

use crate::job::{JobKind, RenderJobFile, StillJob, TiltVideoJob};
use pleochroma_net::SceneState;

/// The newest job file format this version reads.
pub const JOB_FORMAT_VERSION: u32 = 10;

/// The rung a job takes when it holds scene effects (inclusions, a play of color or facet
/// surfaces), a camera roll, concave tools, frosted planes, material emitters, or a tilt video
/// over more than one axis.
const RUNG_PICTURE_CONTENT: u32 = 9;

/// The rung of a Ray-Traced job with color zones: a reader older than this renders that engine
/// without zones, so it must refuse the file.
const RUNG_RAY_ZONES: u32 = 10;

/// The lowest format a file with this content may say.
///
/// This is the ladder as the versions that introduced each rung wrote it: a stone in a pose
/// other than the design's own needs format 8 (an older reader would render the stone
/// unposed), a camera that pans the stone off-centre format 7 (an older reader would render
/// it centred), a job lit by a turned HDR map format 6, a job with color zones format 5, a
/// job with a tray reflection format 4 and a shadowed job format 3. Other jobs take their
/// engine's format: 2 for Ray-Traced, 1 otherwise. The map's turn counts only in an HDR-lit
/// scene. A Ray-Traced job with color zones needs format 10 (an older reader renders that
/// engine with the base color alone).
///
/// Every one of these rungs was written by the first version that could produce its content,
/// so no legal file says less, and a hand edit that does is refused. Content that was added
/// after its fields already existed in files (the rung of [`format_for`] above 8) is not part
/// of the floor: those files keep loading. A future rung for new content goes in here as
/// well as in [`format_for`].
#[must_use]
pub const fn floor(job: &RenderJobFile) -> u32 {
    let pose = &job.scene.stone_pose;
    if job.zoning.is_some() && job.engine.is_ray() {
        RUNG_RAY_ZONES
    } else if pose[0] != 0.0 || pose[1] != 0.0 || pose[2] != 0.0 {
        8
    } else if job.scene.camera_pan[0] != 0.0 || job.scene.camera_pan[1] != 0.0 {
        7
    } else if job.scene.hdr().is_some() && job.scene.hdr_orientation.is_turned() {
        6
    } else if job.zoning.is_some() {
        5
    } else if job.scene.tray_reflection > 0.0 {
        4
    } else if job.scene.stone_shadow {
        3
    } else if job.engine.is_ray() {
        2
    } else {
        1
    }
}

/// The file format version a job is written in.
///
/// A job takes the lowest format its content needs (the ladder of [`floor`]), except that a job whose scene holds effects
/// (inclusions, a play of color or facet surfaces), a camera roll, concave tools, frosted
/// planes or material emitters, or whose tilt video sweeps more than one axis, takes format 9:
/// a reader older than that would draw the picture without them, so it must refuse the file.
/// The emitters are not part of the [`floor`]: files that hold them at a lower format keep
/// loading.
///
/// A tilt video that draws the stone shadow or the tray reflection (the video's own switches)
/// holds them in its scene like a still does, so it takes the same format, 3 or 4. The
/// video's further axes (`more_axes`, with their `more_curves`) change what the video shows,
/// and so take format 9.
///
/// The scene and the two job structs are taken apart in the code without a rest pattern, so a
/// new field does not compile until it is given a rung or is listed among the fields that do
/// not change the picture.
#[must_use]
pub fn format_for(job: &RenderJobFile) -> u32 {
    let SceneState {
        effects,
        camera_roll,
        tools,
        frosted_planes,
        // The material's emitters change what is drawn, so they take the picture-content
        // rung in `format_for` (files that hold them at a lower format keep loading).
        fluorescence,
        // Fields with a rung in `floor`, read there from the job.
        stone_pose: _,
        camera_pan: _,
        hdr_orientation: _,
        environment: _,
        tray_reflection: _,
        stone_shadow: _,
        engine: _,
        // Fields every format writes, and fields that do not change what an older reader
        // draws: the picture size and the camera, the light, the stone and its material, the
        // estimator (the same expectation by another route) and the limits of the trace.
        width: _,
        height: _,
        yaw: _,
        pitch: _,
        distance: _,
        light_yaw: _,
        light_pitch: _,
        exposure: _,
        max_bounces: _,
        lighting_preset: _,
        material: _,
        planes: _,
        girdle_frosted: _,
        backdrop: _,
        surface_glare: _,
        head_shadow_deg: _,
        estimator: _,
    } = &job.scene;
    let sweeps_more_axes = match &job.kind {
        JobKind::Still(StillJob {
            samples_per_pixel: _,
            color_space: _,
            preset_label: _,
            // The accelerations only choose how the same picture is reached.
            accel: _,
        }) => false,
        JobKind::TiltVideo(TiltVideoJob {
            more_axes,
            // The curves of the further axes go with `more_axes`.
            more_curves: _,
            // The model of the curves: an older reader draws the curves the file holds.
            curves_model: _,
            axis_index: _,
            start_deg: _,
            end_deg: _,
            step_deg: _,
            total_frames: _,
            fps: _,
            samples_per_pixel: _,
            color_space: _,
            overlay: _,
            curves: _,
            keep_frames: _,
            video_name: _,
            // Where the frames and their path caches stay, and how the picture is reached,
            // do not change the picture.
            accel: _,
            keep_path_cache: _,
        }) => !more_axes.is_empty(),
    };
    let changes_picture = !effects.is_none()
        || *camera_roll != 0.0
        || !tools.is_empty()
        || !frosted_planes.is_empty()
        || !fluorescence.is_empty()
        || sweeps_more_axes;
    if changes_picture {
        floor(job).max(RUNG_PICTURE_CONTENT)
    } else {
        floor(job)
    }
}

#[cfg(test)]
mod tests;
