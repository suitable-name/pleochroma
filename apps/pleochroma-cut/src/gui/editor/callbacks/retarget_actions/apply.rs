//! Committing a pending retarget proposal, and closing the dialog without
//! committing one.

use super::{
    RETARGET_ASYNC,
    apply_refusal::Refusal,
    check_run::{
        ApplyGate, NOT_CHECKED, apply_gate, cached_original, refusal_for, reset_check,
        validated_candidate_edit,
    },
    checked_target::CheckedTarget,
    material::{TargetForm, resolve_target_selection, target_display_name},
    optimize_run::forget_results,
    proposal_view::shown_target_options,
};
use crate::{
    CompareModel, MainWindow, RetargetModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            baseline::{self, Origin},
            retarget::RetargetProposal,
            stale::{self, ResultKind},
            stall_guard::stall_guard,
            state::EditorState,
            trials::{self, TrialOrigin},
            view,
        },
        messages::MessageKind,
        render::render_visibility::recompute_tab_visible,
        show_toast,
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{EditError, MaterialSelection};
use pleochroma_editor::{
    ResultBasis,
    retarget::{check::AnalysisResult, retarget_edit},
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Why [`apply_pending_retarget`] applied nothing.
pub(super) enum RetargetApplyError {
    /// The change was made for another design than the open one.
    OtherDesign,
    /// The check's edit cannot be used; the text says why.
    Unusable(String),
    /// The design refused the edit.
    Edit(EditError),
}

impl From<RetargetApplyError> for Refusal {
    fn from(error: RetargetApplyError) -> Self {
        match error {
            RetargetApplyError::OtherDesign => Self::other_design(),
            RetargetApplyError::Unusable(reason) => Self::cannot_be_used(&reason),
            RetargetApplyError::Edit(error) => Self::edit_refused(&error),
        }
    }
}

/// The change Apply would commit: the candidate the cutter picked in the Optimize stage, the
/// Shift change in the Shift stage. Never the other one.
pub(super) fn held_proposal(
    st: &EditorState,
    optimize_stage: bool,
) -> Option<(RetargetProposal, ResultBasis)> {
    if optimize_stage {
        RETARGET_ASYNC.with(|run| run.pending.clone())
    } else {
        st.pending_retarget.clone()
    }
}

/// Applies `pending`'s [`RetargetProposal`] through `state`, if its basis still describes the open design.
/// This is the only place this group mutates `design`, via one [`EditorState::apply`] call.
///
/// With `material_change` set, the angle retarget and the material change (with the looks of
/// both materials, [`retarget_edit`]) form one `Edit::Batch`, so the whole action is a single
/// undo step. `None` commits the checked
/// geometry without a material edit. The accepted angles and masts come from the current
/// successful check, so unchecked depth changes cannot be substituted. Returns the number
/// of tiers whose angle the retarget changes: none when the Shift has nothing to move (a
/// material with a smaller critical angle), and Apply then changes the material only.
pub(super) fn apply_pending_retarget(
    state: &mut EditorState,
    pending: &(RetargetProposal, ResultBasis),
    material_change: Option<&MaterialSelection>,
) -> Result<usize, RetargetApplyError> {
    let (proposal, basis) = pending;
    if !basis.describes(&state.current_design_id()) {
        return Err(RetargetApplyError::OtherDesign);
    }
    match apply_gate(basis) {
        ApplyGate::Open => {}
        ApplyGate::Unchecked => {
            return Err(RetargetApplyError::Unusable(NOT_CHECKED.to_string()));
        }
        ApplyGate::Checking => {
            return Err(RetargetApplyError::Unusable(
                "it is still being checked.".to_string(),
            ));
        }
        ApplyGate::Blocked(headline) => return Err(RetargetApplyError::Unusable(headline)),
    }
    let angle_edit =
        validated_candidate_edit(&state.design).map_err(RetargetApplyError::Unusable)?;
    let applied = proposal
        .rows
        .iter()
        .filter(|row| row.new_angle.to_bits() != row.old_angle.to_bits())
        .count();
    // One batch (angles, masts, material and its look), so the history label and Undo cover all
    // of it.
    let edit = retarget_edit(&state.design, angle_edit, material_change);
    state
        .apply(edit)
        .map(|()| applied)
        .map_err(RetargetApplyError::Edit)
}

/// "Apply": commits the target material together with the held proposal, then re-solves
/// and refreshes the viewport via [`view::refresh_all_now`]. Every angle moved, so a real
/// re-solve is shown, not a stale marker.
///
/// # Also commits the target material, as one undo step
///
/// The angles are judged against `design.material`, so the material must commit with them.
/// The target is resolved from `RetargetModel`'s picker before [`apply_pending_retarget`]
/// runs, and passed in only when it differs from the design's material. Undo reverts both.
pub(in crate::gui::editor) fn setup_retarget_apply_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<RetargetModel>().on_apply(move || {
        stall_guard("retarget_on_apply", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            match try_apply(&ui, &mut st, &render_ctx) {
                Ok(done) => finish_applied_retarget(
                    &ui,
                    st,
                    (&state, &render_ctx),
                    done,
                ),
                Err(refusal) => {
                    drop(st);
                    refuse(&ui, &refusal);
                }
            }
        });
    });
}

