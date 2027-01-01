//! `solve_with`/`resolve_dirty_with` (cancellation) and the panic-to-error
//! conversion of the `previous`-alignment check, plus the plane-count-cap
//! error path.

use crate::{
    design::{ConstraintTier, Design, DesignSolveError},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::{
    MeetConstraint, SolveControl, SolveError, SolveStrategy, SolvedTier,
};

/// A small hand-built design for the `solve_with`/`resolve_dirty_with` tests below:
/// anchors `A` (crown) and `C` (pavilion), with `B` (crown) meeting `A` by name.
fn three_anchor_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.tiers.push(ConstraintTier {
        angle_deg: 45.0,
        name: "B".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetNamed(vec!["A".to_string()]),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.tiers.push(ConstraintTier {
        angle_deg: -30.0,
        name: "C".to_string(),
        indices: vec![],
        constraint: MeetConstraint::ScaleReference(0.4),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

/// `solve_with` with a default (no-op) [`SolveControl`] must reproduce
/// [`crate::design::Design::solve`] bit for bit -- an unused control changes nothing.
#[test]
fn solve_with_a_default_control_matches_solve_bitwise() {
    let design = three_anchor_design();
    let plain = design.solve().expect("hand-built design must solve");
    let via_with = design
        .solve_with(&SolveControl::default())
        .expect("a default control never cancels");
    assert_eq!(plain.len(), via_with.len());
    for (a, b) in plain.iter().zip(&via_with) {
        assert_eq!(a.mast.to_bits(), b.mast.to_bits());
        assert_eq!(a.strategy, b.strategy);
    }
}

/// `resolve_dirty_with` must return [`DesignSolveError::Mismatch`] (naming
/// both the expected and the actual tier count) instead of panicking when
/// `previous` is the wrong length; `resolve_dirty` itself must still
/// `panic!` on the exact same input.
#[test]
fn resolve_dirty_with_reports_a_mismatch_instead_of_panicking() {
    let design = three_anchor_design();
    let bogus_previous: Vec<SolvedTier> = Vec::new();
    let dirty = std::collections::BTreeSet::from([0]);
    let control = SolveControl::default();
    let err = design
        .resolve_dirty_with(&bogus_previous, &dirty, &control)
        .expect_err("empty previous list must not align with 3 tiers");
    match err {
        DesignSolveError::Mismatch(m) => {
            assert_eq!(m.expected_tiers, design.tiers.len());
            assert_eq!(m.got_tiers, 0);
        }
        other => panic!("expected DesignSolveError::Mismatch, got {other:?}"),
    }
}

#[test]
#[should_panic(expected = "resolve_dirty: `previous`")]
fn resolve_dirty_still_panics_on_a_mismatch() {
    let design = three_anchor_design();
    let bogus_previous: Vec<SolvedTier> = Vec::new();
    let dirty = std::collections::BTreeSet::from([0]);
    let _ = design.resolve_dirty(&bogus_previous, &dirty);
}

/// A control that is cancelled before the call stops `resolve_dirty_with` as it stops
/// `solve_with`, and a cancelled `solve_with` of a design with a target stops before the
/// first trial solve of the target's resolution.
#[test]
fn a_cancelled_control_stops_resolve_dirty_with_and_a_target_resolution() {
    use crate::design::TierTarget;
    use std::sync::atomic::AtomicBool;

    let cancelled = AtomicBool::new(true);
    let control = SolveControl::with_cancel(&cancelled);

    let design = three_anchor_design();
    let previous = design.solve().expect("hand-built design must solve");
    let dirty = std::collections::BTreeSet::from([0]);
    assert_eq!(
        design
            .resolve_dirty_with(&previous, &dirty, &control)
            .expect_err("a cancelled control cancels"),
        DesignSolveError::Solve(SolveError::Cancelled)
    );

    let mut with_target = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        crate::design::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    with_target.girdle_diameter_mm = Some(6.5);
    let pavilion_main = with_target.tier_id_at(5).expect("tier must exist");
    with_target
        .tier_targets
        .insert(pavilion_main, TierTarget::DepthMm(2.8));
    let before = Design::solve_call_count();
    assert_eq!(
        with_target
            .solve_with(&control)
            .expect_err("a cancelled control cancels"),
        DesignSolveError::Solve(SolveError::Cancelled)
    );
    assert_eq!(
        Design::solve_call_count() - before,
        1,
        "no trial solve ran for the target after the cancel"
    );
    // Not cancelled, the same design resolves its target.
    with_target
        .solve_with(&SolveControl::default())
        .expect("the target resolves");
}

/// A stop predicate that says stop after a few polls ends the resolution of a girdle-thickness
/// target after a few trial solves, not after the 16 or more it needs: the control is polled
/// before every trial.
#[test]
fn a_cancel_between_trials_stops_a_girdle_thickness_resolution() {
    use crate::design::TierTarget;
    use std::cell::Cell;

    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        crate::design::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(6.5);
    let girdle = design.tier_id_at(4).expect("tier must exist");
    design
        .tier_targets
        .insert(girdle, TierTarget::GirdleThicknessMm(0.3));

    // The predicate is polled before every trial: it says "go on" three times, then stops.
    let polls = Cell::new(0_u32);
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() > 3
    };
    let control = SolveControl::with_stop(&stop);
    let before = Design::solve_call_count();
    assert_eq!(
        design
            .solve_with(&control)
            .expect_err("the stop predicate trips"),
        DesignSolveError::Solve(SolveError::Cancelled)
    );
    let calls = Design::solve_call_count() - before;
    assert!(
        calls <= 1 + 3,
        "{calls} solves ran: the resolution must stop at the first poll that says stop, \
         not run its 16 or more trials"
    );
}

/// Above the plane cap, `solve_with` reports an error.
///
/// The hand-built designs stay far below `MAX_PLANES`, so this uses a synthetic design with
/// one massively indexed tier. `solve_with` returns
/// `DesignSolveError::Solve(SolveError::TooManyPlanes)`, while the legacy `solve` falls back
/// to `solve_meet_points` and does not error. Both entry points must agree on what counts as
/// too many planes.
#[test]
fn solve_with_reports_too_many_planes_above_the_cap_while_solve_keeps_the_legacy_fallback() {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 401, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 90.0,
        name: "G".to_string(),
        indices: (0..401).map(f64::from).collect(),
        constraint: MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });

    match design.solve_with(&SolveControl::default()) {
        Err(DesignSolveError::Solve(SolveError::TooManyPlanes { planes, max })) => {
            assert!(planes > max, "planes: {planes}, max: {max}");
        }
        other => panic!("expected DesignSolveError::Solve(TooManyPlanes), got {other:?}"),
    }

    let legacy = design
        .solve()
        .expect("legacy solve never errors on plane cap");
    assert_eq!(legacy.len(), 1);
    assert_eq!(legacy[0].strategy, SolveStrategy::ScaleReference);
}

/// A design of a crown anchor `A`, a crown tier `B` that meets it, and a girdle with 401 facet
/// planes: above the solver's cap of 400, with or without a target on `A`.
fn over_the_plane_cap(depth_target_on_a: bool) -> Design {
    use crate::design::TierTarget;

    let tier = |name: &str, angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint| {
        ConstraintTier {
            angle_deg,
            name: name.to_string(),
            indices,
            constraint,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    };
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 401, 4, 1.62);
    design.tiers.extend([
        tier("A", 30.0, vec![0.0], MeetConstraint::ScaleReference(0.5)),
        tier(
            "B",
            45.0,
            vec![0.0],
            MeetConstraint::MeetNamed(vec!["A".to_string()]),
        ),
        tier(
            "G",
            90.0,
            (0..401).map(f64::from).collect(),
            MeetConstraint::ScaleReference(1.0),
        ),
    ]);
    design.ensure_tier_ids();
    if depth_target_on_a {
        design.girdle_diameter_mm = Some(6.5);
        design.tiers[0].constraint = MeetConstraint::ScaleReference(0.0);
        let id = design.tier_id_at(0).expect("tier must exist");
        design.tier_targets.insert(id, TierTarget::DepthMm(1.0));
    }
    design
}

/// Above the plane cap, `solve` returns `Ok` with every meet-derived tier `Failed` (the
/// anchors keep their masts), and `solve_with` reports the cap as `Solve(TooManyPlanes)`. A
/// design that authors a target answers the same, not `Target(Anchor(..))`.
#[test]
fn above_the_plane_cap_a_target_changes_neither_the_solve_nor_the_error() {
    for with_target in [false, true] {
        let design = over_the_plane_cap(with_target);

        let solved = design
            .solve()
            .expect("solve falls back to the all-Failed result above the cap");
        assert_eq!(solved.len(), 3, "target {with_target}");
        assert_eq!(
            solved[1].strategy,
            SolveStrategy::Failed,
            "the tier that meets A is meet-derived (target {with_target})"
        );
        assert_eq!(solved[2].strategy, SolveStrategy::ScaleReference);

        let error = design
            .solve_with(&SolveControl::default())
            .expect_err("solve_with reports the cap");
        assert!(
            matches!(
                error,
                DesignSolveError::Solve(SolveError::TooManyPlanes { .. })
            ),
            "target {with_target}: {error:?}"
        );
    }
}

/// Above the plane cap a missing anchor is still `MissingAnchor`, with a target or
/// without: the resolution's trial solves hit the cap before the anchor check could run, and
/// the fallback of `solve` must not hand back an all-`Failed` stone for such a design.
#[test]
fn above_the_plane_cap_a_missing_anchor_is_still_a_missing_anchor() {
    use pleochroma::geometry::meet_solver::Block;

    for with_target in [false, true] {
        let mut design = over_the_plane_cap(with_target);
        design.tiers.push(ConstraintTier {
            angle_deg: -41.0,
            name: "P".to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::MeetNamed(vec!["A".to_string()]),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        design.ensure_tier_ids();
        assert!(design.exceeds_plane_cap(), "the fixture is above the cap");

        let solve_error = design
            .solve()
            .expect_err("solve names the missing anchor, not an all-Failed stone");
        let with_error = design
            .solve_with(&SolveControl::default())
            .expect_err("solve_with names the missing anchor, not the cap");
        for error in [solve_error, with_error] {
            let DesignSolveError::MissingAnchor(missing) = error else {
                panic!("target {with_target}: expected MissingAnchor, got {error:?}");
            };
            assert_eq!(
                missing.blocks,
                vec![Block::Pavilion],
                "target {with_target}"
            );
        }
    }
}
