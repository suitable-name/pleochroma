//! The validation gate: what `RenderJobFile::validate` refuses beyond the field ranges.

use super::{
    BACKDROP_MODEL_TRAY, JOB_FORMAT_VERSION, JobKind, MAX_FRAMES, MAX_TILT_DEG, MIN_STEP_DEG,
    MIN_TILT_DEG, OpticalDiagnosticOptions, OverlayMetric, OverlaySelection, RenderJobFile,
    SUPPORTED_OPTICAL_MODEL_VERSION, TILT_CURVES_FIGURE_MODEL, format_for, is_plain_name,
    test_support::{curves, message, still_job, video_job, video_mut},
    validate::is_foreign_absolute,
};
use crate::{
    codec::{JobFileError, from_text, to_text},
    tilt,
};
use pleochroma::{
    optics::materials::AbsorptionUnit,
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};

/// A video without overlays (so it needs no curves) over the given axes and sweep, holding
/// the frame count the sweep gives.
fn sweep_job(axes: &[u32], start: f64, end: f64, step: f64) -> RenderJobFile {
    let mut job = video_job();
    let video = video_mut(&mut job);
    let (first, rest) = axes.split_first().expect("at least one axis");
    video.axis_index = *first;
    video.more_axes = rest.to_vec();
    video.overlay = OverlaySelection::default();
    video.curves = None;
    video.more_curves = Vec::new();
    video.start_deg = start;
    video.end_deg = end;
    video.step_deg = step;
    video.total_frames = u32::try_from(tilt::pose_count(axes, start, end, step)).unwrap_or(0);
    job
}

/// A Ray-Traced still with the given tap count and as many samples.
fn ray_still(taps: u8) -> RenderJobFile {
    let mut job = still_job();
    job.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: taps,
            fire: false,
        },
    };
    job.scene.engine = job.engine;
    job.format = 2;
    if let JobKind::Still(still) = &mut job.kind {
        still.samples_per_pixel = u32::from(taps);
    }
    job
}

// The scene validator is part of the gate.

#[test]
fn a_scene_without_planes_is_refused_with_the_scene_validators_sentence() {
    let mut job = still_job();
    job.scene.planes.clear();
    assert_eq!(message(&job), "scene.planes must not be empty");
}

#[test]
fn a_distance_that_is_not_finite_or_not_positive_is_refused() {
    // The scene validator also bounds the distance from above (1e6).
    for distance in [f32::INFINITY, 0.0, -1.0, 2.0e6] {
        let mut job = still_job();
        job.scene.distance = distance;
        assert!(
            message(&job).starts_with("scene.distance must be positive and at most"),
            "{distance}: {}",
            message(&job)
        );
    }
}

#[test]
fn more_tools_than_the_cap_are_refused() {
    let tool = pleochroma::geometry::ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0; 4],
        axis: [0.0; 4],
        profile: [0.0; 4],
        sweep_dir: [0.0; 4],
    };
    let mut job = still_job();
    job.scene.tools = vec![tool; pleochroma::geometry::MAX_TOOL_PRIMITIVES + 1];
    assert!(
        message(&job).starts_with("scene.tools has 129 primitive(s), exceeding the maximum of 128"),
        "{}",
        message(&job)
    );
}

/// A render job file carries its tools through the scene validator, so a tool that
/// `ToolPrimitive::validate` refuses (here a lane that is not finite) refuses the job.
#[test]
fn an_invalid_tool_in_a_job_file_is_refused() {
    let tool = pleochroma::geometry::ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [f32::NAN, 0.0, 0.0, 0.0],
        axis: [0.0, 0.0, 1.0, 0.0],
        profile: [0.5, 0.5, 1.0, 0.0],
        sweep_dir: [0.0; 4],
    };
    let mut job = still_job();
    job.scene.tools = vec![tool];
    assert!(
        message(&job).starts_with("scene.tools[0] is invalid"),
        "{}",
        message(&job)
    );
}

#[test]
fn a_degenerate_plane_normal_is_refused() {
    let mut job = still_job();
    job.scene.planes[0].normal = [0.0; 3];
    assert!(
        message(&job).starts_with("scene.planes[0].normal is degenerate"),
        "{}",
        message(&job)
    );
}

/// A legacy card level (8.0 is the White card) converts to the tray radiance before the
/// scene is checked, so an old file still loads.
#[test]
fn a_legacy_white_card_file_still_loads() {
    let mut value = serde_json::to_value(still_job()).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .remove("scene_backdrop_model");
    value["scene"]["backdrop"] = serde_json::json!(8.0);
    let job = from_text(&value.to_string()).expect("a legacy file loads");
    assert_eq!(job.scene_backdrop_model, BACKDROP_MODEL_TRAY);
}