/// Commits the held proposal and the picked target material. The proposal stays in its holder
/// until the whole action has succeeded, so a refusal loses nothing.
///
/// # Errors
///
/// Why nothing was committed.
fn try_apply(
    ui: &MainWindow,
    st: &mut EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<AppliedRetarget, Refusal> {
    let optimize_stage = ui.global::<RetargetModel>().get_mode_index() == 1;
    let pending = held_proposal(st, optimize_stage)
        .ok_or_else(|| Refusal::nothing_held(optimize_stage))?;
    pass_gate(&pending.1)?;

    // Resolved before `apply_pending_retarget`. Reading `design.material` here is safe, since a
    // retarget edit changes only tier angles.
    let custom = RenderContext::custom_catalog(render_ctx);
    let combo_index = ui.global::<RetargetModel>().get_target_material_index();
    let ri_text = ui.global::<RetargetModel>().get_target_ri_override_text();
    let shown = shown_target_options(ui);
    let form = TargetForm {
        options: &shown,
        combo_index,
        ri_override_text: &ri_text,
    };
    // An unusable pick (unparseable index, a list that changed since it was shown) is refused;
    // it never falls back to the design's own material.
    let material_selection = resolve_target_selection(&st.design, &custom, form)
        .map_err(Refusal::unusable_target)?;
    // The check was made for one target. A reordered, edited or removed custom material, or
    // another pick, since then is refused: the design stays as it is and a new check is made
    // for the target as it is now.
    let live_target = CheckedTarget::of(&material_selection, &custom);
    // The same check also holds the exact source design; one that differs from it, though the
    // identity matches, is refused the same way (`apply_refusal`).
    if let Some(refusal) = refusal_for(&pending.1, &live_target, &st.design) {
        return Err(refusal.into());
    }
    // Named from the picked `MaterialSelection`, as the dialog's own readout is.
    // See `target_display_name`.
    let target_name = target_display_name(&material_selection);
    let material_change =
        (material_selection != st.design.material).then_some(material_selection);

    // The design as it is BEFORE the apply, kept as the reference snapshot on success so the
    // Optimize comparison can offer "Original".
    let original_design = st.design.clone();
    // From the check's own analysis of this design, never from the viewport slot.
    let original_solved =
        original_solve_for_snapshot(cached_original().as_deref(), &original_design);
    // Without an analysis of this design the masts arrive later.
    let solve_in_background = original_solved.is_none();

    let applied = apply_pending_retarget(st, &pending, material_change.as_ref())?;
    Ok(AppliedRetarget {
        applied,
        target_name,
        original_design,
        original_solved,
        solve_in_background,
    })
}

/// Says why Apply committed nothing and, when an input moved, works the change out again.
/// The caller holds no borrow of the editor state.
fn refuse(ui: &MainWindow, refusal: &Refusal) {
    show_toast(ui, &refusal.text, refusal.kind);
    if refusal.rebuild {
        ui.global::<RetargetModel>().invoke_proposal_changed();
    }
}

/// Shift mode's validity gate: the Apply button is already disabled while the check runs or
/// fails, but the Return key reaches the handler too.
fn pass_gate(basis: &ResultBasis) -> Result<(), Refusal> {
    match apply_gate(basis) {
        ApplyGate::Open => Ok(()),
        ApplyGate::Unchecked => Err(Refusal::not_checked()),
        ApplyGate::Checking => Err(Refusal::still_checking()),
        ApplyGate::Blocked(headline) => Err(Refusal::blocked(&headline)),
    }
}

/// What [`finish_applied_retarget`] needs from the apply handler once the edit landed.
struct AppliedRetarget {
    /// Tiers whose angle the retarget changed.
    applied: usize,
    /// Display name of the target material, for the snapshot label and the toast.
    target_name: String,
    /// The design as it was before the apply.
    original_design: pleochroma_cut_core::Design,
    /// Its masts, when the check's analysis was made for it.
    original_solved: Option<Vec<SolvedTier>>,
    /// Whether the masts of `original_design` still have to be solved off-thread.
    solve_in_background: bool,
}

/// The editor state cell and the render context that `view::refresh_all_now` takes, bundled to
/// keep [`finish_applied_retarget`] short.
type RefreshHandles<'a> = (&'a Rc<RefCell<EditorState>>, &'a Arc<Mutex<RenderContext>>);

/// The success arm of the Apply handler: holds the "Original" snapshot, refreshes the
/// editor, closes the dialog and toasts. `views` is what `view::refresh_all_now` takes.
fn finish_applied_retarget(
    ui: &MainWindow,
    mut st: std::cell::RefMut<'_, EditorState>,
    views: RefreshHandles<'_>,
    done: AppliedRetarget,
) {
    let (state, render_ctx) = views;
    // The design before the apply is also kept as a trial, one click away in the History tab.
    // Its figures are not known; "Re-score Trials" scores them.
    trials::record_design(
        ui,
        &st,
        done.original_design.clone(),
        done.original_solved.clone(),
        TrialOrigin::BeforeRetarget,
        Some(format!("Before Retarget to {}", done.target_name)),
    );
    // The apply is that trial's edit, not another one to record.
    trials::own_edit_recorded(&st);
    // Overwrites any earlier held original (in memory only, no database write). The Baseline is
    // not that original: it becomes the applied design, so hand-tuning starts from the result.
    let epoch = super::snapshot::hold_original_before_retarget(
        done.original_design.clone(),
        done.original_solved,
        &super::snapshot::original_snapshot_label(&done.target_name),
    );
    if done.solve_in_background {
        super::snapshot::solve_original_masts_in_background(ui, done.original_design, epoch);
    }
    // The applied design is the new Baseline (the design before it stays in the original above).
    // The masts arrive with the solve `refresh_all_now` starts below.
    baseline::install(Origin::Retarget, &st);
    // The proposal is used up. This stands before the refresh, which badges the stamp against
    // the applied design.
    st.pending_retarget = None;
    RETARGET_ASYNC.with_mut(|run| run.pending = None);
    stale::clear(ui, ResultKind::Retarget);
    drop(st);
    view::refresh_all_now(ui, render_ctx, state, false);
    ui.global::<RetargetModel>().set_is_open(false);
    RETARGET_ASYNC.with_mut(|run| run.tokens.dialog_changed());
    // A late check result must not repaint a dialog that is gone, and the
    // options of a finished search are of no use any more.
    reset_check(ui);
    super::shift_seed::clear();
    forget_results();
    release_modal_viewport(ui, render_ctx);
    let text = if done.applied == 0 {
        format!(
            "Changed the material to {}. No angle had to move.",
            done.target_name
        )
    } else {
        format!(
            "Retargeted {} {} for {}.",
            done.applied,
            if done.applied == 1 { "tier" } else { "tiers" },
            done.target_name
        )
    };
    show_toast(ui, &text, MessageKind::Success);
}

/// The solved masts for the "Original" snapshot: the check run's analysis when it was made
/// for exactly this design. `None` leaves the snapshot without masts until
/// `snapshot::solve_original_masts_in_background` fills them.
pub(super) fn original_solve_for_snapshot(
    cached: Option<&AnalysisResult>,
    design: &pleochroma_cut_core::Design,
) -> Option<Vec<SolvedTier>> {
    cached
        .and_then(|result| result.as_ref().ok())
        .filter(|analysis| analysis.reusable_for(design))
        .map(|analysis| analysis.solved.clone())
}

/// Runs after `RetargetModel.is_open` went `false` (Apply, Cancel, the header X,
/// Escape or the backdrop): drops the embedded comparison session, then recomputes
/// the viewport's visibility so local tracing and remote dispatch resume.
fn release_modal_viewport(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    ui.global::<CompareModel>().invoke_close_embedded();
    recompute_tab_visible(ui, render_ctx);
}

/// "Cancel" and the backdrop click: discards the pending proposal and closes the dialog.
/// No edit was applied, so there is nothing to undo, and the main picture was never changed:
/// releasing the modal viewport starts it again.
pub(in crate::gui::editor) fn setup_retarget_close_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<RetargetModel>().on_close(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        // Also abandons any in-flight `RetargetMode::Optimize` worker -- closing the
        // dialog must not leave a search running (and later overwriting
        // `RETARGET_ASYNC::pending`) behind an already-dismissed proposal.
        super::supersede_run(&ui);
        RETARGET_ASYNC.with_mut(|run| run.tokens.dialog_changed());
        reset_check(&ui);
        super::shift_seed::clear();
        state.borrow_mut().pending_retarget = None;
        stale::clear(&ui, ResultKind::Retarget);
        ui.global::<RetargetModel>().set_is_open(false);
        release_modal_viewport(&ui, &render_ctx);
    });
}
