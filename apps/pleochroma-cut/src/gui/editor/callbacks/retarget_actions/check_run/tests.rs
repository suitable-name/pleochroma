use super::*;
use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
use pleochroma_editor::{EditorSession, retarget::validity::{RetargetStrategy, ValidityStatus}};

fn ready(valid: bool) -> RetargetCheck {
    let validity = if valid {
        let mut validity = RetargetValidity::unchecked(&InvalidReason::NotClosed);
        validity.status = ValidityStatus::Valid;
        validity.strategy = RetargetStrategy::Anchored;
        validity.reasons.clear();
        validity
    } else {
        let mut validity = RetargetValidity::unchecked(&InvalidReason::GirdleGone);
        validity.status = ValidityStatus::Invalid;
        validity
    };
    RetargetCheck {
        candidate: valid.then(|| {
            Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            )
        }),
        baseline: None,
        validity,
        anchors: vec![AnchorChange {
            tier_index: 3,
            old_mast: 0.5,
            new_mast: 0.6,
        }],
        metrics: RetargetMetrics::default(),
    }
}

fn set(progress: Progress) -> ResultBasis {
    let at = EditorSession::fresh().current_design_id();
    CHECK.set(CheckSlot {
        progress,
        at: Some(at.clone()),
        ..CheckSlot::default()
    });
    ResultBasis::at(at)
}

// The slot's refusals and the failed-validation cache are tested in `slot_tests`.

fn some_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

#[test]
fn an_idle_slot_blocks_apply_without_a_validated_candidate() {
    let basis = set(Progress::Idle);
    assert!(matches!(apply_gate(&basis), ApplyGate::Unchecked));
    assert_eq!(
        validated_candidate_edit(&some_design()),
        Err("it has not been checked.".to_string())
    );
    assert_eq!(verdict_headline(&basis), None);
    assert_eq!(candidate_anchors(&basis), Ok(Vec::new()));
}

#[test]
fn an_unchecked_change_has_a_gate_of_its_own() {
    let _ = set(Progress::Done(Box::new(ready(true))));
    let other = ResultBasis::of(&EditorSession::fresh());
    assert!(matches!(apply_gate(&other), ApplyGate::Unchecked));
    assert_eq!(verdict_headline(&other), None);
    // The check of another design answers the edit with its own refusal.
    let refusal = validated_candidate_edit(&some_design()).expect_err("no baseline");
    assert_ne!(refusal, NOT_CHECKED);

    let basis = set(Progress::Done(Box::new(ready(false))));
    let ApplyGate::Blocked(headline) = apply_gate(&basis) else {
        panic!("an invalid check must block Apply");
    };
    assert_eq!(verdict_headline(&basis), Some(headline));
}

#[test]
fn a_running_check_holds_apply_and_the_comparison() {
    let basis = set(Progress::Checking);
    assert!(matches!(apply_gate(&basis), ApplyGate::Checking));
    assert!(candidate_anchors(&basis).is_err());
}

#[test]
fn a_valid_check_opens_apply_with_its_masts() {
    let basis = set(Progress::Done(Box::new(ready(true))));
    assert!(matches!(apply_gate(&basis), ApplyGate::Open));
    assert_eq!(candidate_anchors(&basis).expect("checked masts").len(), 1);
    assert!(!is_invalid(&basis));
}

#[test]
fn a_valid_verdict_without_a_candidate_blocks_apply() {
    let mut check = ready(true);
    check.candidate = None;
    let basis = set(Progress::Done(Box::new(check)));
    let ApplyGate::Blocked(headline) = apply_gate(&basis) else {
        panic!("a check without a candidate must block Apply");
    };
    assert_eq!(headline, "The check returned no candidate.");
}

#[test]
fn an_invalid_check_blocks_apply_but_still_allows_the_comparison() {
    let basis = set(Progress::Done(Box::new(ready(false))));
    match apply_gate(&basis) {
        ApplyGate::Blocked(headline) => {
            assert!(headline.starts_with("Not valid"), "{headline}");
        }
        _ => panic!("an invalid check must block Apply"),
    }
    assert!(is_invalid(&basis));
    assert_eq!(candidate_anchors(&basis).expect("not checking").len(), 1);
}

#[test]
fn a_result_for_another_design_never_leaks_its_masts() {
    let _ = set(Progress::Done(Box::new(ready(true))));
    let other = ResultBasis::of(&EditorSession::fresh());
    assert!(matches!(apply_gate(&other), ApplyGate::Unchecked));
    assert_eq!(verdict_headline(&other), None);
    assert_eq!(candidate_anchors(&other), Ok(Vec::new()));
}

#[test]
fn a_prevalidated_edit_is_returned_without_validating_again() {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    let design = Arc::new(Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: false,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![ConstraintTier {
            angle_deg: -40.0,
            name: "P1".to_string(),
            indices: vec![0.0, 24.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }],
    ));
    // This check has no baseline: validating it for real would be refused. Getting the
    // edit back therefore proves the stored answer was used.
    let _ = set(Progress::Done(Box::new(ready(true))));
    assert!(validated_candidate_edit(&design).is_err());
    let edit = Edit::Batch(Vec::new());
    CHECK.with_mut(|slot| slot.validated = Some((Arc::clone(&design), edit.clone())));
    assert_eq!(validated_candidate_edit(&design), Ok(edit.clone()));
    // An equal design in another allocation gets it too: the comparison is by value.
    assert_eq!(validated_candidate_edit(&Design::clone(&design)), Ok(edit));
    // Another design never gets the stored answer.
    let mut other = Design::clone(&design);
    other.tiers[0].angle_deg = -41.0;
    assert!(validated_candidate_edit(&other).is_err());
    // And a refused check prevalidates nothing.
    assert_eq!(try_prevalidate(&ready(false), &design), Ok(None));
}

/// A panic or an error while validating the edit refuses the
/// check (Apply denied, no edit kept) instead of unwinding past the worker, which left
/// the dialog on `Checking...`.
#[test]
fn a_failing_or_panicking_prevalidation_refuses_the_check() {
    let (check, edit) = settle_prevalidation(ready(true), |_| panic!("validation blew up"));
    assert!(!check.allows_apply());
    assert!(edit.is_none());
    let (check, edit) = settle_prevalidation(ready(true), |_| Err("does not close".to_string()));
    assert!(!check.allows_apply());
    assert!(edit.is_none());
    // A validation that passes leaves the check as it was.
    let (check, edit) = settle_prevalidation(ready(true), |_| Ok(None));
    assert!(check.allows_apply());
    assert!(edit.is_none());
}
