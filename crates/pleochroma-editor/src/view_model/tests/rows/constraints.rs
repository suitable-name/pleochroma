//! The kind and text shown in a row's constraint column.

use crate::view_model::row_format::constraint_kind_and_text;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::TierTarget;

#[test]
fn constraint_kind_and_text_reads_the_three_plain_constraint_kinds_with_no_target() {
    assert_eq!(
        constraint_kind_and_text(&MeetConstraint::MeetExisting, None),
        (0, String::new())
    );
    assert_eq!(
        constraint_kind_and_text(
            &MeetConstraint::MeetNamed(vec!["P1".to_string(), "G1".to_string()]),
            None
        ),
        (1, "P1, G1".to_string())
    );
    assert_eq!(
        constraint_kind_and_text(&MeetConstraint::ScaleReference(0.65), None),
        (2, "0.65".to_string())
    );
}

#[test]
fn constraint_kind_and_text_prefers_a_target_over_the_scale_reference_placeholder() {
    // `Design::resolved_meet_tier_inputs` always leaves a target-bearing tier's
    // own `constraint` as a `ScaleReference(0.0)` placeholder -- this must read
    // back the TARGET (kind 3/4/5), never "kind 2, text '0'".
    let placeholder = MeetConstraint::ScaleReference(0.0);
    assert_eq!(
        constraint_kind_and_text(&placeholder, Some(TierTarget::DepthMm(3.2))),
        (3, "3.2".to_string())
    );
    assert_eq!(
        constraint_kind_and_text(&placeholder, Some(TierTarget::GirdleThicknessMm(0.25))),
        (4, "0.25".to_string())
    );
    assert_eq!(
        constraint_kind_and_text(&placeholder, Some(TierTarget::TableWidthMm(4.1))),
        (5, "4.1".to_string())
    );
}

#[test]
fn constraint_kind_and_text_reads_a_center_point_and_the_shares() {
    let placeholder = MeetConstraint::ScaleReference(0.0);
    assert_eq!(
        constraint_kind_and_text(&placeholder, Some(TierTarget::CenterPoint)),
        (6, String::new())
    );
    for (ratio, text) in [(0.02, "2%"), (0.025, "2.5%"), (0.07, "7%"), (0.1, "10%")] {
        assert_eq!(
            constraint_kind_and_text(&placeholder, Some(TierTarget::GirdleThicknessRatio(ratio))),
            (4, text.to_string())
        );
    }
    assert_eq!(
        constraint_kind_and_text(&placeholder, Some(TierTarget::TableWidthRatio(0.55))),
        (5, "55%".to_string())
    );
}
