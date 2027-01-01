//! Multi-step undo/redo, out-of-range rejection, the redo-stack-clearing
//! rule, and how `Design::status`'s validation tracks edits through undo.

use super::fixtures::{fresh_design, groove, three_tier_design, tier};
use crate::{
    design::Design,
    edit::{Edit, EditError, History},
};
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
            // A flattened solid has side faces with two corners and no ring,
            // so the shell does not close and carries no accepted volume (`volume_from_rings`):
            // `None`, as `SolidStatus::Degenerate` documents for a sum that is not a volume.
            assert_eq!(volume, None);
        }
        other => panic!(
            "expected Degenerate once both zero-mast facets pinch the solid flat, got {other:?}"
        ),
    }

    assert!(history.undo(&mut design).unwrap());
    assert!(design.is_closed(), "undo must restore closure");
}

/// An edit that carries a number that is not finite is refused, and the design is
/// untouched.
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
        Edit::SetConstraint {
            index: 0,
            constraint: MeetConstraint::ScaleReference(f64::NAN),
        },
        Edit::SetGearIndexOffset {
            teeth: f64::INFINITY,
        },
    ] {
        assert!(design.apply_edit(edit.clone()).is_err(), "{edit:?}");
        assert_eq!(design, before);
    }
}

#[test]
fn an_index_offset_that_is_not_finite_is_refused() {
    let mut design = fresh_design();
    let before = design.clone();
    let refusal = EditError::whole_design(design.tiers.len());
    for teeth in [f64::NAN, f64::INFINITY] {
        assert_eq!(
            design.apply_edit(Edit::SetGearIndexOffset { teeth }),
            Err(refusal.clone())
        );
        assert_eq!(design, before);
    }
    assert!(
        design
            .apply_edit(Edit::SetGearIndexOffset { teeth: 2.5 })
            .is_ok()
    );
    assert!(
        design
            .apply_edit(Edit::SetDesignText {
                headers: Vec::new(),
                footnotes: Vec::new(),
            })
            .is_ok()
    );
}

/// The number of edits in `edit`, counting every nested batch and itself.
fn step_size(edit: &Edit) -> usize {
    match edit {
        Edit::Batch(steps) => 1 + steps.iter().map(step_size).sum::<usize>(),
        _ => 1,
    }
}

/// Undoes and redoes the last step of `history` `pairs` times and checks that the recorded step
/// never grows past its first size and that no replay hands out an id.
fn assert_replays_stay_flat(design: &mut Design, history: &mut History, pairs: usize) {
    let counter = (design.next_tier_id, design.concave_tier_ids.clone());
    let mut first = None;
    for _ in 0..pairs {
        assert!(history.undo(design).unwrap());
        let undone = history.peek_redo().map(step_size).expect("a redo step");
        assert!(history.redo(design).unwrap());
        let redone = history.peek_undo().map(step_size).expect("an undo step");
        let bound = *first.get_or_insert_with(|| undone.max(redone));
        assert!(
            undone <= bound && redone <= bound,
            "{undone} {redone} {bound}"
        );
        assert!(
            history.peek_undo().is_some_and(
                |edit| !matches!(edit, Edit::Batch(steps) if steps.iter().any(|s| matches!(s, Edit::Batch(_))))
            ),
            "the step holds no nested batch"
        );
    }
    assert_eq!(design.next_tier_id, counter.0, "no replay allocates an id");
    assert_eq!(design.concave_tier_ids, counter.1);
}

/// A removed tier with a note and a cheater offset comes back as one flat batch under its
/// own id, however many times the step is replayed.
#[test]
fn repeated_replays_of_a_removal_with_annotations_keep_the_step_flat() {
    let mut design = three_tier_design();
    let mut history = History::new();
    history
        .apply(&mut design, Edit::RemoveTier { index: 1 })
        .expect("the tier with a note goes");
    history
        .apply(&mut design, Edit::RemoveTier { index: 1 })
        .expect("the tier with a cheater offset goes");
    assert_replays_stay_flat(&mut design, &mut history, 8);
}

/// The same for a concave tier, whose removal also puts it back under its own id.
#[test]
fn repeated_replays_of_a_concave_removal_keep_the_step_flat() {
    let mut design = three_tier_design();
    let mut history = History::new();
    history
        .apply(
            &mut design,
            Edit::AddConcaveTier {
                index: 0,
                tier: groove(&[0.0, 24.0]),
            },
        )
        .expect("the groove is added");
    history
        .apply(&mut design, Edit::RemoveConcaveTier { index: 0 })
        .expect("the groove goes");
    assert_replays_stay_flat(&mut design, &mut history, 8);
}

/// Undoing and redoing one removal over and over keeps the recorded step the same size:
/// no pair may nest it one batch deeper.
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
