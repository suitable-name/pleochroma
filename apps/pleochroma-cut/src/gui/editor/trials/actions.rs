//! What each control of the Trials view does: Keep as Trial, selecting (the preview on the
//! stone), Restore, Compare to Current, Set as Baseline, Save as Variant, Delete, the star and
//! the note, the sort, Record Every Change and Re-score Trials.
//!
//! Every function runs on the UI thread. None holds the hub's borrow across a call into the
//! editor or into Slint (they read what they need out of it first), so a call that ends up
//! back in this module's hooks cannot meet a held borrow.

use super::{
    Choice, Deps, Hub, TrialOrigin, pattern_measure, record, refresh_with, rescore,
    window_catalogue, with_hub,
};
use crate::{
    GuideModel, MainWindow, TrialsModel, TypedDrafts,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            baseline,
            callbacks::{HistoryMove, baseline_clone, refresh_after_renumbering_move},
            compare::{VariantSide, open_variants_compare},
            state::EditorState,
            stone_preview::{self, PreviewRequest},
            variants,
        },
        long_jobs::{self, JobSpec},
        messages::MessageKind,
        show_toast,
        thread_start::refusal_sentence,
        tutorial_events::raise,
    },
};
use pleochroma_editor::{
    HistoryDesignId,
    guide::solving_events as events,
    long_jobs::LongJob,
    stone_preview::PreviewOwner,
    trials::{
        ALL_SCORED_TEXT, CURRENT_TRIAL_TEXT, EDITOR_BUSY_TEXT, NO_DESIGN_TEXT, NO_SELECTION_TEXT, NOTE_LIMIT, Trial, cannot_take_text, kept_text,
        pattern_subject, restore_edit, restore_label, restored_text, trial_side_label,
    },
};
use slint::{ComponentHandle, Model, SharedString};
use std::{cell::RefCell, rc::Rc, sync::atomic::Ordering};

/// Registers the view's callbacks.
pub(super) fn wire(ui: &MainWindow) {
    let model = ui.global::<TrialsModel>();
    model.set_note_limit(i32::try_from(NOTE_LIMIT).unwrap_or(i32::MAX));
    model.on_keep_trial(unit(ui, keep_trial));
    model.on_select(number(ui, select));
    model.on_toggle_star(number(ui, toggle_star));
    model.on_restore(unit(ui, restore));
    model.on_compare(unit(ui, compare));
    model.on_set_as_baseline(unit(ui, set_as_baseline));
    model.on_save_as_variant(unit(ui, save_as_variant));
    let weak = ui.as_weak();
    model.on_delete(move || weak.upgrade().map_or(-1, |ui| delete(&ui)));
    model.on_rescore(unit(ui, rescore_trials));
    model.on_measure_pattern(unit(ui, measure_pattern));
    let weak = ui.as_weak();
    model.on_commit_trial_note(move |number, text| {
        weak.upgrade()
            .map_or_else(SharedString::new, |ui| commit_note(&ui, &number, &text))
    });
    let weak = ui.as_weak();
    model.on_sort_changed(move |index| {
        let _ = with_hub(|hub| hub.book.sort_index = index);
        if let Some(ui) = weak.upgrade() {
            refresh_now(&ui);
        }
    });
    model.on_record_every_change_toggled(|on| {
        let _ = with_hub(|hub| {
            hub.book.every_change = on;
            hub.book.owed = None;
        });
    });
}

/// A callback without arguments that runs `action`.
fn unit(ui: &MainWindow, action: fn(&MainWindow)) -> impl Fn() + 'static {
    let weak = ui.as_weak();
    move || {
        if let Some(ui) = weak.upgrade() {
            action(&ui);
        }
    }
}

/// A callback with a trial's number that runs `action`.
fn number(ui: &MainWindow, action: fn(&MainWindow, u32)) -> impl Fn(i32) + 'static {
    let weak = ui.as_weak();
    move |number| {
        if let (Some(ui), Ok(number)) = (weak.upgrade(), u32::try_from(number)) {
            action(&ui, number);
        }
    }
}

// --- small helpers ---------------------------------------------------------------------------

fn deps() -> Option<Rc<Deps>> {
    with_hub(|hub| hub.deps.clone()).flatten()
}

