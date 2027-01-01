//! The gate grants a retarget the travel its requested facet turn implies.
//!
//! A constant depth bound refuses a retarget whose anchored seed keeps every original meet:
//! a ten-degree pavilion turn about the girdle outline (the critical-angle shift from n 2.42
//! to 1.77) carries the culet by `(R - r_culet) (tan 51 - tan 41) = 0.18 W`, more than the
//! constant 0.08 of the stone. `PreservationPolicy::bounds_follow_turn` therefore grants the
//! largest per-tier product of a turned tier's inward reach from the outline and its tangent
//! change. The tangent change is read from the REQUESTED angles (the anchored seed, so the
//! projection's repair cannot enlarge its allowance), only tiers the request turned count,
//! and tangents are capped at 75 degrees. The policy's constants bound what the projection's
//! repair adds. For this stone the pavilion main reaches 0.99 R inward, so the grant is
//! 0.18 W against the 0.17 W the stone deepens by.

use super::*;
use crate::retarget::{check::attempts::refit_attempt, test_fixtures::selection_at};
use pleochroma_cut_core::meet_preservation::{PreservationViolation, tangent_changes};

#[test]
fn a_large_retarget_is_granted_the_depth_its_turn_implies() {
    let design = brilliant();
    let (_, result) = check(&design, "Sapphire", CrownShift::default());
    assert_eq!(
        result.validity.status,
        ValidityStatus::Valid,
        "{:?}",
        result.validity.reasons
    );
    let figures = result.validity.figures;

    // The stone deepens by far more than the constant depth bound (0.08 width units, 8 points
    // of H/W), so the constant alone would refuse it.
    let (depth_was, depth_now) = (
        figures.depth_was.expect("the depth is measured"),
        figures.depth_now.expect("the depth is measured"),
    );
    assert!(
        depth_now - depth_was > 100.0 * PreservationPolicy::RETARGET.max_depth_change,
        "depth {depth_was} % became {depth_now} %"
    );

    // The girdle OUTLINE is the contract: the corner band is exactly what it was...
    let (thinnest_was, thinnest_now) = (
        figures
            .thinnest_was
            .expect("the thinnest point is measured"),
        figures
            .thinnest_now
            .expect("the thinnest point is measured"),
    );
    assert!(
        (thinnest_now - thinnest_was).abs() < LEVEL_NOISE_PERCENT,
        "thinnest point {thinnest_was} % became {thinnest_now} %"
    );
    assert_corners_kept(&result);

    // ...and the table keeps its size through the refit.
    let (table_was, table_now) = (
        figures.table_was.expect("the table is measured"),
        figures.table_now.expect("the table is measured"),
    );
    assert!(
        (table_now - table_was).abs() <= 0.01 * table_was,
        "table {table_was} % became {table_now} %"
    );

    // The checked state applies, and its meets survive saving and reopening.
    let mut applied = design.clone();
    let edit = result.validated_edit(&design).expect("preserved retarget");
    History::new()
        .apply(&mut applied, edit)
        .expect("the batch applies");
    assert_eq!(
        Some(&applied),
        result.candidate.as_ref(),
        "Apply uses the exact checked state"
    );
    assert_meets_survive_saving(&result, &applied);
}

#[test]
fn without_the_turn_allowance_the_same_stone_is_refused_for_its_shape() {
    let design = brilliant();
    let (_, result) = check(&design, "Sapphire", CrownShift::default());
    let candidate = result
        .candidate
        .as_ref()
        .expect("a valid check carries its candidate");
    let baseline = result.baseline.as_ref().expect("original meet network");
    let constant = PreservationPolicy {
        bounds_follow_turn: false,
        ..PreservationPolicy::RETARGET
    };
    let refused = baseline.validate(candidate, constant);
    assert!(
        matches!(refused, Err(PreservationViolation::ShapeLimit)),
        "{refused:?}"
    );
    baseline
        .validate(candidate, PreservationPolicy::RETARGET)
        .expect("the turn's own travel is granted, nothing else is relaxed");
}

