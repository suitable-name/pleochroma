//! `resolve_dirty` is a solve of the whole design: `previous` and `dirty` change nothing
//! about its result, and it fails exactly as [`crate::design::Design::solve`] does (a block
//! without an anchor, a target that cannot be resolved). These tests pin that.

use crate::{
    design::{ConstraintTier, Design, DesignSolveError, MissingAnchor, TierTarget},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveControl, SolvedTier};
use std::collections::BTreeSet;

/// A hand-built three-tier design: anchor `A` (crown), `B` naming `A` in a `MeetNamed`, and an
/// unrelated pavilion anchor `C`.
fn three_tier_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    let tier = |angle_deg: f64, name: &str, indices: Vec<f64>, constraint| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices,
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let ring = vec![0.0, 24.0, 48.0, 72.0];
    design.tiers.push(tier(
        30.0,
        "A",
        ring.clone(),
        MeetConstraint::ScaleReference(0.5),
    ));
    design.tiers.push(tier(
        45.0,
        "B",
        ring,
        MeetConstraint::MeetNamed(vec!["A".to_string()]),
    ));
    design.tiers.push(tier(
        -30.0,
        "C",
        vec![],
        MeetConstraint::ScaleReference(0.4),
    ));
    design
}

/// The masts of `a` and `b` are the same bit for bit.
fn assert_same_masts(a: &[SolvedTier], b: &[SolvedTier], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: length");
    for (t, (x, y)) in a.iter().zip(b).enumerate() {
        assert_eq!(
            x.mast.to_bits(),
            y.mast.to_bits(),
            "{what}: tier {t}: {} against {}",
            x.mast,
            y.mast
        );
    }
}

/// Whatever `previous` holds and whichever tiers `dirty` names, the result is that of a full
/// solve: a mast kept from `previous` can never be stale, because none is kept. An edit to the
/// design shows in the result.
#[test]
fn neither_previous_nor_dirty_changes_the_result() {
    let design = three_tier_design();
    let full = design.solve().expect("hand-built design must solve");
    let mut stale = full.clone();
    for tier in &mut stale {
        tier.mast = 99.0;
    }
    for dirty in [
        BTreeSet::new(),
        BTreeSet::from([0]),
        BTreeSet::from([0, 1, 2]),
    ] {
        let resolved = design.resolve_dirty(&stale, &dirty).expect("must solve");
        assert_same_masts(&resolved, &full, "resolve_dirty");
        let with = design
            .resolve_dirty_with(&stale, &dirty, &SolveControl::default())
            .expect("must solve");
        assert_same_masts(&with, &full, "resolve_dirty_with");
    }

    let mut edited = design;
    edited.tiers[0].constraint = MeetConstraint::ScaleReference(0.6); // edit A
    let resolved = edited
        .resolve_dirty(&full, &BTreeSet::from([0]))
        .expect("must solve");
    assert_eq!(resolved[0].mast, 0.6, "the edit shows");
    assert_same_masts(
        &resolved,
        &edited.solve().expect("must solve"),
        "after an edit",
    );
}

/// A block without an anchor is reported by `resolve_dirty` as `solve` reports it, and the
/// missing block is the one the design lacks an anchor for.
#[test]
fn a_missing_anchor_is_reported_as_solve_reports_it() {
    let design = three_tier_design();
    let previous = design.solve().expect("hand-built design must solve");
    let mut unanchored = design;
    unanchored.tiers[0].constraint = MeetConstraint::MeetExisting; // the crown has no anchor now

    let full = unanchored
        .solve()
        .expect_err("a crown without an anchor does not solve");
    assert_eq!(
        full,
        DesignSolveError::MissingAnchor(MissingAnchor {
            blocks: vec![Block::Crown]
        })
    );
    let resolved = unanchored
        .resolve_dirty(&previous, &BTreeSet::from([0]))
        .expect_err("a crown without an anchor does not solve");
    assert_eq!(resolved, full);
}

/// With a target authored, a block without an anchor is still the design's missing anchor
/// ([`DesignSolveError::MissingAnchor`]), not a failure of the target; a caller that marks the
/// block through `block_details` finds it.
#[test]
fn a_missing_anchor_under_a_target_is_still_a_missing_anchor() {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        crate::design::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(6.5);
    let previous = design.solve().expect("every tier is pinned");
    design.tiers[4].constraint = MeetConstraint::MeetExisting; // the girdle has no anchor now
    let table = design.tier_id_at(0).expect("tier must exist");
    design
        .tier_targets
        .insert(table, TierTarget::TableWidthMm(3.5));

    let expected = DesignSolveError::MissingAnchor(MissingAnchor {
        blocks: vec![Block::Girdle],
    });
    assert_eq!(
        design
            .solve_with(&SolveControl::default())
            .expect_err("no girdle anchor"),
        expected
    );
    assert_eq!(design.solve().expect_err("no girdle anchor"), expected);
    assert_eq!(
        design
            .resolve_dirty(&previous, &BTreeSet::from([0]))
            .expect_err("no girdle anchor"),
        expected
    );
}

/// A target that is not a length is refused before any trial is solved: a depth of
/// `-2.8` is not solved as `+2.8`, a depth of `0` is not a plane through the origin, and a NaN
/// girdle thickness does not return twice or half the authored mast.
#[test]
fn a_target_that_is_not_a_length_is_refused() {
    use crate::design::TargetResolveError;

    for value in [0.0, -2.8, f64::NAN, f64::INFINITY] {
        for (tier_index, target) in [
            (5, TierTarget::DepthMm(value)),
            (4, TierTarget::GirdleThicknessMm(value)),
        ] {
            let mut design = Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                crate::design::ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            );
            design.girdle_diameter_mm = Some(6.5);
            let id = design.tier_id_at(tier_index).expect("tier must exist");
            design.tier_targets.insert(id, target);
            assert_eq!(
                design.resolved_meet_tier_inputs().err(),
                Some(TargetResolveError::InvalidTarget { tier_index }),
                "target {target:?}"
            );
            assert_eq!(
                design
                    .solve()
                    .expect_err("an unusable target does not solve"),
                DesignSolveError::Target(TargetResolveError::InvalidTarget { tier_index }),
                "target {target:?}"
            );
        }
    }
}
