//! Opening the dialog and rebuilding its proposal when the mode, crown or target changes.
//!
//! Shift mode rebuilds synchronously and starts the validity check. Optimize mode lists the
//! Shift angles the search starts from. The search, its options and the pick of one are in
//! [`super::optimize_run`].

use super::{
    RETARGET_ASYNC,
    advanced_in_use::HiddenRetargetSettings,
    check_run::{begin_check, reset_check},
    checked_target::CheckedTarget,
    material::{TargetForm, initial_target, resolve_target},
    optimize_run::{
        cancel_optimize_run, prepare_for_plan, push_options, refresh_estimate, reset_search_ui,
        select_candidate, start_search,
    },
    proposal_view::{
        RetargetView, plan_view, push_retarget_view, push_target_error, push_target_readout,
        shown_target_options,
    },
    sync_embedded_comparison,
};
use crate::{
    MainWindow, RetargetModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            edit_intent::{EditIntent, EditIntentQueue},
            retarget::{CrownShift, RetargetPlan, RetargetProposal, build_shift_plan},
            stale::{self, ResultKind},
            stall_guard::stall_guard,
            state::{EditorState, design_material_options},
        },
        render::render_visibility::recompute_tab_visible,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::Design;
use pleochroma_editor::{HistoryDesignId, ResultBasis};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Shown in place of the table when no tier has a slope the retarget could change.
const NOTHING_TO_RETARGET: &str =
    "Nothing to retarget: no crown or pavilion facet has a slope to shift.";

/// The first note of Optimize mode before a search has run: the table lists the Shift angles
/// the search would start from, not a result.
const SEED_NOTE: &str = "These are the Shift angles the search starts from. Press Search to look for better ones; the candidates it finds are listed under Results.";

/// Takes `render_ctx`'s shared material list, resolves the target against it plus
/// `RetargetModel`'s own target picker fields, then builds the Shift plan. Shows the target
/// readout, or the error and `None` when the picker text cannot be used. The common first
/// half of the Shift and Optimize rebuilds below.
pub(super) fn resolve_plan(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &Design,
    crown: CrownShift,
) -> Option<(RetargetPlan, Arc<Vec<GemMaterial>>, CheckedTarget)> {
    super::shift_seed::clear();
    let combo_index = ui.global::<RetargetModel>().get_target_material_index();
    let ri_text = ui.global::<RetargetModel>().get_target_ri_override_text();
    // The list as the cutter sees it: the index is resolved against it, so a catalogue that
    // changed since is refused (`resolve_target`), never read as another material.
    let shown = shown_target_options(ui);
    // One list for the resolution and the plan: a material saved in between is not seen.
    let custom_materials = RenderContext::custom_catalog(render_ctx);
    // The Result-returning resolver is used, so an unparseable override is reported
    // rather than silently resolved against `design.material` (see `push_target_error`).
    let form = TargetForm {
        options: &shown,
        combo_index,
        ri_override_text: &ri_text,
    };
    let (selection, target) = match resolve_target(design, &custom_materials, form) {
        Ok(resolved) => resolved,
        Err(message) => {
            push_target_error(ui, &message);
            return None;
        }
    };
    push_target_readout(ui, &selection, &target);
    let plan = match build_shift_plan(design, &target, crown, &custom_materials) {
        Ok(plan) => plan,
        Err(problem) => {
            push_target_error(ui, &problem.sentence());
            return None;
        }
    };
    // The check is made for exactly this target; Apply refuses a different one.
    let checked = CheckedTarget::of(&selection, &custom_materials);
    Some((plan, custom_materials, checked))
}

/// Shift mode: builds the plan, pushes its rows and notes and starts the off-thread validity
/// check for the design the plan describes.
/// The common body [`setup_retarget_open_callback`] and Shift mode's branch of
/// [`setup_retarget_proposal_changed_callback`] both need.
///
/// The returned proposal holds only the rows that move; the table and culet are listed in
/// the dialog (greyed, "Not changed") but never travel with it. `None` when the target
/// text is unusable or nothing would move.
pub(super) fn rebuild_and_push(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &Arc<Design>,
    at: HistoryDesignId,
    crown: CrownShift,
) -> Option<RetargetProposal> {
    let (plan, custom_materials, checked) = resolve_plan(ui, render_ctx, design, crown)?;
    let plan = Arc::new(plan);
    let mut view = plan_view(&plan).with_tier_names(design);
    if plan.is_empty() {
        super::optimize_run::clear_probe(ui);
        view.rows.clear();
        view.notes.push(NOTHING_TO_RETARGET.to_string());
        push_retarget_view(ui, view);
        reset_check(ui);
        return None;
    }
    push_retarget_view(ui, view);
    let proposal = plan.proposal();
    begin_check(ui, design, &plan, &custom_materials, at, checked);
    Some(proposal)
}

/// The table Optimize mode shows before a search: the Shift angles it starts from.
pub(super) fn seed_view(plan: &RetargetPlan, design: &Design) -> RetargetView {
    let mut view = plan_view(plan).with_tier_names(design);
    view.notes.insert(0, SEED_NOTE.to_string());
    view
}

