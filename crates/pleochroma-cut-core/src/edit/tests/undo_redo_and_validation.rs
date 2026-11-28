//! Multi-step undo/redo, out-of-range rejection, the redo-stack-clearing
//! rule, and how `Design::status`'s validation tracks edits through undo.

use super::fixtures::{fresh_design, tier};
use crate::edit::{Edit, EditError, History};
use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::SolidStatus};

/// A multi-step edit sequence, undone all the way back and redone all
/// the way forward, must reproduce the same design state at every step
/// -- not just the endpoints.
#[test]
fn multi_step_undo_redo_round_trips_at_every_step() {
    let mut design = fresh_design();
    let mut history = History::new();
    let mut snapshots = vec![design.clone()];

    for edit in [
        Edit::AddTier {
            index: 0,
            tier: tier("T", 0.0, MeetConstraint::ScaleReference(0.32), &[]),
        },
        Edit::AddTier {
            index: 1,
            tier: tier(
                "P1",
                -41.0,
                MeetConstraint::ScaleReference(0.65),
                &[0.0, 24.0, 48.0, 72.0],
            ),
        },
        Edit::ModifyTier {
            index: 0,
            tier: tier("T", 0.0, MeetConstraint::ScaleReference(0.30), &[]),
        },
    ] {
        history.apply(&mut design, edit).expect("edit must apply");
        snapshots.push(design.clone());
    }

    for snapshot in snapshots.iter().rev().skip(1) {
        assert!(history.undo(&mut design).unwrap());
        assert_eq!(&design, snapshot);
    }
    assert!(!history.can_undo());

    for snapshot in snapshots.iter().skip(1) {
        assert!(history.redo(&mut design).unwrap());
        assert_eq!(&design, snapshot);
    }
    assert!(!history.can_redo());
}

#[test]
fn out_of_range_index_is_rejected_without_mutating_the_design() {
    let mut design = fresh_design();
    let before = design.clone();
    let err = design
        .apply_edit(Edit::RemoveTier { index: 5 })
        .expect_err("must reject an out-of-range index");
    assert_eq!(err, EditError::at(5, 0));
    assert_eq!(design, before);
}

/// A new edit after an undo must discard the abandoned redo branch --
/// the standard editor rule, checked here because a stale redo entry
/// would otherwise replay against tier positions that no longer mean
/// what they meant when it was recorded.
#[test]
fn a_new_edit_after_undo_clears_the_redo_stack() {
    let mut design = fresh_design();
    let mut history = History::new();
    history
        .apply(
            &mut design,
            Edit::AddTier {
                index: 0,
                tier: tier("A", 0.0, MeetConstraint::ScaleReference(0.3), &[]),
            },
        )
        .expect("add must apply");
    history.undo(&mut design).unwrap();
    assert!(history.can_redo());

    history
        .apply(
            &mut design,
            Edit::AddTier {
                index: 0,
                tier: tier("B", 0.0, MeetConstraint::ScaleReference(0.3), &[]),
            },
        )
        .expect("add must apply");
    assert!(!history.can_redo());
}

