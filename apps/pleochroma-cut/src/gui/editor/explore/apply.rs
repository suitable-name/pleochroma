//! What the card buttons that take a path into the document do: Apply, Apply up to Here, Keep as
//! Trial and Save as Variant. Beside `actions` (800-line limit); every function runs on the UI
//! thread and solves nothing.

use crate::gui::messages::MessageKind;
use super::{
    Deps, deps,
    detail::{self, Selected},
    refused,
    state::{Level, with_panel},
    view,
};
use crate::{
    MainWindow,
    gui::{
        editor::{
            callbacks::{HistoryMove, refresh_after_renumbering_move},
            trials::{self, TrialOrigin},
            variants::save_design,
        },
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma_cut_core::explore::PathFigures;
use pleochroma_editor::{
    explore_view::{
        figures_against_open, level_is_of_open_document, plan_apply, plan_apply_step, step_title,
        text::{
            BUSY_TEXT, GONE_TEXT, KEPT_AS_TRIAL_TEXT, STALE_TEXT, applied_text, path_title,
            refused_text,
        },
    },
    guide::solving_events::PATHS_APPLIED,
    trials::{RunFigures, TrialPattern},
};

/// "Apply": one undo step, with the design before and the path kept as trials.
pub(super) fn apply(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    apply_selected(ui, &selected, None);
}

/// "Apply up to Here": the design after step `step` (from 1) as one undo step.
///
/// Built like [`apply`]. A card with no result behind it ends at once, as with the card's other
/// buttons; a step that is not in its path only says so.
pub(super) fn apply_step(ui: &MainWindow, card: i32, step: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let steps = selected.run.result.paths[selected.path_index].steps.len();
    match usize::try_from(step) {
        Ok(number) if (1..=steps).contains(&number) => {
            apply_selected(ui, &selected, Some(number));
        }
        _ => show_toast(ui, GONE_TEXT, MessageKind::Warning),
    }
}

/// Applies the path of `selected`, or its design after step `step` (from 1, in range).
fn apply_selected(ui: &MainWindow, selected: &Selected, step: Option<usize>) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(deps) = deps() else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    // Asked before the state is borrowed: the question reads it.
    if refused(ui, &deps) {
        return;
    }
    let Ok(mut state) = deps.state.try_borrow_mut() else {
        show_toast(ui, BUSY_TEXT, MessageKind::Info);
        return;
    };
    let planned = match step {
        Some(number) => plan_apply_step(&state.design, path, number),
        None => plan_apply(&state.design, path),
    };
    let plan = match planned {
        Ok(plan) => plan,
        Err(error) => {
            show_toast(ui, &error.message(), MessageKind::Warning);
            return;
        }
    };
    let held = trials::hold(&state, plan.before_origin, None);
    let applied = state
        .session
        .try_apply_mapped(plan.edit.clone(), Some(&plan.label));
    let (change, renumbering) = match applied {
        Ok(applied) => applied,
        Err(error) => {
            show_toast(ui, &refused_text(&error.to_string()), MessageKind::Error);
            return;
        }
    };
    let open_design = with_panel(|panel| open_figures(&panel.levels));
    let before = trials::record_held(ui, &state, held);
    let after = trials::record_trial(ui, &state, plan.applied_origin, None);
    trials::own_edit_recorded(&state);
    if let Some(open_design) = &open_design {
        set_trial_figures(before, figures_against_open(open_design, open_design));
        let applied_figures = step.map_or(Some(&path.figures), |number| {
            path.steps
                .get(number.saturating_sub(1))
                .and_then(|kept| kept.figures.as_ref())
        });
        if let Some(figures) = applied_figures {
            set_trial_figures(after, figures_against_open(figures, open_design));
        }
    }
    refresh_after_renumbering_move(
        ui,
        &deps.render_ctx,
        &deps.preview_state,
        &deps.solid_last_solved,
        &state,
        &HistoryMove::new(change, renumbering),
    );
    drop(state);
    view::push_all(ui);
    let title = step.map_or_else(
        || detail::title_of(selected),
        |number| step_title(path, number),
    );
    show_toast(ui, &applied_text(&title), MessageKind::Success);
    raise(ui, PATHS_APPLIED);
}

/// The figures of the design that was open when the chain of runs began.
pub(super) fn open_figures(levels: &[Level]) -> Option<PathFigures> {
    levels
        .first()
        .map(|level| level.run.result.base.figures.clone())
}

/// Hands a trial the figures of the run it came from.
fn set_trial_figures(number: Option<u32>, figures: RunFigures) {
    if let Some(number) = number {
        trials::set_pattern(number, TrialPattern::Run(Box::new(figures)));
    }
}

/// Whether the shown result was made for the open document; says so when
/// not. A replaced document's result is dropped one turn of the event loop later, so a card button
/// must check on its own.
fn shown_result_is_of_open_document(ui: &MainWindow, deps: &Deps) -> bool {
    let open = deps.origin();
    let ok = with_panel(|panel| {
        level_is_of_open_document(panel.level().map(|level| &level.origin), open.as_ref())
    });
    if !ok {
        show_toast(ui, STALE_TEXT, MessageKind::Warning);
    }
    ok
}

/// "Keep as Trial": the path's design as a trial of the open document.
pub(super) fn keep_as_trial(ui: &MainWindow, card: i32) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    let Ok(state) = deps.state.try_borrow() else {
        show_toast(ui, BUSY_TEXT, MessageKind::Info);
        return;
    };
    if !shown_result_is_of_open_document(ui, &deps) {
        return;
    }
    let number = trials::record_design(
        ui,
        &state,
        path.design.clone(),
        None,
        TrialOrigin::PathCandidate,
        Some(detail::title_of(&selected)),
    );
    if let Some(open_design) = with_panel(|panel| open_figures(&panel.levels)) {
        set_trial_figures(number, figures_against_open(&path.figures, &open_design));
    }
    drop(state);
    show_toast(ui, KEPT_AS_TRIAL_TEXT, MessageKind::Success);
}

/// "Save as Variant...": the path's design as a variant of the open design.
pub(super) fn save_as_variant(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    let Ok(state) = deps.state.try_borrow() else {
        show_toast(ui, BUSY_TEXT, MessageKind::Info);
        return;
    };
    if !shown_result_is_of_open_document(ui, &deps) {
        return;
    }
    let epoch = state
        .design_epoch
        .load(std::sync::atomic::Ordering::Relaxed);
    drop(state);
    let title = path_title(&path.chain, path.family);
    save_design(ui, &deps.variants, path.design.clone(), &title, "", epoch);
}