/// Lists the Shift angles of `plan`, made for the design at `at`, and stamps them in the same
/// call.
pub(super) fn show_seed(
    ui: &MainWindow,
    plan: &RetargetPlan,
    design: &Design,
    at: &HistoryDesignId,
) {
    push_retarget_view(ui, seed_view(plan, design));
    stale::stamp(
        ui,
        ResultKind::Retarget,
        ResultBasis::at(at.clone()),
        at,
    );
}

/// Optimize mode validates its Shift reference independently of the selected candidate.
/// It creates no pending Apply proposal until a search candidate is selected.
fn rebuild_seed(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &Arc<Design>,
    at: HistoryDesignId,
    generation: u64,
    crown: CrownShift,
) {
    stale::clear(ui, ResultKind::Retarget);
    let Some((plan, custom, checked)) = resolve_plan(ui, render_ctx, design, crown) else {
        return;
    };
    let plan = Arc::new(plan);
    reset_check(ui);
    if plan.is_empty() {
        super::optimize_run::clear_probe(ui);
        let mut view = plan_view(&plan).with_tier_names(design);
        view.rows.clear();
        view.notes.push(NOTHING_TO_RETARGET.to_string());
        push_retarget_view(ui, view);
        return;
    }
    show_seed(ui, &plan, design, &at);
    prepare_for_plan(ui, design, &plan, generation);
    begin_check(ui, design, &plan, &custom, at, checked);
}

/// "Retarget for material...": opens the dialog and builds the first proposal in Shift mode
/// with default crown settings. The dialog's `in-out` properties can carry over from an earlier
/// session, so every default is set here. Also seeds the target picker from `design`'s own
/// material (see "Where the target material comes from" in `mod.rs`), fills the Optimize tab's
/// option lists, and drops any search result left in [`super::RETARGET_ASYNC`]. Queued edits
/// and typed text are applied first, so the proposal, its check and the comparison are made
/// for one design.
pub(in crate::gui::editor) fn setup_retarget_open_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    super::advanced_in_use::setup_advanced_in_use_callback(ui);
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<RetargetModel>().on_open(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        super::supersede_run(&ui);
        // A crown rebuild queued by the previous session must not run in this one.
        RETARGET_ASYNC.with_mut(|run| run.tokens.dialog_changed());
        stale::clear(&ui, ResultKind::Retarget);

        let mut st = state.borrow_mut();
        ui.global::<RetargetModel>().set_mode_index(0);
        reset_search_ui(&ui);
        super::optimize_run::clear_probe(&ui);
        // The lists come first: a combo box clamps its index to its list.
        push_options(&ui);
        HiddenRetargetSettings::defaults().put_in(&ui);
        refresh_estimate(&ui);
        let options = design_material_options(&RenderContext::custom_catalog(&render_ctx));
        let initial = initial_target(&st.design.material, &options);
        ui.global::<RetargetModel>()
            .set_target_material_index(initial.combo_index);
        ui.global::<RetargetModel>()
            .set_target_ri_override_text(initial.ri_text.into());
        ui.global::<RetargetModel>()
            .set_material_options(ModelRc::new(VecModel::from(
                options
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            )));

        let at = st.current_design_id();
        let proposal = match initial.error {
            None => rebuild_and_push(
                &ui,
                &render_ctx,
                &Arc::new(st.design.clone()),
                at.clone(),
                CrownShift::default(),
            ),
            Some(message) => {
                push_target_error(&ui, &message);
                None
            }
        };
        let solved = proposal.is_some();
        if let Some(proposal) = proposal {
            stale::stamp(&ui, ResultKind::Retarget, ResultBasis::at(at.clone()), &at);
            st.pending_retarget = Some((proposal, ResultBasis::at(at)));
        } else {
            st.pending_retarget = None;
        }
        // Released before the embedded comparison's own handler runs: it reads the
        // editor state to build the before/after pair.
        drop(st);
        ui.global::<RetargetModel>().set_is_open(true);
        // The modal hides the main viewport, so pause it for as long as the dialog
        // is open; the embedded comparison pane is the live view instead.
        recompute_tab_visible(&ui, &render_ctx);
        sync_embedded_comparison(&ui, solved);
    });
}

