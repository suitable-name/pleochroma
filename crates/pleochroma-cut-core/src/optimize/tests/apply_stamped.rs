//! A stamped result through History: what each inconsistency refuses, and one Undo and Redo
//! of the three apply calls.

use super::{
    super::{
        AngleChange, OptimizeResult, apply_optimize_candidate, apply_optimize_outcome,
        apply_optimize_result, objective::to_gpu_planes,
    },
    fixtures::component_bits,
    stamped::{FOLLOWER, PAVILION, bipyramid, stamped_result, stretched},
};
use crate::{
    design::Design,
    edit::{Edit, EditError, EditRefusal, History},
    optimize::{ObjectiveFidelity, evaluate_objective},
};
use pleochroma::optics::materials::GemMaterial;
use std::sync::Arc;

/// The bipyramid after one rename, with that rename as the history before any apply.
fn worked_on() -> (Design, History) {
    let mut design = bipyramid();
    let mut history = History::new();
    let mut tier = design.tiers[PAVILION].clone();
    tier.name = "Q".to_string();
    history
        .apply(
            &mut design,
            Edit::ModifyTier {
                index: PAVILION,
                tier,
            },
        )
        .expect("renames");
    (design, history)
}

/// Runs `apply` on copies and checks it was refused without a trace.
fn refused(
    design: &Design,
    apply: impl FnOnce(&mut History, &mut Design) -> Result<usize, EditError>,
) -> EditError {
    let (_, mut history) = worked_on();
    let mut target = design.clone();
    let steps = (history.len_undo(), history.len_redo());
    let error = apply(&mut history, &mut target).expect_err("refused");
    assert_eq!(target, *design);
    assert!(target.tier_ids_eq(design));
    assert_eq!((history.len_undo(), history.len_redo()), steps);
    error
}

fn refused_result(design: &Design, result: &OptimizeResult) -> EditError {
    refused(design, |history, target| {
        apply_optimize_result(history, target, result)
    })
}

/// The design and a genuine result of two stretched states computed from it.
fn genuine() -> (Design, OptimizeResult) {
    let (design, _) = worked_on();
    let states = [1.03, 1.02].map(|axial| stretched(&design, axial, |_| true));
    let result = stamped_result(&design, &states);
    (design, result)
}

fn whole_design(error: &EditError) {
    assert_eq!(error.reason, EditRefusal::WholeDesign, "{error}");
    assert_eq!((error.index, error.tier_count), (0, 5));
}

/// Fails when a stale value is not named by its tier, or a change
/// of a driven tier is taken for a stale one.
#[test]
fn a_stale_parameter_is_refused_at_its_tier_and_a_driven_one_as_a_whole() {
    let (design, result) = genuine();
    let mut angle = result.clone();
    assert_eq!(angle.outcome.changes[1].index, 2);
    angle.outcome.changes[1].from_deg += 1e-9;
    let error = refused_result(&design, &angle);
    assert_eq!((error.index, error.tier_count), (2, 5));
    assert_ne!(error.reason, EditRefusal::WholeDesign);

    let mut mast = result.clone();
    assert_eq!(mast.mast_changes[3].index, 3);
    mast.mast_changes[3].from_mast += 1e-9;
    let error = refused_result(&design, &mast);
    assert_eq!((error.index, error.tier_count), (3, 5));
    let mut candidate = result.candidates[0].clone();
    candidate.mast_changes[3].from_mast += 1e-9;
    let error = refused(&design, |history, target| {
        apply_optimize_candidate(history, target, &candidate)
    });
    assert_eq!(error.index, 3);

    let mut driven = result;
    let from_deg = design.tiers[FOLLOWER].angle_deg;
    driven.outcome.changes.push(AngleChange {
        index: FOLLOWER,
        from_deg,
        to_deg: from_deg + 1.0,
    });
    whole_design(&refused_result(&design, &driven));
}

/// Fails when the check of the stamped masts is removed: without
/// candidates the outcome alone would apply its stamped depths and ignore the listed ones.
#[test]
fn listed_masts_that_differ_from_the_stamp_are_refused_without_candidates_too() {
    let (design, result) = genuine();
    let mut alone = result;
    alone.candidates.clear();
    let mut target = design.clone();
    let count = apply_optimize_result(&mut History::new(), &mut target, &alone)
        .expect("control: a result without candidates applies through its outcome");
    assert_eq!(count, 5);

    let mut moved = alone.clone();
    moved.mast_changes[0].to_mast += 1e-3;
    whole_design(&refused_result(&design, &moved));
    let mut short = alone.clone();
    short.mast_changes.pop();
    whole_design(&refused_result(&design, &short));
    let mut unstamped = alone;
    unstamped.outcome.provenance = None;
    whole_design(&refused_result(&design, &unstamped));
}

/// Fails when one of the three comparisons of the first candidate
/// with the result is removed: each tampered candidate below would apply on its own.
#[test]
fn a_first_candidate_that_differs_from_the_result_is_refused() {
    let (design, result) = genuine();
    let tampered: [fn(&mut OptimizeResult); 3] = [
        |r| r.candidates[0].changes.reverse(),
        |r| r.candidates[0].mast_changes.reverse(),
        |r| {
            let stamp = r.candidates[0].provenance.as_mut().expect("stamped");
            stamp.scoring = Arc::from("another scoring");
        },
    ];
    for tamper in tampered {
        let mut changed = result.clone();
        tamper(&mut changed);
        apply_optimize_candidate(
            &mut History::new(),
            &mut design.clone(),
            &changed.candidates[0],
        )
        .expect("control: only the comparison with the result can refuse this");
        whole_design(&refused_result(&design, &changed));
    }
    // The top-level list alone: the candidate still says otherwise.
    let mut short = result.clone();
    short.outcome.changes.pop();
    whole_design(&refused_result(&design, &short));
    let mut unstamped = result.clone();
    unstamped.candidates[0].provenance = None;
    whole_design(&refused_result(&design, &unstamped));
    whole_design(&refused(&design, |history, target| {
        apply_optimize_candidate(history, target, &unstamped.candidates[0])
    }));
    let mut target = design;
    let count = apply_optimize_result(&mut History::new(), &mut target, &result)
        .expect("the genuine result applies");
    assert_eq!(count, 5);
}

