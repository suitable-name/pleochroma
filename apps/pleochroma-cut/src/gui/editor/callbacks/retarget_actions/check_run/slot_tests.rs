//! Tests of the check slot's refusals: what Apply holds a check to
//! and how a failed validation is kept.

use super::super::{
    RETARGET_ASYNC, next_run_id,
    optimize_run::{PROBE_SERIAL, claim_probe_for_test},
    release_window_state, shift_seed,
};
use super::*;
use crate::gui::window_local;
use pleochroma_cut_core::{MaterialSelection, PreformSpec};
use std::sync::Arc;
use pleochroma_editor::retarget::{
    CrownShift, build_plan, view::resolved_material_from_selection_for_design,
};
use pleochroma_editor::{EditorSession, retarget::validity::{RetargetStrategy, ValidityStatus}};

fn ready(valid: bool) -> RetargetCheck {
    let mut validity = RetargetValidity::unchecked(&InvalidReason::NotClosed);
    if valid {
        validity.status = ValidityStatus::Valid;
        validity.strategy = RetargetStrategy::Unchanged;
        validity.reasons.clear();
    } else {
        validity.status = ValidityStatus::Invalid;
    }
    RetargetCheck {
        candidate: valid.then(design),
        baseline: None,
        validity,
        anchors: Vec::new(),
        metrics: RetargetMetrics::default(),
    }
}

fn design() -> Design {
    Design::fresh(PreformSpec::cylinder(96, 1.5, 1.0, 1.5), 96, 8, 1.54)
}

fn named(name: &str) -> CheckedTarget {
    CheckedTarget::of(
        &MaterialSelection {
            name: Some(name.to_string()),
            ..MaterialSelection::none()
        },
        &[],
    )
}

#[test]
fn the_slot_refuses_a_drifted_target_or_source_for_its_design_only() {
    let source = Arc::new(design());
    let at = EditorSession::fresh().current_design_id();
    let basis = ResultBasis::at(at.clone());
    let other = ResultBasis::of(&EditorSession::fresh());
    set_check_for_test(Some(at.clone()), Some(ready(true)));
    CHECK.with_mut(|slot| slot.bind_request(3, at.clone(), named("Ruby"), &source));

    assert_eq!(refusal_for(&basis, &named("Ruby"), &source), None);
    assert_eq!(
        refusal_for(&basis, &named("Sapphire"), &source),
        Some(ApplyRefusal::TargetDrifted)
    );
    let mut edited = Design::clone(&source);
    edited.meta.refractive_index += 0.01;
    assert_eq!(
        refusal_for(&basis, &named("Ruby"), &edited),
        Some(ApplyRefusal::DesignDiffers)
    );
    assert!(matches!(status_for(&basis), CheckStatus::Done { .. }));
    assert!(matches!(apply_gate(&basis), ApplyGate::Open));

    assert_eq!(refusal_for(&other, &named("Sapphire"), &edited), None);
    assert!(matches!(status_for(&other), CheckStatus::Idle));
    assert!(
        matches!(apply_gate(&other), ApplyGate::Unchecked),
        "another document cannot use this check"
    );
    CHECK.with(|slot| {
        assert_eq!((slot.serial, slot.at.as_ref()), (3, Some(&at)));
    });
}

#[test]
fn a_carried_basis_can_use_its_original_design_check() {
    let mut session = EditorSession::with_history(
        pleochroma_editor::templates::gallery_design(1).expect("a template design"),
        pleochroma_cut_core::History::new(),
    );
    let first = session.current_design_id();
    let mut basis = ResultBasis::of(&session);
    session
        .apply(Edit::SetTierNote { index: 0, note: Some("Kept".into()) })
        .expect("the note applies");
    assert!(basis.carry_over(&first, &session));
    set_check_for_test(Some(first), Some(ready(true)));
    assert!(matches!(apply_gate(&basis), ApplyGate::Open));
}