/// Edits that pinch the solid to zero volume must report `Degenerate` through
/// `Design::status`, and undoing the pinch must close it again.
///
/// The arrangement is `preform.planes() ++ facet planes`, and the preform caps every
/// direction, so `Unbounded` is practically unreachable here. `Degenerate` (zero or
/// negative volume, or too few vertices) is the status to watch for. This test pinches the
/// preform's vertical extent with two zero-mast facets on opposite sides.
#[test]
fn validation_status_tracks_edits_through_undo() {
    let mut design = fresh_design();
    assert!(
        design.is_closed(),
        "a fresh design (preform alone) must close"
    );

    let mut history = History::new();
    history
        .apply(
            &mut design,
            Edit::AddTier {
                index: 0,
                tier: tier("T", 0.0, MeetConstraint::ScaleReference(0.0), &[]),
            },
        )
        .expect("add must apply");
    assert!(
        design.is_closed(),
        "a single mast-0.0 table facet only halves the preform's own height, not to zero"
    );

    history
        .apply(
            &mut design,
            Edit::AddTier {
                // Negative zero forces the pavilion (not crown) side --
                // see `StandardGemCuts::from_asc_schedule`'s doc comment
                // on the zero-angle sign convention.
                index: 1,
                tier: tier("C", -0.0, MeetConstraint::ScaleReference(0.0), &[]),
            },
        )
        .expect("add must apply");
    match design
        .status()
        .expect("both tiers are anchored, must solve")
    {
        SolidStatus::Degenerate { volume, .. } => {
            assert_eq!(volume, Some(0.0));
        }
        other => panic!(
            "expected Degenerate once both zero-mast facets pinch the solid flat, got {other:?}"
        ),
    }

    assert!(history.undo(&mut design).unwrap());
    assert!(design.is_closed(), "undo must restore closure");
}

/// An edit that carries a number that is not finite is refused, and the design is untouched.
#[test]
fn edits_with_non_finite_numbers_are_refused() {
    let mut design = fresh_design();
    design.tiers.push(tier(
        "P1",
        -41.0,
        MeetConstraint::ScaleReference(0.5),
        &[0.0],
    ));
    let before = design.clone();
    for edit in [
        Edit::AddTier {
            index: 0,
            tier: tier("X", f64::NAN, MeetConstraint::ScaleReference(0.5), &[0.0]),
        },
        Edit::ModifyTier {
            index: 0,
            tier: tier(
                "P1",
                -41.0,
                MeetConstraint::ScaleReference(0.5),
                &[f64::NAN],
            ),
        },
        Edit::SetIndices {
            index: 0,
            indices: vec![f64::INFINITY],
            detached: vec![],
        },
        Edit::RetargetAngles {
            changes: vec![(0, -41.0, f64::NAN)],
        },
        Edit::SetPreformYOffset { y_offset: f64::NAN },
        Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(f64::INFINITY),
        },
        Edit::SetCheaterOffset {
            index: 0,
            offset_deg: Some(f64::NAN),
        },
    ] {
        assert!(design.apply_edit(edit.clone()).is_err(), "{edit:?}");
        assert_eq!(design, before);
    }
}

/// Undoing and redoing one removal over and over keeps the recorded step the same size: each
/// pair used to nest it one batch deeper.
#[test]
fn repeated_undo_and_redo_of_a_removal_keeps_the_step_flat() {
    fn size(edit: &Edit) -> usize {
        match edit {
            Edit::Batch(steps) => 1 + steps.iter().map(size).sum::<usize>(),
            _ => 1,
        }
    }
    let mut design = fresh_design();
    let mut history = History::new();
    for (index, name) in ["P1", "P2"].into_iter().enumerate() {
        history
            .apply(
                &mut design,
                Edit::AddTier {
                    index,
                    tier: tier(name, -41.0, MeetConstraint::ScaleReference(0.5), &[0.0]),
                },
            )
            .expect("add must apply");
    }
    history
        .apply(&mut design, Edit::RemoveTier { index: 0 })
        .expect("remove must apply");
    let counter = design.next_tier_id;
    let mut first = None;
    for _ in 0..6 {
        assert!(history.undo(&mut design).unwrap());
        let undone = history.peek_redo().map(size).expect("a redo step");
        assert!(history.redo(&mut design).unwrap());
        let redone = history.peek_undo().map(size).expect("an undo step");
        let bound = *first.get_or_insert_with(|| undone.max(redone));
        assert!(
            undone <= bound && redone <= bound,
            "{undone} {redone} {bound}"
        );
    }
    // The restored tier keeps its own id, so no replay hands out another one.
    assert_eq!(design.next_tier_id, counter, "no replay allocates an id");
}