// The sweep is bounded and the frame count follows it.

#[test]
fn a_tiny_step_is_refused_without_counting_frames() {
    let mut job = video_job();
    video_mut(&mut job).step_deg = 1e-9;
    assert_eq!(
        message(&job),
        "The tilt step must be at least 0.01 degrees."
    );
}

#[test]
fn an_end_below_the_start_is_refused() {
    let mut job = video_job();
    let video = video_mut(&mut job);
    video.start_deg = 10.0;
    video.end_deg = -10.0;
    assert_eq!(
        message(&job),
        "The tilt start angle must not be above the end angle."
    );
}

#[test]
fn an_angle_beyond_ninety_degrees_is_refused() {
    for (start, end) in [(-90.01, 90.0), (-90.0, 90.01)] {
        let mut job = video_job();
        let video = video_mut(&mut job);
        video.start_deg = start;
        video.end_deg = end;
        assert_eq!(
            message(&job),
            "The tilt angles must be between -90 and 90 degrees.",
            "{start}..{end}"
        );
    }
}

#[test]
fn a_frame_count_that_is_off_by_one_is_refused() {
    for total in [180, 182] {
        let mut job = video_job();
        video_mut(&mut job).total_frames = total;
        assert_eq!(
            message(&job),
            format!("The video says {total} frames, but its tilt sweep gives 181.")
        );
    }
}

/// The cap is per axis: one axis over the full range at the finest step holds exactly
/// `MAX_FRAMES`, and two axes hold what the rocking sweep gives, more than one cap.
#[test]
fn the_frame_cap_is_per_axis_and_the_total_follows_the_sweep() {
    let one = sweep_job(&[1], MIN_TILT_DEG, MAX_TILT_DEG, MIN_STEP_DEG);
    assert_eq!(one.frames_total(), MAX_FRAMES);
    assert_eq!(one.validate(), Ok(()));

    let two = sweep_job(&[1, 3], MIN_TILT_DEG, MAX_TILT_DEG, MIN_STEP_DEG);
    assert_eq!(two.frames_total(), 72_001);
    assert!(two.frames_total() > MAX_FRAMES);
    assert_eq!(two.validate(), Ok(()));
    let mut short = two;
    video_mut(&mut short).total_frames = MAX_FRAMES;
    assert!(message(&short).starts_with("The video says 18001 frames"));
}

// The axis indices.

#[test]
fn an_axis_beyond_the_table_is_refused() {
    let mut job = sweep_job(&[0], -10.0, 10.0, 5.0);
    video_mut(&mut job).axis_index = 4;
    assert!(
        message(&job).starts_with("The tilt axis 4 does not exist"),
        "{}",
        message(&job)
    );
    let mut later = sweep_job(&[0, 1], -10.0, 10.0, 5.0);
    video_mut(&mut later).more_axes = vec![7];
    assert!(message(&later).starts_with("The tilt axis 7 does not exist"));
}

#[test]
fn the_same_axis_twice_is_refused() {
    let mut job = sweep_job(&[2], -10.0, 10.0, 5.0);
    video_mut(&mut job).more_axes = vec![2];
    assert_eq!(message(&job), "A tilt video names the same axis twice.");
}

/// Five entries cannot name five different axes of a four-axis table, and a list a file makes
/// as long as it likes is refused at its first repeat, not scanned pair by pair.
#[test]
fn a_list_of_five_axes_or_a_huge_one_is_refused() {
    let mut job = sweep_job(&[0], -10.0, 10.0, 5.0);
    video_mut(&mut job).more_axes = vec![1, 2, 3, 0];
    assert_eq!(message(&job), "A tilt video names the same axis twice.");
    video_mut(&mut job).more_axes = vec![0; 1_000_000];
    assert_eq!(message(&job), "A tilt video names the same axis twice.");
}

/// The sweep the bounds allow at most, 180 degrees at the finest step, is exactly the per-axis
/// cap, and it validates: that is why `validate` holds no refusal of its own for the cap, and a
/// change of a bound that breaks it fails here.
#[test]
fn the_longest_sweep_fills_the_per_axis_cap_exactly() {
    let job = sweep_job(&[0], MIN_TILT_DEG, MAX_TILT_DEG, MIN_STEP_DEG);
    assert_eq!(
        tilt::frame_count(MIN_TILT_DEG, MAX_TILT_DEG, MIN_STEP_DEG),
        usize::try_from(MAX_FRAMES).expect("the cap fits")
    );
    assert_eq!(job.frames_total(), MAX_FRAMES);
    assert_eq!(job.validate(), Ok(()));
}