#[test]
fn the_retarget_state_is_released_with_the_window() {
    let at = EditorSession::fresh().current_design_id();
    let key = (7, true, 1.76_f64.to_bits());
    set_check_for_test(Some(at.clone()), Some(ready(true)));
    let run_id = next_run_id();
    let sapphire = MaterialSelection {
        name: Some("Sapphire".into()),
        ..MaterialSelection::none()
    };
    let target = resolved_material_from_selection_for_design(&sapphire, &[], &design())
        .expect("a built-in material");
    let proposal = build_plan(&design(), &target, CrownShift::default(), &[])
        .expect("the design names a typed index")
        .proposal();
    RETARGET_ASYNC.with_mut(|run| {
        run.pending = Some((proposal, ResultBasis::at(at.clone())));
        run.run_id = run_id;
    });
    assert!(claim_probe_for_test(key));
    shift_seed::install(&Arc::new(design()), &ready(true), None);
    let registered = window_local::registered();
    for name in ["RETARGET_ASYNC", "CHECK", "PROBED", "SEED"] {
        assert!(
            registered.iter().any(|held| held.ends_with(&format!(" {name}"))),
            "{name} is registered: {registered:?}"
        );
    }
    let check_serial = CHECK_SERIAL.load(AtomicOrdering::SeqCst);
    let probe_serial = PROBE_SERIAL.load(AtomicOrdering::SeqCst);

    release_window_state();
    window_local::release_all();
    let left = window_local::registered();
    assert!(
        !left.iter().any(|held| held.contains("retarget_actions")),
        "{left:?}"
    );

    assert!(matches!(status_for(&ResultBasis::at(at)), CheckStatus::Idle));
    assert!(RETARGET_ASYNC.peek(|run| run.pending.is_none()));
    assert!(claim_probe_for_test(key));
    assert!(shift_seed::preview(&design()).is_none());
    assert!(CHECK_SERIAL.load(AtomicOrdering::SeqCst) > check_serial);
    assert!(PROBE_SERIAL.load(AtomicOrdering::SeqCst) > probe_serial);
    assert!(next_run_id() > run_id + 1);
    // A second release finds nothing left and only counts on.
    release_window_state();
    window_local::release_all();
}

/// An option that allows Apply but arrives without its validated edit
/// is refused up front; one with its edit, or one refused anyway, is left alone.
#[test]
fn an_allowed_check_without_a_validated_edit_is_refused_before_it_reaches_the_slot() {
    let edit = (Arc::new(design()), Edit::Batch(Vec::new()));
    assert!(!refuse_unvalidated(ready(true), None).allows_apply());
    assert!(refuse_unvalidated(ready(true), Some(&edit)).allows_apply());
    assert!(!refuse_unvalidated(ready(false), Some(&edit)).allows_apply());
}

#[test]
fn the_slot_and_the_worker_share_one_design() {
    let source = Arc::new(design());
    let custom = Arc::new(vec![GemMaterial::diamond()]);
    let ruby = MaterialSelection {
        name: Some("Ruby".into()),
        ..MaterialSelection::none()
    };
    let target = resolved_material_from_selection_for_design(&ruby, &[], &source)
        .expect("a built-in material");
    let plan = Arc::new(
        build_plan(&source, &target, CrownShift::default(), &[])
            .expect("the design names a typed index"),
    );
    let at = EditorSession::fresh().current_design_id();
    let mut slot = CheckSlot::default();
    slot.bind_request(3, at.clone(), named("Ruby"), &source);
    let kept = slot.source.as_ref().expect("the slot keeps the source");
    assert!(Arc::ptr_eq(kept, &source));
    for allowance in [true, false] {
        let job = check_job(&source, &plan, &custom, allowance, 3, at.clone());
        assert!(Arc::ptr_eq(&job.design, &source));
        assert!(Arc::ptr_eq(&job.plan, &plan));
        assert!(Arc::ptr_eq(&job.custom, &custom));
        assert_eq!(job.girdle_allowance, allowance);
        assert_eq!(job.serial, 3);
    }
}

#[test]
fn the_held_analysis_is_handed_out_without_a_judgement() {
    CHECK.set(CheckSlot::default());
    assert!(cached_original().is_none());

    let analysis: Arc<AnalysisResult> = Arc::new(Err(InvalidReason::NotClosed));
    let id = EditorSession::fresh().current_design_id();
    CHECK.with_mut(|slot| slot.analysis = Some((id, Arc::clone(&analysis))));
    let held = cached_original().expect("the analysis is held");
    assert!(Arc::ptr_eq(&held, &analysis));
    window_local::release_all();
}

/// A failed validation is kept for its design; the UI thread gets the
/// same answer again without validating again.
#[test]
fn a_failed_validation_is_remembered_for_its_design() {
    let design = design();
    set_check_for_test(
        Some(EditorSession::fresh().current_design_id()),
        Some(ready(true)),
    );
    let first = validated_candidate_edit(&design).expect_err("no baseline, no edit");
    CHECK.with(|slot| {
        let kept = slot
            .refused
            .as_ref()
            .map(|(held, message)| (held.as_ref() == &design, message.clone()));
        assert_eq!(kept, Some((true, first.clone())));
    });
    assert_eq!(validated_candidate_edit(&design), Err(first));
}
