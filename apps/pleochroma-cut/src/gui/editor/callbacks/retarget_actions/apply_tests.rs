//! Apply commits only the geometry that a completed preservation check accepted.
use super::{
    RETARGET_ASYNC,
    apply::{
        RetargetApplyError, apply_pending_retarget, held_proposal, setup_retarget_apply_callback,
    },
    apply_refusal::Refusal,
    check_run::{
        ApplyGate, apply_gate, begin_check, set_bound_check_for_test, set_check_for_test,
    },
    checked_target::CheckedTarget,
    compare_hooks::retarget_compare_inputs,
    optimize_run::{file_finished_for_test, finished_basis_for_test},
    shift_seed,
};
use crate::{
    RetargetModel,
    gui::editor::{
        callbacks::test_window::TestWindow,
        state::{EditorState, design_material_options},
    },
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::ExternalProportions};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, History, MaterialSelection, PreformSpec, ScheduleMeta,
    StoneRenderEffects,
};
use pleochroma_editor::{
    EditorSession, HistoryDesignId, ResultBasis,
    retarget::{
        CrownShift, RetargetProposal, build_plan,
        check::{CheckInputs, MetricsRequest, RetargetCheck, check_retarget},
        validity::{InvalidReason, RetargetValidity, ValidityStatus},
        view::resolved_material_from_selection_for_design,
    },
};

/// Isolate the thread-local worker result even when an assertion unwinds.
struct HeldCheck;

impl HeldCheck {
    fn new(at: Option<HistoryDesignId>, check: Option<RetargetCheck>) -> Self {
        set_check_for_test(at, check);
        Self
    }
}

impl Drop for HeldCheck {
    fn drop(&mut self) {
        set_check_for_test(None, None);
    }
}

struct ShiftFixture {
    state: EditorState,
    proposal: RetargetProposal,
    check: RetargetCheck,
    material: MaterialSelection,
}

/// A 1.72 to sapphire brilliant with closed geometry. It needs checked mast changes,
/// including the table.
fn checked_shift() -> ShiftFixture {
    checked_shift_between(None, "Sapphire")
}

/// [`checked_shift`] from a design that names `source` (with that material's look, as a pick
/// leaves it) to the material `target`.
fn checked_shift_between(source: Option<&str>, target_name: &str) -> ShiftFixture {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: source.map(str::to_owned),
        refractive_index_override: Some(1.72),
        ..MaterialSelection::default()
    };
    if let Some(source) = source {
        design.render_effects = look_of(source);
    }
    let material = MaterialSelection {
        name: Some(target_name.to_owned()),
        refractive_index_override: Some(1.7681),
        ..MaterialSelection::default()
    };
    let target = resolved_material_from_selection_for_design(&material, &[], &design)
        .expect("a built-in material");
    let plan = build_plan(&design, &target, CrownShift::default(), &[])
        .expect("the design names a typed index");
    let check = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    assert!(check.allows_apply(), "{:?}", check.validity.reasons);
    check
        .validated_edit(&design)
        .expect("a certified Shift candidate");
    let mut state = EditorState::fresh();
    state.session = EditorSession::with_history(design, History::new());
    ShiftFixture {
        state,
        proposal: plan.proposal(),
        check,
        material,
    }
}

#[test]
fn apply_pending_retarget_commits_the_checked_geometry_and_solves() {
    let ShiftFixture {
        mut state,
        proposal,
        check,
        ..
    } = checked_shift();
    let original = state.design.clone();
    let accepted = check.candidate.clone().expect("checked geometry");
    let count = proposal.rows.len();
    assert_ne!(
        accepted.tiers, original.tiers,
        "this fixture must actually move"
    );
    let at = state.current_design_id();
    let _held = HeldCheck::new(Some(at.clone()), Some(check));
    let applied = apply_pending_retarget(&mut state, &(proposal, ResultBasis::at(at)), None)
        .unwrap_or_else(|_| panic!("the current checked candidate must apply"));
    assert_eq!(applied, count);
    assert_eq!(state.design, accepted);
    assert!(state.design.solve().is_ok());
    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design, original);
    assert!(
        !state.history().can_undo(),
        "angles and masts form one edit"
    );
}

