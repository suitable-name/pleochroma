//! [`crate::edit::History::apply_coalescing`]: merging consecutive
//! same-key calls within a time window into one undo step, and the ways that
//! merge is NOT allowed to happen (window elapsed, different key, an ordinary
//! `apply` in between, or an explicit `end_coalesce_run`).

use super::fixtures::{fresh_design, tier};
use crate::edit::{Edit, History};
use pleochroma::geometry::meet_solver::MeetConstraint;
use std::time::Duration;

/// An arbitrary, non-zero timestamp origin: `apply_coalescing` only ever compares
/// differences between successive timestamps, so the origin must not matter.
const ORIGIN: Duration = Duration::from_secs(12_345);

#[test]
fn apply_coalescing_merges_consecutive_calls_with_the_same_key_into_one_undo_step() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let before = design.clone();
    let mut history = History::new();
    let t0 = ORIGIN;

    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.1, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0,
        )
        .expect("first nudge must apply");
    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.2, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0 + Duration::from_millis(100),
        )
        .expect("second nudge must apply");
    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.3, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0 + Duration::from_millis(200),
        )
        .expect("third nudge must apply");
    assert_eq!(design.tiers[0].angle_deg, -40.3);

    // Three coalesced calls, one undo step: this must revert all the way back to
    // BEFORE the first nudge, not just undo the third.
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert!(!history.can_undo());
}

/// One undo of a merged run followed by one redo brings back the last value of the run,
/// and a further undo restores the design from before the run (the merged step is one step both
/// ways).
#[test]
fn a_merged_run_redoes_to_its_last_value_in_one_step() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let before = design.clone();
    let mut history = History::new();
    for (step, angle) in [-40.1, -40.2, -40.3].into_iter().enumerate() {
        history
            .apply_coalescing(
                &mut design,
                Edit::ModifyTier {
                    index: 0,
                    tier: tier("P1", angle, MeetConstraint::ScaleReference(0.5), &[]),
                },
                1,
                ORIGIN + Duration::from_millis(100 * step as u64),
            )
            .expect("every nudge must apply");
    }
    let after = design.clone();
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
    assert!(history.redo(&mut design).unwrap());
    assert_eq!(design, after, "one redo replays the whole merged run");
    assert!(!history.can_redo());
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before);
}

/// A call in the same run that writes something the first did not (a second tier) is a step of
/// its own, so undoing the run restores every tier it touched.
#[test]
fn apply_coalescing_does_not_merge_an_edit_that_reaches_more_than_the_kept_one() {
    let mut design = fresh_design();
    for name in ["P1", "P2"] {
        design
            .tiers
            .push(tier(name, -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    }
    let before = design.clone();
    let mut history = History::new();
    history
        .apply_coalescing(
            &mut design,
            Edit::RetargetAngles {
                changes: vec![(0, -40.0, -40.5)],
            },
            1,
            ORIGIN,
        )
        .expect("first nudge must apply");
    history
        .apply_coalescing(
            &mut design,
            Edit::Batch(vec![
                Edit::RetargetAngles {
                    changes: vec![(0, -40.5, -41.0)],
                },
                Edit::RetargetAngles {
                    changes: vec![(1, -40.0, -41.0)],
                },
            ]),
            1,
            ORIGIN + Duration::from_millis(100),
        )
        .expect("second nudge must apply");
    assert_eq!(
        history.len_total(),
        2,
        "the wider edit is a step of its own"
    );
    while history.undo(&mut design).unwrap() {}
    assert_eq!(design, before);
}

/// A call whose inverse reaches fewer places than the kept batch (the later
/// steps of a depth drag that cleared a target on its first step) merges into it, so one undo
/// restores the target too.
#[test]
fn apply_coalescing_merges_an_edit_that_reaches_fewer_places_than_the_kept_batch() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    design.ensure_tier_ids();
    let target = Some(crate::design::TierTarget::DepthMm(1.0));
    design
        .apply_edit(Edit::SetTierTarget { index: 0, target })
        .expect("the target applies");
    let before = design.clone();
    let mut history = History::new();
    let pin = |mast: f64| Edit::SetConstraint {
        index: 0,
        constraint: MeetConstraint::ScaleReference(mast),
    };
    history
        .apply_coalescing(
            &mut design,
            Edit::Batch(vec![
                Edit::SetTierTarget {
                    index: 0,
                    target: None,
                },
                pin(0.6),
            ]),
            1,
            ORIGIN,
        )
        .expect("the first pin applies");
    history
        .apply_coalescing(&mut design, pin(0.7), 1, ORIGIN + Duration::from_millis(50))
        .expect("the second pin applies");
    assert_eq!(
        history.len_total(),
        1,
        "the lone constraint merges into the batch"
    );
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design, before,
        "one undo restores the constraint and the target"
    );
}

#[test]
fn apply_coalescing_starts_a_new_undo_step_once_the_window_elapses() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let mut history = History::new();
    let t0 = ORIGIN;

    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.1, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0,
        )
        .expect("first nudge must apply");
    // Past the 500ms window -- must NOT merge with the call above.
    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.2, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0 + Duration::from_millis(600),
        )
        .expect("second nudge must apply");

    // Two separate undo steps: the first undo only reverts the second nudge.
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design.tiers[0].angle_deg, -40.1);
    assert!(history.can_undo());
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design.tiers[0].angle_deg, -40.0);
    assert!(!history.can_undo());
}