/// The selected trial, or says that there is none.
fn selected_trial(ui: &MainWindow) -> Option<Trial> {
    let trial = with_hub(|hub| {
        hub.book
            .selected
            .and_then(|number| hub.book.list.get(number).cloned())
    })
    .flatten();
    if trial.is_none() {
        show_toast(ui, NO_SELECTION_TEXT, MessageKind::Info);
    }
    trial
}

/// Shows the list as it is now.
pub(super) fn refresh_now(ui: &MainWindow) {
    let snap = deps().and_then(|deps| {
        with_hub(|hub| {
            let materials = hub.catalogue.held_revision();
            hub.snap_of(&deps.state, materials)
        })
        .flatten()
    });
    refresh_with(ui, snap.as_deref());
}

// --- keeping ---------------------------------------------------------------------------------

/// "Keep as Trial": the design as it is now.
fn keep_trial(ui: &MainWindow) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(deps) = deps() else {
        return;
    };
    let Ok(state) = deps.state.try_borrow() else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return;
    };
    if !state.has_design {
        show_toast(ui, NO_DESIGN_TEXT, MessageKind::Info);
        return;
    }
    if let Some(number) = super::record_trial(ui, &state, TrialOrigin::Manual, None) {
        show_toast(ui, &kept_text(number), MessageKind::Success);
        raise(ui, events::TRIAL_KEPT);
    }
}

// --- selecting and previewing -----------------------------------------------------------------

/// The open design, or `None` while another callback holds the editor state.
pub(super) fn design_now(state: &RefCell<EditorState>) -> Option<HistoryDesignId> {
    state
        .try_borrow()
        .ok()
        .map(|state| state.current_design_id())
}

/// Stores the pick, then asks for the preview. What `show` answers changes nothing here.
pub(super) fn pick_then_show(number: u32, over: HistoryDesignId, show: impl FnOnce() -> bool) {
    let _ = with_hub(|hub| hub.pick(Some(number), Some(over)));
    let _ = show();
}

/// A click on a row: picks the trial and asks for its preview on the stone. A click on the
/// picked row clears the pick and ends the preview. A design that does not solve stays picked:
/// the message names the reason, and the card's buttons still work.
fn select(ui: &MainWindow, number: u32) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(deps) = deps() else {
        return;
    };
    match with_hub(|hub| hub.choice(number)) {
        None | Some(Choice::Gone) => {}
        Some(Choice::Unpick) => {
            let _ = with_hub(|hub| hub.pick(None, None));
            stone_preview::end(ui, &PreviewOwner::Trial { number });
            refresh_now(ui);
        }
        Some(Choice::Preview(design)) => {
            let Some(over) = design_now(&deps.state) else {
                show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
                return;
            };
            let design = *design;
            pick_then_show(number, over, || {
                stone_preview::show(
                    ui,
                    PreviewRequest {
                        owner: PreviewOwner::Trial { number },
                        design,
                        reveal: true,
                    },
                )
            });
            refresh_now(ui);
        }
    }
}

// --- the buttons under the table ------------------------------------------------------------

/// "Restore": the selected trial's design back, as one undo step worded "Restore Trial N". Not
/// recorded as a trial.
fn restore(ui: &MainWindow) {
    if !ui.global::<GuideModel>().invoke_allows_history() {
        return;
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(trial) = selected_trial(ui) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    let Ok(mut state) = deps.state.try_borrow_mut() else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return;
    };
    let epoch = state.design_epoch.load(Ordering::Relaxed);
    let edit = match restore_edit(&state.design, &trial, epoch) {
        Ok(Some(edit)) => edit,
        Ok(None) => {
            show_toast(ui, CURRENT_TRIAL_TEXT, MessageKind::Info);
            return;
        }
        Err(reason) => {
            show_toast(ui, &reason, MessageKind::Warning);
            return;
        }
    };
    let label = restore_label(trial.number);
    match state.session.try_apply_mapped(edit, Some(label.as_str())) {
        Ok((change, renumbering)) => {
            let _ = with_hub(|hub| hub.pick(None, None));
            // The replan below puts the real design on the stone; the edit watch must not see
            // the restore as an edit to record.
            super::own_edit_recorded(&state);
            refresh_after_renumbering_move(
                ui,
                &deps.render_ctx,
                &deps.preview_state,
                &deps.solid_last_solved,
                &state,
                &HistoryMove::new(change, renumbering),
            );
            drop(state);
            show_toast(ui, &restored_text(trial.number), MessageKind::Success);
            refresh_now(ui);
            raise(ui, events::TRIAL_RESTORED);
        }
        Err(error) => show_toast(ui, &cannot_take_text(&error.to_string()), MessageKind::Warning),
    }
}