#[test]
fn apply_pending_retarget_combines_a_material_change_into_one_undo_step() {
    let ShiftFixture {
        mut state,
        proposal,
        check,
        material,
    } = checked_shift();
    let original = state.design.clone();
    let mut accepted = check.candidate.clone().expect("checked geometry");
    accepted.material = material.clone();
    let at = state.current_design_id();
    let _held = HeldCheck::new(Some(at.clone()), Some(check));
    apply_pending_retarget(&mut state, &(proposal, ResultBasis::at(at)), Some(&material))
        .unwrap_or_else(|_| panic!("checked geometry and material must apply"));
    assert_eq!(state.design, accepted);
    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design, original);
    assert!(!state.history().can_undo());
    assert!(state.redo().unwrap().is_some());
    assert_eq!(state.design, accepted);
}

#[test]
fn apply_pending_retarget_commits_checked_masts_angles_and_material_together() {
    let ShiftFixture {
        mut state,
        proposal,
        check,
        material,
    } = checked_shift();
    let original = state.design.clone();
    let anchors = check.anchors.clone();
    assert!(
        anchors
            .iter()
            .any(|a| (a.new_mast - a.old_mast).abs() > 1e-9)
    );
    let at = state.current_design_id();
    let _held = HeldCheck::new(Some(at.clone()), Some(check));
    apply_pending_retarget(&mut state, &(proposal, ResultBasis::at(at)), Some(&material))
        .unwrap_or_else(|_| panic!("checked mast changes must apply"));
    for anchor in anchors {
        assert!(matches!(
            state.design.tiers[anchor.tier_index].constraint,
            MeetConstraint::ScaleReference(mast) if (mast - anchor.new_mast).abs() < 1e-12
        ));
    }
    assert_eq!(state.design.material, material);
    assert!(state.undo().unwrap().is_some());
    assert_eq!(state.design, original);
    assert!(!state.history().can_undo());
}

#[test]
fn a_refused_apply_keeps_the_proposal() {
    let ShiftFixture {
        mut state,
        proposal,
        mut check,
        ..
    } = checked_shift();
    check.baseline = None;
    let original = state.design.clone();
    let at = state.current_design_id();
    state.pending_retarget = Some((proposal, ResultBasis::at(at.clone())));
    let _held = HeldCheck::new(Some(at), Some(check));

    let pending = held_proposal(&state, false).expect("the proposal is held");
    let result = apply_pending_retarget(&mut state, &pending, None);
    assert!(matches!(result, Err(RetargetApplyError::Unusable(text)) if !text.is_empty()));
    assert_eq!(held_proposal(&state, false), Some(pending));
    assert_eq!(state.design, original);
    assert!(!state.history().can_undo());
}

/// The designs of the three Retarget holders: the dialog's proposal, the picked option and
/// the finished search.
fn held_bases(state: &EditorState) -> [Option<ResultBasis>; 3] {
    [
        state
            .pending_retarget
            .as_ref()
            .map(|(_, basis)| basis.clone()),
        RETARGET_ASYNC.with(|run| run.pending.as_ref().map(|(_, basis)| basis.clone())),
        finished_basis_for_test(),
    ]
}

#[test]
fn a_retarget_proposal_and_its_search_survive_a_printed_figure() {
    let lw = Some(ExternalProportions {
        lw: Some(1.3),
        ..ExternalProportions::default()
    });
    let mut empty = EditorState::fresh();
    let before = empty.current_design_id();
    empty
        .set_printed_proportions(lw)
        .expect("the step applies")
        .expect("the figures differ");
    empty.keep_results_current(&before);
    assert_eq!(held_bases(&empty), [None, None, None]);

    for girdle_between in [false, true] {
        let ShiftFixture {
            mut state,
            proposal,
            check,
            material,
        } = checked_shift();
        let at = state.current_design_id();
        let basis = ResultBasis::at(at.clone());
        state.pending_retarget = Some((proposal.clone(), basis.clone()));
        RETARGET_ASYNC.with_mut(|run| run.pending = Some((proposal, basis)));
        let target = resolved_material_from_selection_for_design(&material, &[], &state.design)
            .expect("a built-in material");
        let plan = build_plan(&state.design, &target, CrownShift::default(), &[])
            .expect("the design names a typed index");
        file_finished_for_test(
            plan,
            state.design.clone(),
            at.clone(),
            state.session.design_watch(),
        );
        let _held = HeldCheck::new(Some(at), Some(check));
        if girdle_between {
            state
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(7.0),
                })
                .expect("the width applies");
        }
        let before = state.current_design_id();
        state
            .set_printed_proportions(lw)
            .expect("the step applies")
            .expect("the figures differ");
        state.keep_results_current(&before);

        let now = state.current_design_id();
        for held in held_bases(&state) {
            let basis = held.expect("filed");
            assert_eq!(basis.describes(&now), !girdle_between);
            if !girdle_between {
                assert!(matches!(apply_gate(&basis), ApplyGate::Open));
            }
        }
        RETARGET_ASYNC.with_mut(|run| run.pending = None);
    }
}