/// A refit is built on the PROJECTED plain attempt and projected again, so its seed carries
/// the first projection's angles. The gate's allowance is the retarget's REQUEST
/// (`Attempt::requested`, handed to both projections as `OptimizeOptions::turn_request`),
/// not the state the refit is built on: the same projected sapphire state refitted as the
/// result of its own request is valid, and refitted as the result of a small request is
/// refused for the shape, however far its seed's angles were turned.
#[test]
fn a_refit_is_judged_by_the_request_not_by_the_projected_state_it_refits() {
    let live = brilliant();
    let original = analyze(&live, true).expect("original geometry and meet network");
    let never = || false;
    let sapphire = resolved(&selection_named("Sapphire"));
    let plan = plan_for(&live, &sapphire, CrownShift::default(), &[]);
    let moves = plan.moving_angles();
    let (requested, anchors) = anchored_candidate(&live, &plan, &original).unwrap();
    let base = Attempt::new(
        &live,
        &original,
        Proposal {
            design: requested.clone(),
            anchors,
            strategy: RetargetStrategy::Anchored,
            requested,
        },
        &moves,
        &never,
    )
    .expect("the plain projection completes");
    // The real flow: the refit inherits the ten-degree request and is the valid result.
    let honest = refit_attempt(&live, &original, &base, &moves, &never)
        .expect("the deeper pavilion refits the table and the culet");
    assert!(honest.reasons.is_empty(), "{:?}", honest.reasons);

    // The same projected state presented as the refit of a retarget to n 2.30, a turn of
    // about a degree and a half: its request grants a few hundredths of the width, the stone
    // deepens by 0.17 W, and the ten-degree angles the seed carries buy nothing.
    let near = resolved(&selection_at(2.30));
    let near_plan = plan_for(&live, &near, CrownShift::default(), &[]);
    let (near_requested, _) = anchored_candidate(&live, &near_plan, &original).unwrap();
    let main = tier_named(&live, "Pavilion Main");
    let (near_turn, turn) = (
        tangent_changes(&live, &near_requested)[main],
        tangent_changes(&live, &base.requested)[main],
    );
    assert!(
        near_turn < turn / 3.0,
        "near {near_turn} vs sapphire {turn}"
    );
    let mut overturned = base;
    overturned.requested = near_requested;
    let judged = refit_attempt(&live, &original, &overturned, &moves, &never)
        .expect("the refit proposal is built the same way");
    let [InvalidReason::ProjectionFailed(failure)] = judged.reasons.as_slice() else {
        panic!(
            "expected exactly one projection refusal: {:?}",
            judged.reasons
        );
    };
    assert_eq!(
        judged.analysis.as_ref().unwrap_err(),
        &InvalidReason::ProjectionFailed(failure.clone())
    );
    assert_eq!(
        projection_cause(failure),
        &PreservationViolation::ShapeLimit
    );
}

/// Keep both layers of the refusal distinct, even if a surface is annotated.
fn projection_cause(failure: &PreservationViolation) -> &PreservationViolation {
    fn unwrapped(mut violation: &PreservationViolation) -> &PreservationViolation {
        while let PreservationViolation::AtSurfaces { inner, .. } = violation {
            violation = inner;
        }
        violation
    }
    let PreservationViolation::ProjectionFailed { reason, .. } = unwrapped(failure) else {
        panic!("the projection must retain its stage and cause: {failure:?}");
    };
    unwrapped(reason)
}

#[test]
fn an_annotated_turn_refusal_keeps_its_cause_even_when_the_sentences_match() {
    use pleochroma_cut_core::meet_preservation::AffectedSurface;

    let annotated = |reason| PreservationViolation::AtSurfaces {
        inner: Box::new(PreservationViolation::ProjectionFailed {
            stage: "bounded correction".into(),
            reason: Box::new(reason),
        }),
        surfaces: vec![AffectedSurface::Preform(1)],
    };
    let shape = annotated(PreservationViolation::ShapeLimit);
    let same_words = annotated(PreservationViolation::Relation(
        "The candidate exceeds the permitted change to the original shape.".into(),
    ));
    assert_eq!(projection_cause(&shape), &PreservationViolation::ShapeLimit);
    assert!(matches!(
        projection_cause(&same_words),
        PreservationViolation::Relation(_)
    ));
    for failure in [shape, same_words] {
        assert_eq!(
            InvalidReason::ProjectionFailed(failure).message(),
            "Meet-preserving projection stopped during bounded correction. Candidate geometry check: \
             The candidate exceeds the permitted change to the original shape. Affected surfaces: rough face 2."
        );
    }
}