// The two engines agree.

#[test]
fn a_job_and_its_scene_must_name_the_same_engine() {
    let mut job = still_job();
    job.scene.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    };
    assert_eq!(
        message(&job),
        "The job and its scene name different render engines."
    );
    job.engine = job.scene.engine;
    job.format = format_for(&job);
    if let JobKind::Still(still) = &mut job.kind {
        still.samples_per_pixel = 4;
    }
    assert_eq!(job.validate(), Ok(()));
}

// Zones left on the scene's material.

#[test]
fn zones_left_on_the_scene_material_are_refused_when_the_job_is_written() {
    let mut job = still_job();
    job.scene.material.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    let error = to_text(&job).unwrap_err();
    assert!(
        matches!(&error, JobFileError::Invalid(text) if text.contains("color zones")),
        "{error:?}"
    );
    job.move_scene_zoning_to_file();
    job.scene.material.absorption_unit = AbsorptionUnit::PerMm;
    job.format = format_for(&job);
    assert!(to_text(&job).is_ok());
}

// The video name.

#[test]
fn a_video_name_without_a_name_or_with_a_separator_is_refused() {
    for name in ["", "  ", "a/b", "a\\b", ".", "..", " .. "] {
        let mut job = video_job();
        video_mut(&mut job).video_name = name.to_string();
        assert_eq!(
            message(&job),
            "The video name must be a plain folder name: not empty, not \".\" or \"..\", and without a folder separator.",
            "{name:?}"
        );
    }
    assert!(is_plain_name("Round tilt"));
    assert!(is_plain_name("..."));
    assert!(!is_plain_name("../x"));
}

// A path of the other family of systems.

#[test]
fn a_foreign_absolute_path_is_recognised_by_its_spelling() {
    // Read on Linux or macOS.
    assert!(is_foreign_absolute("C:\\renders\\gem.png", false));
    assert!(is_foreign_absolute("c:/renders/gem.png", false));
    assert!(is_foreign_absolute("renders\\gem.png", false));
    assert!(is_foreign_absolute("\\\\server\\share\\gem.png", false));
    assert!(!is_foreign_absolute("/home/me/gem.png", false));
    assert!(!is_foreign_absolute("renders/gem.png", false));
    // Read on Windows.
    assert!(is_foreign_absolute("/home/me/gem.png", true));
    assert!(!is_foreign_absolute("//server/share/gem.png", true));
    assert!(!is_foreign_absolute("C:\\renders\\gem.png", true));
    assert!(!is_foreign_absolute("renders/gem.png", true));
}

#[test]
fn a_job_with_a_foreign_output_or_map_path_is_refused_on_this_system() {
    let foreign = if cfg!(windows) {
        "/home/me/gem.png"
    } else {
        "C:\\renders\\gem.png"
    };
    let mut job = still_job();
    job.output = foreign.to_string();
    assert_eq!(
        message(&job),
        format!(
            "The path {foreign} is written for another operating system and cannot be used here."
        )
    );
    let mut with_map = video_job();
    with_map.hdr.as_mut().unwrap().path = foreign.to_string();
    assert!(message(&with_map).starts_with("The path "));
}

// The sentences.

#[test]
fn a_newer_format_and_a_wrong_format_have_their_own_sentences() {
    let mut job = still_job();
    job.format = JOB_FORMAT_VERSION + 1;
    assert_eq!(
        message(&job),
        format!(
            "This job file has format {}, which is newer than the format {JOB_FORMAT_VERSION} this version reads.",
            JOB_FORMAT_VERSION + 1
        )
    );
    job.format = 0;
    assert_eq!(
        message(&job),
        "This job file says format 0, but its content needs at least format 1."
    );
}

fn diagnostics() -> OpticalDiagnosticOptions {
    OpticalDiagnosticOptions {
        model_version: SUPPORTED_OPTICAL_MODEL_VERSION,
        layers: [true, false, false, false],
        opacity: 0.5,
        map_mode: false,
        high_contrast: false,
        scintillation: false,
    }
}

#[test]
fn the_two_diagnostics_causes_have_their_own_sentences() {
    let options = diagnostics();
    let mut job = still_job();
    job.optical_diagnostics = Some(OpticalDiagnosticOptions {
        model_version: 3,
        ..options
    });
    assert_eq!(
        message(&job),
        "The optical diagnostics use model version 3, but this version reads version 2."
    );
    for opacity in [1.5, -0.1, f32::NAN] {
        job.optical_diagnostics = Some(OpticalDiagnosticOptions { opacity, ..options });
        assert_eq!(
            message(&job),
            "The optical diagnostics opacity must be between 0 and 1."
        );
    }
}