#[test]
fn each_stage_holds_only_its_own_proposal() {
    let ShiftFixture {
        mut state,
        proposal,
        ..
    } = checked_shift();
    let basis = ResultBasis::at(state.current_design_id());
    RETARGET_ASYNC.with_mut(|run| run.pending = None);

    state.pending_retarget = Some((proposal.clone(), basis.clone()));
    assert!(held_proposal(&state, false).is_some());
    assert!(held_proposal(&state, true).is_none());

    state.pending_retarget = None;
    RETARGET_ASYNC.with_mut(|run| run.pending = Some((proposal, basis)));
    assert!(held_proposal(&state, false).is_none());
    assert!(held_proposal(&state, true).is_some());
    RETARGET_ASYNC.with_mut(|run| run.pending = None);
}

/// Fills the dialog's target list and picks `name`, with no typed index.
fn pick(window: &TestWindow, name: &str) {
    let options = design_material_options(&[]);
    let position = options
        .iter()
        .position(|option| option == name)
        .expect("a built-in material");
    let model = window.ui.global::<RetargetModel>();
    model.set_material_options(ModelRc::new(VecModel::from(
        options
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    model.set_target_material_index(i32::try_from(position).expect("a short list"));
    model.set_target_ri_override_text("".into());
}

fn sapphire_target() -> CheckedTarget {
    CheckedTarget::of(
        &MaterialSelection {
            name: Some("Sapphire".into()),
            ..MaterialSelection::none()
        },
        &[],
    )
}

/// The toast is the sentence of `refusal`, shown as `kind`.
fn assert_told(window: &TestWindow, refusal: &Refusal, kind: &str) {
    assert_eq!(window.message(), (refusal.text.clone(), kind.to_string()));
}

#[test]
fn apply_says_why_and_works_the_change_out_again_only_when_an_input_moved() {
    on_ui_thread(|| {
        let ShiftFixture {
            state,
            proposal,
            check,
            material,
        } = checked_shift();
        let design = state.design.clone();
        let window = TestWindow::on(design.clone());
        setup_retarget_apply_callback(&window.ui, &window.state, &window.render_ctx);
        let model = window.ui.global::<RetargetModel>();
        let rebuilds = Calls::<()>::default();
        let sink = rebuilds.sink();
        model.on_proposal_changed(move || sink(()));
        let at = window.state.borrow().current_design_id();
        let held = |check: RetargetCheck| {
            let source = std::sync::Arc::new(design.clone());
            set_bound_check_for_test(at.clone(), check, sapphire_target(), &source);
        };
        let _clears = HeldCheck::new(None, None);
        held(check.clone());

        // Nothing held, in both stages.
        model.invoke_apply();
        assert_told(&window, &Refusal::nothing_held(false), "info");
        model.set_mode_index(1);
        model.invoke_apply();
        assert_told(&window, &Refusal::nothing_held(true), "info");
        model.set_mode_index(0);

        // A refused settle says nothing of its own and changes nothing.
        let before = window.message();
        window.answer_settle(2);
        model.invoke_apply();
        assert_eq!(window.message(), before);
        assert_eq!(window.state.borrow().design, design);
        window.answer_settle(0);

        // Another target than the checked one: the same answer on every press.
        window.state.borrow_mut().pending_retarget =
            Some((proposal, ResultBasis::at(at.clone())));
        pick(&window, "Ruby");
        for _ in 0..2 {
            model.invoke_apply();
            assert_told(&window, &Refusal::target_drifted(), "error");
            assert_eq!(rebuilds.take().len(), 1);
        }

        // A target text that cannot be read.
        model.set_target_ri_override_text("abc".into());
        model.invoke_apply();
        let (text, kind) = window.message();
        assert!(text.contains("abc"), "{text}");
        assert_eq!(kind, "error");
        assert_eq!(rebuilds.take(), [] as [(); 0]);
        pick(&window, "Sapphire");

        // No check of the change is held: it is made again.
        set_check_for_test(Some(at.clone()), None);
        model.invoke_apply();
        assert_told(&window, &Refusal::not_checked(), "info");
        assert_eq!(rebuilds.take().len(), 1);

        // A check that found the change not valid.
        let mut invalid = check;
        invalid.validity.status = ValidityStatus::Invalid;
        let headline = invalid.validity.headline();
        held(invalid);
        model.invoke_apply();
        assert_told(&window, &Refusal::blocked(&headline), "error");
        assert_eq!(rebuilds.take(), [] as [(); 0]);

        // A check that still runs.
        let target = resolved_material_from_selection_for_design(&material, &[], &design)
            .expect("a built-in material");
        let plan = build_plan(&design, &target, CrownShift::default(), &[])
            .expect("the design names a typed index");
        begin_check(
            &window.ui,
            &std::sync::Arc::new(design.clone()),
            &std::sync::Arc::new(plan),
            &std::sync::Arc::default(),
            at.clone(),
            sapphire_target(),
        );
        model.invoke_apply();
        assert_told(&window, &Refusal::still_checking(), "info");
        assert_eq!(rebuilds.take(), [] as [(); 0]);
        assert!(window.state.borrow().pending_retarget.is_some());
    });
}

#[test]
fn the_label_of_a_shift_comparison_says_when_it_is_not_valid() {
    on_ui_thread(|| {
        let ShiftFixture {
            state,
            proposal,
            check,
            ..
        } = checked_shift();
        let design = state.design.clone();
        let window = TestWindow::on(design.clone());
        let at = window.state.borrow().current_design_id();
        window.state.borrow_mut().pending_retarget =
            Some((proposal, ResultBasis::at(at.clone())));
        pick(&window, "Sapphire");
        let label = || {
            retarget_compare_inputs(&window.ui, &window.state.borrow(), &window.render_ctx)
                .expect("a comparison")
                .after_label
        };

        let _held = HeldCheck::new(Some(at.clone()), Some(check.clone()));
        assert_eq!(label(), "Retarget to Sapphire (Shift)");

        let mut invalid = check;
        invalid.validity.status = ValidityStatus::Invalid;
        // An invalid check gives no edit: the picture comes from the Shift seed.
        shift_seed::install(&std::sync::Arc::new(design), &invalid, None);
        set_check_for_test(Some(at), Some(invalid));
        assert_eq!(label(), "Retarget to Sapphire (Shift, not valid)");
        shift_seed::clear();
    });
}

/// Why the comparison pane has nothing to show.
fn refused_comparison(window: &TestWindow) -> String {
    let inputs = retarget_compare_inputs(&window.ui, &window.state.borrow(), &window.render_ctx);
    let Err(text) = inputs else {
        panic!("the comparison has nothing to show");
    };
    text
}

/// Changes the girdle width of the window's design.
fn edit_the_design(window: &TestWindow) {
    window
        .state
        .borrow_mut()
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the edit applies");
}

/// A check that found no stone, because the design does not solve.
fn without_a_stone(mut check: RetargetCheck) -> RetargetCheck {
    check.candidate = None;
    check.validity =
        RetargetValidity::unchecked(&InvalidReason::DoesNotSolve("P1 has no meet".into()));
    check
}

const DESIGN_MOVED: &str = "The design changed after this change was worked out. Press Recompute to work it out again.";

#[test]
fn a_change_without_a_stone_gives_the_checks_reason() {
    on_ui_thread(|| {
        let ShiftFixture {
            state,
            proposal,
            check,
            ..
        } = checked_shift();
        let window = TestWindow::on(state.design.clone());
        let at = window.state.borrow().current_design_id();
        pick(&window, "Sapphire");
        shift_seed::clear();
        let hold = || {
            window.state.borrow_mut().pending_retarget =
                Some((proposal.clone(), ResultBasis::at(at.clone())));
        };
        let _clears = HeldCheck::new(None, None);
        assert_eq!(
            refused_comparison(&window),
            "There is no change to compare yet."
        );

        hold();
        window
            .ui
            .global::<RetargetModel>()
            .set_target_ri_override_text("abc".into());
        let text = refused_comparison(&window);
        assert!(text.contains("abc"), "{text}");
        pick(&window, "Sapphire");

        let stoneless = without_a_stone(check);
        let headline = stoneless.validity.headline();
        assert!(headline.contains("P1 has no meet"), "{headline}");
        set_check_for_test(Some(at.clone()), Some(stoneless));
        assert_eq!(refused_comparison(&window), headline);

        set_check_for_test(Some(at.clone()), None);
        assert_eq!(
            refused_comparison(&window),
            "This change gives no stone to compare."
        );

        edit_the_design(&window);
        assert_eq!(refused_comparison(&window), DESIGN_MOVED);
    });
}

#[test]
fn a_picked_candidate_without_a_stone_gives_its_reason() {
    on_ui_thread(|| {
        let ShiftFixture {
            state,
            proposal,
            check,
            ..
        } = checked_shift();
        let window = TestWindow::on(state.design.clone());
        let at = window.state.borrow().current_design_id();
        pick(&window, "Sapphire");
        shift_seed::clear();
        let model = window.ui.global::<RetargetModel>();
        model.set_mode_index(1);
        model.set_selected_candidate(-1);
        let _clears = HeldCheck::new(None, None);
        let inputs =
            retarget_compare_inputs(&window.ui, &window.state.borrow(), &window.render_ctx)
                .expect("the Shift side alone");
        assert!(inputs.candidate.is_none());
        assert_eq!(inputs.after_label, "Waiting for an optimized candidate");

        model.set_selected_candidate(0);
        RETARGET_ASYNC
            .with_mut(|run| run.pending = Some((proposal, ResultBasis::at(at.clone()))));
        let stoneless = without_a_stone(check);
        let headline = stoneless.validity.headline();
        set_check_for_test(Some(at), Some(stoneless));
        assert_eq!(refused_comparison(&window), headline);

        edit_the_design(&window);
        assert_eq!(refused_comparison(&window), DESIGN_MOVED);
        RETARGET_ASYNC.with_mut(|run| run.pending = None);
    });
}

fn look_of(material: &str) -> StoneRenderEffects {
    let plain = StoneRenderEffects::default();
    plain.with_material_look(material).unwrap_or(plain)
}

/// Applies the fixture's checked Shift through [`apply_pending_retarget`] and returns the state.
fn applied_with_material(fixture: ShiftFixture) -> EditorState {
    let ShiftFixture {
        mut state,
        proposal,
        check,
        material,
    } = fixture;
    let at = state.current_design_id();
    let _held = HeldCheck::new(Some(at.clone()), Some(check));
    apply_pending_retarget(&mut state, &(proposal, ResultBasis::at(at)), Some(&material))
        .unwrap_or_else(|_| panic!("checked geometry and material must apply"));
    state
}

fn last_label(state: &EditorState) -> String {
    state
        .session
        .history_entries()
        .last()
        .expect("one step")
        .label
        .clone()
}

/// A Retarget from Labradorite to Sapphire takes the untouched schiller along, and the
/// reverse brings its defaults; one Undo restores material, effects and angles. Fails on a plain
/// `SetMaterial`.
#[test]
fn apply_pending_retarget_carries_the_material_looks_in_one_step() {
    for (source, target) in [("Labradorite", "Sapphire"), ("Sapphire", "Labradorite")] {
        let fixture = checked_shift_between(Some(source), target);
        let original = fixture.state.design.clone();
        let mut state = applied_with_material(fixture);
        assert_eq!(state.design.material.name.as_deref(), Some(target));
        assert_eq!(state.design.render_effects, look_of(target), "{source}");
        assert_eq!(last_label(&state), format!("Retarget for {target}"));
        assert!(state.undo().unwrap().is_some());
        assert_eq!(state.design, original);
        assert!(!state.history().can_undo());
    }
}

/// Control: a Retarget within one material changes no effects.
#[test]
fn apply_pending_retarget_within_one_material_keeps_the_effects() {
    let mut fixture = checked_shift();
    fixture.state.session.design.material.name = Some("Sapphire".into());
    fixture.state.session.design.render_effects.girdle_frosted = true;
    let effects = fixture.state.design.render_effects;
    fixture.check = checked_again(&fixture);
    let state = applied_with_material(fixture);
    assert_eq!(state.design.render_effects, effects);
}

/// The Shift check of the fixture's design as it is now.
fn checked_again(fixture: &ShiftFixture) -> RetargetCheck {
    let design = &fixture.state.design;
    let target = resolved_material_from_selection_for_design(&fixture.material, &[], design)
        .expect("a built-in material");
    let plan = build_plan(design, &target, CrownShift::default(), &[])
        .expect("the design names a typed index");
    check_retarget(&CheckInputs {
        girdle: None,
        design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    })
}

#[test]
fn apply_pending_retarget_refuses_another_design() {
    let ShiftFixture {
        mut state,
        proposal,
        check,
        ..
    } = checked_shift();
    let count = proposal.rows.len();
    let at = state.current_design_id();
    let pending = (proposal, ResultBasis::at(at.clone()));
    let _held = HeldCheck::new(Some(at), Some(check));
    state
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the edit applies");
    let edited = state.design.clone();
    let result = apply_pending_retarget(&mut state, &pending, None);
    assert!(matches!(result, Err(RetargetApplyError::OtherDesign)));
    assert_eq!(state.design, edited);

    assert!(state.undo().expect("the edit undoes").is_some());
    assert!(!state.history().can_undo(), "the refusal left no step");
    let applied = apply_pending_retarget(&mut state, &pending, None)
        .unwrap_or_else(|_| panic!("the check applies again after undo"));
    assert_eq!(applied, count);
}

#[test]
fn apply_pending_retarget_refuses_a_check_from_another_document() {
    let ShiftFixture {
        mut state,
        proposal,
        check,
        ..
    } = checked_shift();
    let original = state.design.clone();
    let at = state.current_design_id();
    let other = EditorSession::fresh().current_design_id();
    let _held = HeldCheck::new(Some(other), Some(check));
    let result = apply_pending_retarget(&mut state, &(proposal, ResultBasis::at(at)), None);
    assert!(matches!(result, Err(RetargetApplyError::Unusable(_))));
    assert_eq!(state.design, original);
    assert!(!state.history().can_undo());
}

#[test]
fn a_plan_without_a_finished_check_cannot_be_applied() {
    let ShiftFixture {
        mut state,
        proposal,
        ..
    } = checked_shift();
    let original = state.design.clone();
    let at = state.current_design_id();
    let _held = HeldCheck::new(Some(at.clone()), None);
    let result = apply_pending_retarget(&mut state, &(proposal, ResultBasis::at(at)), None);
    assert!(matches!(result, Err(RetargetApplyError::Unusable(_))));
    assert_eq!(state.design, original);
    assert!(!state.history().can_undo());
}

#[test]
fn a_retarget_is_applied_after_undo_and_only_with_the_check_of_its_design() {
    let ShiftFixture { mut state, proposal, check, .. } = checked_shift();
    let accepted = check.candidate.clone().expect("checked geometry");
    let count = proposal.rows.len();
    let at = state.current_design_id();
    let basis = ResultBasis::at(at.clone());
    let _held = HeldCheck::new(Some(at), Some(check));

    state
        .apply(Edit::SetTierNote { index: 0, note: Some("n".into()) })
        .expect("the note applies");
    let edited = state.design.clone();
    let pending = (proposal, basis);
    let result = apply_pending_retarget(&mut state, &pending, None);
    assert!(matches!(result, Err(RetargetApplyError::OtherDesign)));
    assert_eq!(state.design, edited);

    assert!(state.undo().expect("the note undoes").is_some());
    let applied = apply_pending_retarget(&mut state, &pending, None)
        .unwrap_or_else(|_| panic!("the check applies again after undo"));
    assert_eq!(applied, count);
    assert_eq!(state.design, accepted);
}
