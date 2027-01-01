//! Designs the generator refuses: a lesson is never handed out unchecked.

use super::{KEY, TITLE, design_of, ladder, rbc};
use crate::guide::{BuildGuideError, build_this_design_guide};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::ConstraintTier;

#[test]
fn a_pinned_design_whose_depths_do_not_close_has_no_lesson() {
    // The table and the culet pinned at the same zero depth: the stone has no extent between
    // them, so the typed lesson does not close though every depth still parses.
    let mut target = rbc();
    for name in ["Table", "Culet"] {
        let at = target
            .tiers
            .iter()
            .position(|tier| tier.name == name)
            .unwrap_or_else(|| panic!("the round brilliant has a {name}"));
        target.tiers[at].constraint = MeetConstraint::ScaleReference(0.0);
    }
    assert!(
        target
            .tiers
            .iter()
            .all(|tier| matches!(tier.constraint, MeetConstraint::ScaleReference(_)))
    );
    let error = build_this_design_guide(&target, None, TITLE, KEY).expect_err("no closed stone");
    assert!(matches!(error, BuildGuideError::DoesNotSolve(_)), "{error}");
}

#[test]
fn a_design_over_the_plane_cap_has_no_lesson() {
    let positions: Vec<f64> = (0..96).map(f64::from).collect();
    let tiers: Vec<ConstraintTier> = [
        ("A", 90.0, 1.0),
        ("B", -41.0, 0.67),
        ("C", -42.5, 0.68),
        ("D", 15.0, 0.45),
        ("E", 34.5, 0.59),
    ]
    .into_iter()
    .map(|(name, angle_deg, mast)| ConstraintTier {
        name: name.to_owned(),
        angle_deg,
        indices: positions.clone(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    })
    .collect();
    let target = design_of(&tiers);
    assert!(
        target.exceeds_plane_cap(),
        "five 96-position tiers pass the plane cap"
    );
    let error = build_this_design_guide(&target, None, TITLE, KEY).expect_err("over the cap");
    match error {
        // Five tiers of 96 positions and the rough's six planes make 486, over the solver's
        // 400. The reason is the sentence the editor shows for that refusal everywhere.
        BuildGuideError::DoesNotSolve(reason) => {
            assert_eq!(
                reason,
                "The design exceeds the solver's plane limit. Reduce symmetry or split the design."
            );
        }
        other => panic!("{other}"),
    }
}

#[test]
fn an_angle_the_form_refuses_is_cannot_teach() {
    let mut target = ladder(31, 31);
    let at = target
        .tiers
        .iter()
        .position(|tier| tier.name == "P1")
        .expect("the ladder starts its pavilion at P1");
    target.tiers[at].angle_deg = 95.0;
    // The lesson cannot call a 95 degree tier "P1" (a P name turns the angle to the pavilion
    // side), so it names it itself; the refusal still names the design's tier.
    let error = build_this_design_guide(&target, None, TITLE, KEY).expect_err("95 degrees");
    match error {
        BuildGuideError::CannotTeach(reason) => {
            assert!(reason.starts_with("P1: "), "{reason}");
        }
        other => panic!("{other}"),
    }
}

#[test]
fn a_repeated_index_is_cannot_teach() {
    let mut target = rbc();
    let at = target
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the round brilliant has a pavilion main");
    target.tiers[at].indices = vec![0.0, 12.0, 12.0];
    let error = build_this_design_guide(&target, None, TITLE, KEY).expect_err("a repeated index");
    assert!(matches!(error, BuildGuideError::CannotTeach(_)), "{error}");
}