/// a queued video with an overlay whose curves are of an older figure model is read,
/// listed and written with curves and stamp, and does not render until they are measured.
/// Fails when the reader refuses it, stamps it, or the strict check passes it.
#[test]
fn a_video_with_stale_overlay_curves_loads_but_does_not_validate() {
    let mut value = serde_json::to_value(video_job()).unwrap();
    let kind = value["kind"].as_object_mut().expect("a video");
    kind.remove("curves_model");
    let mut job = crate::codec::from_text(&value.to_string()).expect("a stored job");
    assert_eq!(video_mut(&mut job).curves_model, 1);
    assert_eq!(video_mut(&mut job).curves, Some(curves()));
    assert_eq!(job.validate_stored(), Ok(()));
    assert_eq!(
        message(&job),
        "The tilt curves of this video were measured for an older definition of the figures; they must be measured again."
    );
    let text = crate::codec::to_text(&job).expect("a stale job is written");
    assert_eq!(crate::codec::from_text(&text).as_ref(), Ok(&job));
    video_mut(&mut job).set_curves(vec![curves()], TILT_CURVES_FIGURE_MODEL);
    assert_eq!(job.validate(), Ok(()));
}

// Rules that no other test covers.

/// A video that draws an overlay holds one curve set for each axis: the first in `curves`, the
/// others in `more_curves`. Fewer sets than axes, and more, are refused; the right number is
/// accepted.
#[test]
fn an_overlay_needs_exactly_one_curve_set_for_each_axis() {
    let sentence = "The video overlay needs the metric curves of its axes: one set for each axis.";
    let mut two_axes = sweep_job(&[2, 1], -10.0, 10.0, 5.0);
    let video = video_mut(&mut two_axes);
    video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
    video.curves = Some(curves());

    video.more_curves = Vec::new();
    assert_eq!(message(&two_axes), sentence, "two axes, one set");
    video_mut(&mut two_axes).more_curves = vec![curves()];
    assert_eq!(two_axes.validate(), Ok(()), "two axes, two sets");
    video_mut(&mut two_axes).more_curves = vec![curves(), curves()];
    assert_eq!(message(&two_axes), sentence, "two axes, three sets");

    let mut one_axis = sweep_job(&[2], -10.0, 10.0, 5.0);
    let video = video_mut(&mut one_axis);
    video.overlay = OverlaySelection::default().with(OverlayMetric::Angle, true);
    video.curves = Some(curves());
    assert_eq!(one_axis.validate(), Ok(()), "one axis, one set");
    video_mut(&mut one_axis).more_curves = vec![curves()];
    assert_eq!(message(&one_axis), sentence, "one axis, two sets");
}

/// The analytical diagnostics exist for the Path-Traced engine only.
#[test]
fn optical_diagnostics_are_refused_in_a_ray_traced_job() {
    let mut job = ray_still(4);
    assert_eq!(job.validate(), Ok(()));
    job.optical_diagnostics = Some(diagnostics());
    assert_eq!(
        message(&job),
        "Optical diagnostics require Path-Traced rendering."
    );
    let mut path = still_job();
    path.optical_diagnostics = Some(diagnostics());
    assert_eq!(path.validate(), Ok(()));
}

/// A file names a tap count the engine does not offer: the gate refuses it, whatever the
/// samples say. (The edit path is tested with the edits.)
#[test]
fn a_tap_count_outside_the_four_choices_is_refused_in_a_file() {
    for taps in [1_u8, 4, 8, 16] {
        assert_eq!(ray_still(taps).validate(), Ok(()), "{taps} taps");
    }
    for taps in [0_u8, 2, 3, 5, 12, 17, 255] {
        assert_eq!(
            message(&ray_still(taps)),
            "Ray-Traced anti-aliasing must be 1, 4, 8 or 16 taps.",
            "{taps} taps"
        );
    }
}

/// Ray-Traced samples follow the taps: a job whose samples differ is refused with its own
/// sentence.
#[test]
fn ray_traced_samples_must_equal_the_tap_count() {
    let mut job = ray_still(8);
    if let JobKind::Still(still) = &mut job.kind {
        still.samples_per_pixel = 9;
    }
    assert_eq!(
        message(&job),
        "Ray-Traced samples must equal the anti-aliasing tap count."
    );
}