/// Fails when the stamped state or source is not compared, tier ids
/// included: every list and stamp agrees with each other here.
#[test]
fn a_stamp_that_no_longer_fits_the_design_or_its_own_state_is_refused() {
    let (design, result) = genuine();
    let tampered: [fn(&mut crate::optimize::OptimizationProvenance); 2] = [
        |stamp| stamp.candidate.push(' '),
        |stamp| stamp.source = Arc::from("another source"),
    ];
    for tamper in tampered {
        let mut changed = result.clone();
        tamper(changed.outcome.provenance.as_mut().expect("stamped"));
        tamper(changed.candidates[0].provenance.as_mut().expect("stamped"));
        whole_design(&refused_result(&design, &changed));
        whole_design(&refused(&design, |history, target| {
            apply_optimize_outcome(history, target, &changed.outcome)
        }));
        whole_design(&refused(&design, |history, target| {
            apply_optimize_candidate(history, target, &changed.candidates[0])
        }));
    }
    let mut renumbered = design.clone();
    renumbered.tier_ids.reverse();
    let mut renamed = design.clone();
    renamed.tiers[0].name = "Z".to_string();
    for drifted in [renumbered, renamed] {
        whole_design(&refused_result(&drifted, &result));
    }
    let mut own = design;
    apply_optimize_result(&mut History::new(), &mut own, &result)
        .expect("control: the genuine result applies to its own design");
}

/// The bits of the three figures of `design`, from its own planes.
fn score_of(design: &Design) -> [u32; 3] {
    let planes = to_gpu_planes(&design.planes().expect("solves"));
    let components = evaluate_objective(&planes, &GemMaterial::diamond(), ObjectiveFidelity::Fast)
        .expect("a closed stone is measured");
    component_bits(&components)
}

/// Applies the result of the state `expected` through each of the three calls on its own
/// copy, then undoes and redoes it, with the earlier rename still in the history.
fn three_apply_calls(expected: &Design, count: usize, label: &str) {
    let (design, _) = worked_on();
    let result = stamped_result(&design, std::slice::from_ref(expected));
    let original = bipyramid();
    let (before_score, after_score) = (score_of(&design), score_of(expected));
    for api in 0..3 {
        let (mut target, mut history) = worked_on();
        let steps = history.len_undo();
        let applied = match api {
            0 => apply_optimize_outcome(&mut history, &mut target, &result.outcome),
            1 => apply_optimize_result(&mut history, &mut target, &result),
            _ => apply_optimize_candidate(&mut history, &mut target, &result.candidates[0]),
        }
        .expect("a genuine result applies");
        assert_eq!(applied, count, "call {api}");
        assert_eq!(&target, expected, "call {api}");
        assert!(target.tier_ids_eq(expected), "call {api}");
        assert_eq!(
            target.planes().expect("solves"),
            expected.planes().expect("solves")
        );
        assert_eq!(score_of(&target), after_score, "call {api}");
        if count == 0 {
            assert_eq!(history.len_undo(), steps, "no history for no change");
            continue;
        }
        assert_eq!(history.len_undo(), steps + 1, "one step");
        assert_eq!(history.undo_label(), Some(label), "call {api}");

        assert!(history.undo(&mut target).expect("undoes"));
        assert_eq!(target, design, "call {api}");
        assert!(target.tier_ids_eq(&design));
        assert_eq!(score_of(&target), before_score, "call {api}");
        assert!(history.undo(&mut target).expect("undoes the rename"));
        assert_eq!(target, original, "the earlier history still works");
        assert!(history.redo(&mut target).expect("redoes the rename"));
        assert!(history.redo(&mut target).expect("redoes the apply"));
        assert_eq!(&target, expected, "call {api}");
        assert!(target.tier_ids_eq(expected));
    }
}

/// Fails when edits are counted instead of tiers (every tier has a
/// mast change and four an angle), the follower is not moved by its relation, or the outcome
/// loses its stamped masts.
#[test]
fn every_apply_call_makes_one_exact_step_for_a_driven_change_of_five_tiers() {
    let (design, _) = worked_on();
    let expected = stretched(&design, 1.03, |_| true);
    assert_ne!(
        expected.tiers[FOLLOWER].angle_deg, design.tiers[FOLLOWER].angle_deg,
        "the follower is driven along"
    );
    three_apply_calls(&expected, 5, "Optimize 5 tiers");
}

/// Fails when the angle and mast change of one tier count twice or
/// the label of one tier is plural.
#[test]
fn every_apply_call_names_one_changed_tier_in_the_singular() {
    let (design, _) = worked_on();
    let expected = stretched(&design, 1.03, |angle_deg| angle_deg < 0.0);
    three_apply_calls(&expected, 1, "Optimize 1 tier");
}

/// Fails when a result that changes nothing records a step.
#[test]
fn every_apply_call_records_nothing_for_a_result_that_changes_nothing() {
    let (design, _) = worked_on();
    three_apply_calls(&design, 0, "");
}
