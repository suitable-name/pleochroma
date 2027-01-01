//! Edits of a tilt video: its fields, its sweep, its axes and its curves.

use super::{
    EditRefusal, JobEdit,
    tests::{other_material, plain},
};
use crate::{
    RenderJobFile,
    job::{
        JobKind, MetricCurvesData, OverlayMetric, OverlaySelection, TILT_CURVES_FIGURE_MODEL,
        TiltVideoJob,
        test_support::{curves, still_job, video_job, video_mut},
    },
};
use pleochroma::optics::materials::GemMaterial;
use std::path::PathBuf;

const fn video(job: &RenderJobFile) -> &TiltVideoJob {
    job.video().expect("the test job is a video")
}

fn brilliance_only() -> OverlaySelection {
    OverlaySelection::default().with(OverlayMetric::Brilliance, true)
}

#[test]
fn every_video_field_applies() {
    let before = video_job();
    let edit = JobEdit {
        fps: Some(24),
        keep_frames: Some(false),
        video_name: Some("Renamed".to_string()),
        size: Some((128, 96)),
        ..JobEdit::default()
    };
    let after = edit.apply(&before).expect("the edit applies");
    let v = video(&after);
    assert_eq!(v.fps, 24);
    assert!(!v.keep_frames);
    assert_eq!(v.video_name, "Renamed");
    assert_eq!((after.scene.width, after.scene.height), (128, 96));
    assert_eq!(v.curves, video(&before).curves);
}

#[test]
fn a_sweep_sets_the_frame_count() {
    let before = video_job();
    assert_eq!(video(&before).total_frames, 181);
    let edit = JobEdit {
        sweep: Some((0.0, 90.0, 5.0)),
        ..JobEdit::default()
    };
    let after = edit.apply(&before).expect("a sweep alone keeps the curves");
    let v = video(&after);
    assert_eq!(v.total_frames, 19);
    assert_eq!((v.start_deg, v.end_deg, v.step_deg), (0.0, 90.0, 5.0));
    assert!(v.curves.is_some());
    assert!(edit.changes_pixels(&before));
    assert!(!edit.needs_curves(&before));
}

/// A step of 1e-9 counted by listing the poses would allocate about 1.8e11 of them; the edit
/// refuses it with a sentence and does no counting.
#[test]
fn a_sweep_with_too_many_frames_or_axes_is_refused_without_counting_them() {
    let tiny = JobEdit {
        sweep: Some((-90.0, 90.0, 1e-9)),
        ..JobEdit::default()
    };
    let Err(EditRefusal::Invalid(sentence)) = tiny.apply(&video_job()) else {
        panic!("a step of 1e-9 degrees is refused");
    };
    assert_eq!(
        sentence,
        "A tilt sweep holds at most 18001 frames for each axis."
    );
    let crowded = JobEdit {
        axes: Some(vec![0; 1_000_000]),
        curves: Some(vec![curves()]),
        ..JobEdit::default()
    };
    let Err(EditRefusal::Invalid(sentence)) = crowded.apply(&video_job()) else {
        panic!("a million axes are refused");
    };
    assert_eq!(sentence, "A tilt video has at most 4 axes.");
}

#[test]
fn axes_need_curves_and_count_the_rocking_poses() {
    let before = video_job();
    let edit = JobEdit {
        sweep: Some((-10.0, 10.0, 10.0)),
        axes: Some(vec![0, 1]),
        ..JobEdit::default()
    };
    assert!(edit.needs_curves(&before));
    assert_eq!(edit.apply(&before), Err(EditRefusal::CurvesMissing));
    let with_curves = JobEdit {
        curves: Some(vec![curves(), curves()]),
        curves_model: TILT_CURVES_FIGURE_MODEL,
        ..edit
    };
    let after = with_curves.apply(&before).expect("the curves are given");
    let v = video(&after);
    assert_eq!(v.axis_index, 0);
    assert_eq!(v.more_axes, vec![1]);
    assert_eq!(v.more_curves.len(), 1);
    assert_eq!(v.total_frames, 9);
}

#[test]
fn a_wrong_number_of_curve_sets_is_refused() {
    let edit = JobEdit {
        axes: Some(vec![0, 1]),
        curves: Some(vec![curves()]),
        ..JobEdit::default()
    };
    assert!(matches!(
        edit.apply(&video_job()),
        Err(EditRefusal::Invalid(_))
    ));
}

#[test]
fn a_material_change_needs_curves_while_an_overlay_is_on() {
    let before = video_job();
    let edit = JobEdit {
        material: Some(plain(other_material())),
        ..JobEdit::default()
    };
    assert!(edit.needs_curves(&before));
    assert_eq!(edit.apply(&before), Err(EditRefusal::CurvesMissing));
    let same = JobEdit {
        material: Some(plain(GemMaterial::diamond())),
        ..JobEdit::default()
    };
    assert!(!same.needs_curves(&before));
}

#[test]
fn switching_the_overlay_off_removes_the_curves() {
    let before = video_job();
    let edit = JobEdit {
        overlay: Some(OverlaySelection::default()),
        ..JobEdit::default()
    };
    assert!(!edit.needs_curves(&before));
    let after = edit.apply(&before).expect("the overlay goes off");
    let v = video(&after);
    assert!(v.curves.is_none());
    assert_eq!(v.more_curves, [] as [MetricCurvesData; 0]);
    assert!(edit.changes_pixels(&before));
}