/// "Compare to Current": the trial and the design now, side by side in the Compare window.
fn compare(ui: &MainWindow) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(trial) = selected_trial(ui) else {
        return;
    };
    open_variants_compare(
        VariantSide::fixed(trial.design, trial_side_label(trial.number)),
        VariantSide::open_design(),
    );
}

/// "Set as Baseline": the trial's design, with its masts, as the Baseline.
fn set_as_baseline(ui: &MainWindow) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(trial) = selected_trial(ui) else {
        return;
    };
    baseline::set_baseline_to(
        ui,
        &trial.design,
        trial.solved.clone(),
        None,
        &trial_side_label(trial.number),
    );
}

/// "Save as Variant...": the trial's design (not the design now) as a variant in the library.
fn save_as_variant(ui: &MainWindow) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(trial) = selected_trial(ui) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    variants::save_design(
        ui,
        &deps.variants,
        trial.design,
        &trial_side_label(trial.number),
        &trial.note,
        trial.design_epoch,
    );
}

/// The number of the trial that moves into the place of `removed` in the shown order: the next
/// one, for the last one the one before it, -1 when nothing is left or `removed` was not shown.
pub(super) fn next_in_place(shown: &[i32], removed: i32) -> i32 {
    let Some(at) = shown.iter().position(|&number| number == removed) else {
        return -1;
    };
    shown
        .get(at + 1)
        .or_else(|| at.checked_sub(1).and_then(|before| shown.get(before)))
        .copied()
        .unwrap_or(-1)
}

/// "Delete": removes the selected trial and answers the number of the trial that now stands in
/// its place, -1 when there is none.
fn delete(ui: &MainWindow) -> i32 {
    // Read before the delete: the refresh changes the rows.
    let shown: Vec<i32> = ui
        .global::<TrialsModel>()
        .get_rows()
        .iter()
        .map(|row| row.number)
        .collect();
    let Some(number) = with_hub(Hub::delete_picked).flatten() else {
        show_toast(ui, NO_SELECTION_TEXT, MessageKind::Info);
        return -1;
    };
    // The note goes with the trial, and no message about it is wanted.
    ui.global::<TypedDrafts>()
        .invoke_discard(format!("trial-note:{number}").into());
    stone_preview::end(ui, &PreviewOwner::Trial { number });
    refresh_now(ui);
    i32::try_from(number).map_or(-1, |number| next_in_place(&shown, number))
}

// --- the table -----------------------------------------------------------------------------

/// The star of trial `number`.
fn toggle_star(ui: &MainWindow, number: u32) {
    let _ = with_hub(|hub| hub.book.toggle_star(number));
    refresh_now(ui);
}

/// The typed note of the trial `number` names: "" when it is kept, else the sentence why not.
/// Shows no message; the draft store does.
fn commit_note(ui: &MainWindow, number: &str, text: &str) -> SharedString {
    match with_hub(|hub| hub.keep_note(number, text)) {
        None => EDITOR_BUSY_TEXT.into(),
        Some(Err(reason)) => reason.into(),
        Some(Ok(())) => {
            refresh_now(ui);
            SharedString::new()
        }
    }
}

// --- re-scoring and measuring ---------------------------------------------------------------

/// The Cancel of a re-score's chip: drops the run, which stops its thread and ends its job.
pub(super) fn cancel_rescore() {
    let window = with_hub(|hub| {
        hub.rescoring = None;
        hub.ui.as_ref().and_then(slint::Weak::upgrade)
    });
    if let Some(ui) = window.flatten() {
        refresh_now(&ui);
    }
}

/// The Cancel of a pattern measurement's chip: drops the run, which stops its thread and ends
/// its job.
pub(super) fn cancel_pattern() {
    let window = with_hub(|hub| {
        hub.pattern_run = None;
        hub.ui.as_ref().and_then(slint::Weak::upgrade)
    });
    if let Some(ui) = window.flatten() {
        refresh_now(&ui);
    }
}