#[test]
fn apply_coalescing_with_a_different_key_starts_a_new_undo_step() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    design
        .tiers
        .push(tier("P2", -35.0, MeetConstraint::ScaleReference(0.6), &[]));
    let mut history = History::new();
    let t0 = ORIGIN;

    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.1, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0,
        )
        .expect("first tier's nudge must apply");
    // A different tier's nudge (different key), well within the window -- must still
    // get its own undo step rather than merging with tier 0's.
    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 1,
                tier: tier("P2", -35.1, MeetConstraint::ScaleReference(0.6), &[]),
            },
            2,
            t0 + Duration::from_millis(50),
        )
        .expect("second tier's nudge must apply");

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design.tiers[1].angle_deg, -35.0);
    assert_eq!(
        design.tiers[0].angle_deg, -40.1,
        "tier 0's nudge must still stand"
    );
    assert!(history.can_undo());
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design.tiers[0].angle_deg, -40.0);
}

#[test]
fn an_ordinary_apply_between_two_coalescing_calls_breaks_the_merge() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let mut history = History::new();
    let t0 = ORIGIN;

    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.1, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0,
        )
        .expect("nudge must apply");
    // An ordinary apply (e.g. a Save Tier click) in between, same design/instant.
    history
        .apply(
            &mut design,
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(8.0),
            },
        )
        .expect("ordinary apply must succeed");
    // A same-key coalescing call right after must NOT merge across the apply above.
    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.2, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0 + Duration::from_millis(10),
        )
        .expect("nudge after an ordinary apply must apply");

    // Three real undo steps: the second nudge, the girdle-width change, then the
    // first nudge -- none of them merged together.
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design.tiers[0].angle_deg, -40.1);
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design.girdle_diameter_mm, None);
    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design.tiers[0].angle_deg, -40.0);
    assert!(!history.can_undo());
}

/// [`crate::edit::History::with_coalesce_window`] lets a caller pick a window other than the
/// crate-wide 500ms default. Here the window is short enough that two calls 100ms apart do
/// not merge.
#[test]
fn with_coalesce_window_uses_the_given_window_instead_of_the_default() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let mut history = History::with_coalesce_window(Duration::from_millis(50));
    let t0 = ORIGIN;

    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.1, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0,
        )
        .expect("first nudge must apply");
    // 100ms > this history's own 50ms window -- must NOT merge.
    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.2, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0 + Duration::from_millis(100),
        )
        .expect("second nudge must apply");

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design.tiers[0].angle_deg, -40.1,
        "only the second nudge undoes"
    );
    assert!(history.can_undo());
}

/// [`crate::edit::History::end_coalesce_run`] ends a coalescing run
/// explicitly, so a call with the SAME key that would otherwise merge (well
/// inside the window) starts a fresh undo step instead once a caller has named
/// its own interaction boundary (e.g. pointer release).
#[test]
fn end_coalesce_run_stops_the_next_same_key_call_from_merging() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let mut history = History::new();
    let t0 = ORIGIN;

    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.1, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0,
        )
        .expect("first nudge must apply");
    history.end_coalesce_run();
    // Same key, well inside the 500ms window -- would merge without the explicit
    // end_coalesce_run above.
    history
        .apply_coalescing(
            &mut design,
            Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -40.2, MeetConstraint::ScaleReference(0.5), &[]),
            },
            1,
            t0 + Duration::from_millis(10),
        )
        .expect("second nudge must apply");

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design.tiers[0].angle_deg, -40.1,
        "only the second nudge undoes"
    );
    assert!(history.can_undo());
}

/// The caller-supplied `Duration` timestamp keeps `Instant`'s semantics at both
/// edges: a gap of exactly the window still merges (`<=`), and a timestamp EARLIER
/// than the previous one (a clock that stepped back) counts as zero elapsed time, so
/// it merges too rather than underflowing.
#[test]
fn apply_coalescing_merges_at_exactly_the_window_and_on_a_backward_step() {
    let mut design = fresh_design();
    design
        .tiers
        .push(tier("P1", -40.0, MeetConstraint::ScaleReference(0.5), &[]));
    let before = design.clone();
    let mut history = History::new();
    let nudges = [
        (-40.1, ORIGIN),
        (-40.2, ORIGIN + Duration::from_millis(500)),
        (-40.3, ORIGIN + Duration::from_millis(400)),
    ];

    for (angle, now) in nudges {
        history
            .apply_coalescing(
                &mut design,
                Edit::ModifyTier {
                    index: 0,
                    tier: tier("P1", angle, MeetConstraint::ScaleReference(0.5), &[]),
                },
                1,
                now,
            )
            .expect("nudge must apply");
    }
    assert_eq!(design.tiers[0].angle_deg, -40.3);

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(design, before, "all three nudges form one undo step");
    assert!(!history.can_undo());
}