#[test]
fn an_overlay_switched_on_for_a_job_without_curves_needs_them() {
    let mut bare = video_job();
    if let JobKind::TiltVideo(v) = &mut bare.kind {
        v.overlay = OverlaySelection::default();
        v.curves = None;
    }
    let edit = JobEdit {
        overlay: Some(brilliance_only()),
        ..JobEdit::default()
    };
    assert!(edit.needs_curves(&bare));
    assert_eq!(edit.apply(&bare), Err(EditRefusal::CurvesMissing));
    let with_curves = JobEdit {
        curves: Some(vec![curves()]),
        curves_model: TILT_CURVES_FIGURE_MODEL,
        ..edit
    };
    assert!(with_curves.apply(&bare).is_ok());
}

/// The test video with curves of the legacy figure model.
fn stale_video() -> RenderJobFile {
    let mut job = video_job();
    video_mut(&mut job).curves_model = 1;
    job
}

/// Only the material, the axes or a missing set asks for new curves; stale curves do not.
#[test]
fn stale_curves_are_no_reason_to_measure() {
    let axes = JobEdit {
        axes: Some(vec![0, 1]),
        ..JobEdit::default()
    };
    let material = JobEdit {
        material: Some(plain(other_material())),
        ..JobEdit::default()
    };
    let off = JobEdit {
        overlay: Some(OverlaySelection::default()),
        ..JobEdit::default()
    };
    let on = JobEdit {
        overlay: Some(brilliance_only()),
        ..JobEdit::default()
    };
    let mut bare = video_job();
    if let JobKind::TiltVideo(v) = &mut bare.kind {
        v.overlay = OverlaySelection::default();
        v.curves = None;
    }
    assert!(!JobEdit::default().needs_curves(&stale_video()));
    assert!(axes.needs_curves(&stale_video()));
    assert!(material.needs_curves(&stale_video()));
    assert!(!off.needs_curves(&stale_video()));
    assert!(!JobEdit::default().needs_curves(&video_job()));
    assert!(!JobEdit::default().needs_curves(&still_job()));
    assert!(on.needs_curves(&bare));
}

/// an edit that does not touch the curves applies to a stale job and keeps curves and
/// stamp. Fails when it is refused for the stale curves or stamps them as current.
#[test]
fn an_edit_without_curves_passes_a_stale_job_through() {
    let before = stale_video();
    let edit = JobEdit {
        target: Some(crate::ComputeChoice::Remote),
        ..JobEdit::default()
    };
    let after = edit.apply(&before).expect("the edit applies");
    assert_eq!(after.compute.target, crate::ComputeChoice::Remote);
    assert_eq!(after.kind, before.kind);
    assert_eq!(video(&after).curves_model, 1);
    assert!(after.validate().is_err(), "still stale");
}

/// curves an edit brings carry the model it names, on every axis at once. Fails when
/// they keep the old stamp, or curves without a model or of a future one are accepted.
#[test]
fn curves_from_an_edit_are_stamped() {
    let edit = |curves_model| JobEdit {
        axes: Some(vec![0, 1]),
        curves: Some(vec![curves(), curves()]),
        curves_model,
        ..JobEdit::default()
    };
    let mut before = stale_video();
    before = edit(1).apply(&before).expect("two stale sets");
    assert_eq!(video(&before).curves_model, 1);
    let after = edit(TILT_CURVES_FIGURE_MODEL)
        .apply(&before)
        .expect("current sets");
    assert_eq!(video(&after).curves_model, 2);
    assert_eq!(video(&after).more_curves.len(), 1);
    assert_eq!(after.validate(), Ok(()));
    for model in [0, 3] {
        let Err(EditRefusal::Invalid(sentence)) = edit(model).apply(&before) else {
            panic!("model {model} is refused");
        };
        assert!(sentence.contains("figure model"), "{sentence}");
    }
}

#[test]
fn a_new_frame_folder_resets_a_video_but_not_a_still() {
    let video = video_job();
    let name = JobEdit {
        video_name: Some("Other".to_string()),
        ..JobEdit::default()
    };
    let folder = JobEdit {
        output: Some(PathBuf::from("elsewhere")),
        ..JobEdit::default()
    };
    for edit in [&name, &folder] {
        assert!(!edit.changes_pixels(&video));
        assert!(edit.resets_progress(&video));
    }
    let same_folder = JobEdit {
        output: Some(PathBuf::from(&video.output)),
        ..JobEdit::default()
    };
    assert!(!same_folder.resets_progress(&video));
    assert!(!folder.resets_progress(&still_job()));
}

/// the number of curve sets the job holds is compared with its axes. A job with fewer
/// sets, or more, than axes needs new curves for an overlay; the validation sentence does not
/// say "holds fewer" for a job that holds more.
#[test]
fn curve_sets_that_do_not_match_the_axes_need_new_curves() {
    let overlay = JobEdit {
        overlay: Some(brilliance_only()),
        ..JobEdit::default()
    };
    // One axis, two sets: too many.
    let mut many = video_job();
    if let JobKind::TiltVideo(v) = &mut many.kind {
        v.more_curves = vec![curves()];
    }
    assert!(overlay.needs_curves(&many));
    assert_eq!(overlay.apply(&many), Err(EditRefusal::CurvesMissing));
    // Two axes, one set: too few.
    let mut few = video_job();
    if let JobKind::TiltVideo(v) = &mut few.kind {
        v.more_axes = vec![1];
        let count = crate::tilt::pose_count(&[2, 1], v.start_deg, v.end_deg, v.step_deg);
        v.total_frames = u32::try_from(count).expect("the sweep is small");
    }
    assert!(overlay.needs_curves(&few));
    assert_eq!(overlay.apply(&few), Err(EditRefusal::CurvesMissing));
    // The matching job needs none.
    assert!(!overlay.needs_curves(&video_job()));
    // The gate names the rule for both.
    for job in [&many, &few] {
        let sentence = job.validate().unwrap_err().to_string();
        assert!(sentence.contains("one set for each axis"), "{sentence}");
    }
}
