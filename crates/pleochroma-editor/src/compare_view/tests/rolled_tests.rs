use super::*;
use crate::compare_view::session::{
    CompareOrigin, CompareSession, FrameBook, FrameKind, Renderer, TracedProgress, orbit,
    status_text,
};
use std::f32::consts::FRAC_PI_2;

#[test]
fn rolled_compare_orbits_follow_screen_drag_directions() {
    for (roll, dx, dy, yaw, pitch) in [
        (FRAC_PI_2, 10.0, 0.0, 0.6, 0.37),
        (FRAC_PI_2, 0.0, 10.0, 0.52, 0.45),
        (std::f32::consts::PI, 10.0, 10.0, 0.68, 0.37),
    ] {
        let pose = CameraPose { roll, ..START_POSE };
        let turned = orbit(pose, dx, dy);
        assert!(
            (turned.yaw - yaw).abs() < 1e-6,
            "roll={roll}, drag=({dx}, {dy})"
        );
        assert!(
            (turned.pitch - pitch).abs() < 1e-6,
            "roll={roll}, drag=({dx}, {dy})"
        );
        assert_eq!(turned.roll.to_bits(), roll.to_bits());
        assert_eq!(turned.distance.to_bits(), pose.distance.to_bits());
    }
}

#[test]
fn rolled_compare_orbits_still_clamp_at_the_poles() {
    let pose = CameraPose {
        roll: FRAC_PI_2,
        ..START_POSE
    };
    let downward = orbit(pose, 10_000.0, 0.0);
    let upward = orbit(pose, -10_000.0, 0.0);
    assert!((downward.pitch + FRAC_PI_2).abs() < f32::EPSILON);
    assert!((upward.pitch - FRAC_PI_2).abs() < f32::EPSILON);
}

#[test]
fn ray_frames_obey_the_same_generation_gate_and_never_fall_back_to_solid() {
    let mut book = FrameBook::default();
    let first = book.bump();
    assert!(book.accept(FrameKind::Solid, first, Renderer::Ray));
    assert!(book.accept(FrameKind::Traced, first, Renderer::Ray));
    assert!(!book.accept(FrameKind::Solid, first, Renderer::Ray));
    let second = book.bump();
    assert!(!book.accept(FrameKind::Traced, first, Renderer::Ray));
    assert!(!book.accept(FrameKind::Traced, second, Renderer::Solid));
    assert!(book.accept(FrameKind::Traced, second, Renderer::Ray));
}

#[test]
fn ray_status_reports_taps_and_retains_unresolved_material_reasons() {
    let mut session = CompareSession::build(
        input(round_brilliant(), "before"),
        input(round_brilliant(), "after"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let status = status_text(Some(&session), Renderer::Ray, TracedProgress::Done, 48);
    assert_eq!(status, "Ray-Traced (8 taps)");
    session.before.as_mut().expect("built").material = Err("recipe unavailable".to_string());
    assert!(
        status_text(Some(&session), Renderer::Ray, TracedProgress::Done, 48)
            .contains("Before: recipe unavailable"),
        "the status names the refusal's own sentence, not a generic line"
    );
}