/// "Measure the Pattern": traces the selected trial's rock stack (and the Baseline's, for the
/// changes) under the Grading tray on a thread of its own. Nothing starts it but this button.
fn measure_pattern(ui: &MainWindow) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(trial) = selected_trial(ui) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    let catalogue = window_catalogue();
    let (material, current_key, now_effects) = {
        let Ok(state) = deps.state.try_borrow() else {
            show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
            return;
        };
        // The material of the design now; a design that names none is traced at its own
        // refractive index, as the re-score does, and one that cannot be resolved is refused.
        match RenderContext::design_material(&deps.render_ctx, &state.design) {
            Ok(material) => (
                material,
                record::key_of_design(&catalogue, &state.design),
                state.design.render_effects,
            ),
            Err(problem) => {
                show_toast(ui, &problem.sentence(), MessageKind::Error);
                return;
            }
        }
    };
    let design = match pattern_subject(&trial, &current_key, &now_effects) {
        Ok(design) => design,
        Err(reason) => {
            show_toast(ui, reason, MessageKind::Info);
            return;
        }
    };
    let filed_under = trial.material_key;
    let subject = baseline_clone().map(|(_, snapshot)| pattern_measure::Subject {
        design: snapshot.design,
        solved: snapshot.solved,
    });
    let Some(baseline) = with_hub(|hub| hub.baseline_job(subject)) else {
        return;
    };
    let job = pattern_measure::Job {
        number: trial.number,
        trial: pattern_measure::Subject {
            design,
            solved: trial.solved,
        },
        baseline,
        material,
    };
    let Some(ticket) = long_jobs::begin_or_tell(
        ui,
        JobSpec::with_chip(
            LongJob::PatternMeasure,
            "Measure the Pattern",
            Box::new(cancel_pattern),
        ),
    ) else {
        return;
    };
    match pattern_measure::start(job) {
        Ok(mut run) => {
            run.ticket = Some(ticket);
            let _ = with_hub(|hub| {
                hub.pattern_stamp = hub.current_stamp();
                hub.pattern_filed = filed_under;
                hub.pattern_run = Some(run);
            });
            refresh_now(ui);
        }
        Err(error) => show_toast(
            ui,
            &refusal_sentence("The pattern could not be measured", &error),
            MessageKind::Error,
        ),
    }
}

/// "Re-score Trials": scores the trials of another material, or not scored, under the design's
/// material and the Grading tray, on a thread of its own.
fn rescore_trials(ui: &MainWindow) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(deps) = deps() else {
        return;
    };
    let (now, material) = {
        let Ok(state) = deps.state.try_borrow() else {
            show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
            return;
        };
        // A design that names no material is scored at its own refractive index, not as
        // diamond: the same resolution Optimize, the sweep and the strip use. One that cannot
        // be resolved is refused with the reason.
        match RenderContext::design_material(&deps.render_ctx, &state.design) {
            Ok(material) => (state.design.clone(), material),
            Err(problem) => {
                show_toast(ui, &problem.sentence(), MessageKind::Error);
                return;
            }
        }
    };
    // A second press while a re-score runs is refused by the run's own ticket.
    let Some(items) = with_hub(|hub| hub.rescore_items(&now)) else {
        return;
    };
    if items.is_empty() {
        show_toast(ui, ALL_SCORED_TEXT, MessageKind::Info);
        return;
    }
    let job = rescore::Job { items, material };
    let Some(ticket) = long_jobs::begin_or_tell(
        ui,
        JobSpec::with_chip(
            LongJob::TrialScores,
            "Re-score Trials",
            Box::new(cancel_rescore),
        ),
    ) else {
        return;
    };
    match rescore::start(job) {
        Ok(mut run) => {
            run.asked_under = record::key_of_design(&window_catalogue(), &now);
            run.ticket = Some(ticket);
            let _ = with_hub(|hub| {
                hub.unscored.clear();
                hub.rescoring = Some(run);
            });
            refresh_now(ui);
        }
        Err(error) => show_toast(
            ui,
            &refusal_sentence("The trials could not be scored", &error),
            MessageKind::Error,
        ),
    }
}