/// Wires the dialog's proposal callbacks.
///
/// The mode, crown and target controls rebuild the proposal from their current values. Shift mode
/// rebuilds the plan and starts its validity check. Optimize mode lists the Shift angles a search
/// would start from and waits for Search.
///
/// Also registers the Optimize tab's callbacks (`cancel_optimize`, `search`, `select_candidate`,
/// `settings_changed`). They are all wired here so the async run tracking stays in this file and
/// [`super::optimize_run`].
///
/// A rebuild leaves the main picture alone: the dialog hides it and shows both stones in its
/// comparison pane.
///
/// The crown slider fires `changed` on every pixel of a drag (`crown_section.slint`). A
/// synchronous rebuild per tick would redo the whole proposal per pixel, so both modes post an
/// [`EditIntent::RetargetCrown`] into a queue built once here. It drains at most once per 16 ms
/// tick (see [`EditIntentQueue`]).
pub(in crate::gui::editor) fn setup_retarget_proposal_changed_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    super::crown_percent::setup_crown_percent_callback(ui);
    {
        let intent_queue = {
            let state = Rc::clone(state);
            let render_ctx = Arc::clone(render_ctx);
            let ui_weak = ui.as_weak();
            EditIntentQueue::new(move |_intent| {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                apply_retarget_intent(&ui, &state, &render_ctx);
            })
        };
        let ui_weak = ui.as_weak();
        ui.global::<RetargetModel>().on_proposal_changed(move || {
            stall_guard("retarget_on_proposal_changed", || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                // A new request always supersedes whatever search was in flight, and the
                // options a finished one offered were computed from the old inputs.
                super::supersede_run(&ui);
                reset_search_ui(&ui);
                reset_check(&ui);
                super::shift_seed::clear();
                // The embedded pane is deliberately NOT closed here: this fires on every
                // pixel of a crown drag, and a close empties the pane and forgets its
                // camera. The posted intent re-syncs the pane in place right after
                // (`apply_retarget_intent` re-opens it on the new proposal, or drops it
                // when none exists), and the refresh path keeps the pane's pose.
                RETARGET_ASYNC.with_mut(|run| run.tokens.post_crown());
                intent_queue.post(EditIntent::RetargetCrown);
            });
        });
    }

    {
        let state = Rc::clone(state);
        let ui_weak = ui.as_weak();
        ui.global::<RetargetModel>().on_cancel_optimize(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            // Optimize mode never holds a Shift proposal, but cleared defensively anyway
            // since it costs nothing.
            state.borrow_mut().pending_retarget = None;
            cancel_optimize_run(&ui);
        });
    }

    {
        let state = Rc::clone(state);
        let render_ctx = Arc::clone(render_ctx);
        let ui_weak = ui.as_weak();
        ui.global::<RetargetModel>().on_search(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            start_search(&ui, &state, &render_ctx);
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.global::<RetargetModel>()
            .on_select_candidate(move |index| {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                if let Ok(index) = usize::try_from(index) {
                    select_candidate(&ui, index);
                }
            });
    }

    {
        let ui_weak = ui.as_weak();
        ui.global::<RetargetModel>().on_settings_changed(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            refresh_estimate(&ui);
        });
    }
}

/// The crown handling of [`setup_retarget_proposal_changed_callback`], run once per drained
/// [`EditIntent::RetargetCrown`]. It reads the crown controls when it runs, so a coalesced
/// burst rebuilds against the latest slider position.
///
/// Never solves and never plans the main picture: the check runs on its own worker, so a drag
/// stays responsive however slow a solve is.
fn apply_retarget_intent(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    // A dialog closed or reopened since the post voids the queued rebuild.
    if !RETARGET_ASYNC.with_mut(|run| run.tokens.take_crown()) {
        return;
    }
    let mut st = state.borrow_mut();
    let crown = CrownShift {
        fraction: f64::from(ui.global::<RetargetModel>().get_crown_fraction()),
        scale_by_ratio: ui.global::<RetargetModel>().get_scale_crown_by_ratio(),
        follow_pavilion: ui.global::<RetargetModel>().get_crown_follows_pavilion(),
    };
    // Busy belongs to the search that owns it; a Search started since the post keeps it.
    let busy = RETARGET_ASYNC.with(|run| run.tokens.is_busy());
    ui.global::<RetargetModel>().set_is_busy(busy);
    let at = st.current_design_id();
    // The one copy of the design a rebuild makes; the check and the probe share it.
    let design = Arc::new(st.design.clone());
    if ui.global::<RetargetModel>().get_mode_index() == 1 {
        // Optimize mode holds no Shift proposal: Apply can only ever take an option the
        // search found, from `RETARGET_ASYNC::pending`. A stale Shift proposal left from
        // before the cutter switched modes must not be applied instead.
        st.pending_retarget = None;
        rebuild_seed(ui, render_ctx, &design, at, st.current_generation(), crown);
        // Released first: the embedded comparison's handler reads the editor state.
        drop(st);
        sync_embedded_comparison(ui, true);
        return;
    }
    let proposal = rebuild_and_push(ui, render_ctx, &design, at.clone(), crown);
    // See `stale::ResultKind::Retarget`'s own doc comment.
    let solved = proposal.is_some();
    if let Some(proposal) = proposal {
        stale::stamp(ui, ResultKind::Retarget, ResultBasis::at(at.clone()), &at);
        st.pending_retarget = Some((proposal, ResultBasis::at(at)));
    } else {
        stale::clear(ui, ResultKind::Retarget);
        st.pending_retarget = None;
    }
    // Released first: the embedded comparison's handler reads the editor state.
    drop(st);
    sync_embedded_comparison(ui, solved);
}
