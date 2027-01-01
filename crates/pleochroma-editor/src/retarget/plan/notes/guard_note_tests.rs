use super::guard_note;
use crate::retarget::plan::{ShiftedAngle, tier_display_names};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    optics_hints::{AngleGuard, MAX_RETARGET_ANGLE_DEG, MIN_RETARGET_ANGLE_DEG},
};

fn shifted(raw_deg: f64, angle_deg: f64, guard: AngleGuard) -> ShiftedAngle {
    ShiftedAngle {
        raw_deg,
        angle_deg,
        guard,
    }
}

#[test]
fn a_pavilion_row_held_at_the_steep_limit_reads_the_held_angle_as_positive() {
    let note = guard_note(
        "P1",
        -88.0,
        &shifted(-92.0, -MAX_RETARGET_ANGLE_DEG, AngleGuard::HeldAtMaximum),
    );
    assert_eq!(
        note.as_deref(),
        Some("P1: the shift would make it steeper than 89.5\u{b0}, so it is held at 89.50\u{b0}.")
    );
}

#[test]
fn a_pavilion_row_held_at_the_flat_limit_reads_the_held_angle_as_positive() {
    // Stored as -3 degrees, the raw shift stays on the same side but is flatter than 1.
    let flatter = guard_note(
        "P1",
        -3.0,
        &shifted(-0.5, -MIN_RETARGET_ANGLE_DEG, AngleGuard::HeldAtMinimum),
    );
    assert_eq!(
        flatter.as_deref(),
        Some("P1: the shift would make it flatter than 1\u{b0}, so it is held at 1.00\u{b0}.")
    );
    // The raw shift crosses to the other side of the horizontal.
    let crossed = guard_note(
        "P1",
        -3.0,
        &shifted(0.4, -MIN_RETARGET_ANGLE_DEG, AngleGuard::HeldAtMinimum),
    );
    assert_eq!(
        crossed.as_deref(),
        Some("P1: the shift would tilt it past the horizontal, so it is held at 1.00\u{b0}.")
    );
}

#[test]
fn a_row_within_the_limits_has_no_note() {
    assert_eq!(guard_note("P1", -40.0, &ShiftedAngle::held(-40.0)), None);
}

#[test]
fn display_names_turn_old_style_names_into_codes_and_keep_descriptive_ones() {
    let tier = |name: &str, angle_deg: f64| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::default(),
        vec![
            tier("Pavilion Main", -41.0),
            tier("1", -38.0),
            tier("", 32.0),
        ],
    );
    let names = tier_display_names(&design);
    let labels = pleochroma_cut_core::compute_tier_labels(&design.tiers);
    assert_eq!(names[0], "Pavilion Main", "a descriptive name stays");
    assert_eq!(
        names[1], labels[1].code,
        "an old-style name becomes the code"
    );
    assert_eq!(names[2], labels[2].code, "an empty name becomes the code");
    assert!(
        names[1].starts_with('P') && names[2].starts_with('C'),
        "{names:?}"
    );
}
