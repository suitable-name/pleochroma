//! The verdict's Fix buttons: plan on a worker, apply as ONE undo step, say so in a toast.
//!
//! The click goes: [`fix_reason`] checks the verdict on screen still describes the design and,
//! for a fix whose question is known up front (a removal), asks it with the heading and button
//! the fix names. [`start`] then hands the planning (`pleochroma_editor::verdict::plan_fix`,
//! which solves candidates and so takes a moment) to a thread. [`finish_fix`] runs back on the
//! UI thread. A plan that carries its own question (the snap to meet points, which names the
//! facets it would cut away: only planning finds them) asks it now, and nothing is applied
//! unless the cutter agrees. [`apply_plan`] applies the planned edit through the editor session
//! (one history step, so one Undo takes it back), refreshes the panel the way an Undo does,
//! selects the tier the plan names and toasts the sentence.
//!
//! The fix "Explore Paths" of the pattern note plans no edit: [`start`] opens the Paths mode
//! (`gui::editor::explore::open_paths`) and nothing is planned or applied.
//!
//! Nothing is applied when the design changed meanwhile (the plan was made for another
//! design) or when the planner refused: the cutter gets the planner's plain sentence instead.

use super::{SLOT, ensure_current, next_fix_request, pending_fix, present, services};
use crate::{
    EditorModel, MainWindow,
    gui::{
        editor::{
            callbacks::{HistoryMove, refresh_after_renumbering_move},
            native_io::ask_write_confirm,
            relation_ui::take_cleared_relations_sentence,
        },
        messages::MessageKind,
        show_toast,
        thread_start::{refusal_sentence, start_thread},
    },
};
use pleochroma_cut_core::ConstraintTier;
use pleochroma_editor::verdict::{FixAction, FixPlan, plan_fix};
use slint::ComponentHandle;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::Ordering,
};

/// Said when the planner stopped unexpectedly.
const PLANNER_FAILED: &str = "The fix stopped unexpectedly. Nothing was changed.";

/// Said when the editor state was in use and the fix could not be applied.
const EDITOR_BUSY: &str = "The editor is busy. Try the fix again.";

/// What a Fix is authorized against: the document and the exact design state the verdict was
/// worked out for, and the refractive index it used. Tiers alone cannot tell the same tiers of
/// another document, or after a changed index or preform, apart; the generation counts every edit,
/// undo, redo and replacement, and the epoch every replaced document.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FixKey {
    /// `EditorState::design_epoch` when the Fix was pressed.
    epoch: u64,
    /// `EditorState::generation` when the Fix was pressed.
    generation: u64,
    /// The refractive index of the verdict the Fix was offered on. A custom material edited in
    /// Optics changes it without an edit of the design, so neither counter moves.
    n_d: f64,
}

impl FixKey {
    /// The key of the verdict on screen, now.
    fn capture(services: &super::Services) -> Self {
        Self {
            epoch: services.design_epoch.load(Ordering::Relaxed),
            generation: services.generation.load(Ordering::Relaxed),
            n_d: SLOT.with(|slot| slot.n_d),
        }
    }

    /// Whether the design and its refractive index are still the ones the Fix was authorized
    /// for.
    fn holds(&self, services: &super::Services) -> bool {
        self.holds_at(
            services.design_epoch.load(Ordering::Relaxed),
            services.generation.load(Ordering::Relaxed),
            SLOT.with(|slot| slot.n_d),
        )
    }

    /// [`Self::holds`] for the counters and the index read.
    const fn holds_at(&self, epoch: u64, generation: u64, n_d: f64) -> bool {
        self.epoch == epoch && self.generation == generation && self.n_d.to_bits() == n_d.to_bits()
    }
}

/// Said when the design changed after the Fix was pressed.
const CHANGED_AFTER_PRESS: &str =
    "The design changed after the fix was chosen. Nothing was changed.";

/// `VerdictModel.fix_reason(index)`: the Fix button of reason `index` was pressed.
pub(super) fn fix_reason(ui: &MainWindow, index: i32) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(services) = services() else {
        return;
    };
    let Ok(state) = services.editor.try_borrow() else {
        show_toast(ui, EDITOR_BUSY, MessageKind::Info);
        return;
    };
    let ready = usize::try_from(index)
        .map_err(|_| "There is no such reason.".to_string())
        .and_then(|index| pending_fix(index, &state.design.tiers));
    drop(state);
    let key = FixKey::capture(&services);
    match ready {
        // A fix whose plan asks its own question is planned first (see `finish_fix`).
        Ok((action, Some(question))) if !action.asks_after_planning() => {
            // The heading and the button name what the fix does (a removal, ...).
            let heading = action.confirm_heading();
            let button = action.confirm_button();
            ask_write_confirm(ui, heading, question, button, None, move |ui| {
                start(ui, action, key);
            });
        }
        Ok((action, _)) => start(ui, action, key),
        Err(message) => show_toast(ui, &message, MessageKind::Info),
    }
}

/// Plans `action` against a copy of the design on a worker thread and applies the result.
fn start(ui: &MainWindow, action: FixAction, key: FixKey) {
    let Some(services) = services() else {
        return;
    };
    // The confirmation dialog may have been open a while, and a design replaced or edited since the
    // press is not the one the cutter chose the fix on, whatever its tiers say.
    if !key.holds(&services) {
        show_toast(ui, CHANGED_AFTER_PRESS, MessageKind::Info);
        return;
    }
    // A fix that opens the Paths mode plans nothing: the design is not touched.
    if action.opens_paths() {
        let Ok(state) = services.editor.try_borrow() else {
            show_toast(ui, EDITOR_BUSY, MessageKind::Info);
            return;
        };
        let current = ensure_current(&state.design.tiers);
        drop(state);
        if let Err(message) = current {
            show_toast(ui, &message, MessageKind::Info);
            return;
        }
        crate::gui::editor::explore::open_paths(ui);
        return;
    }
    // The confirmation dialog may have been open a while: check again.
    let Ok(state) = services.editor.try_borrow() else {
        show_toast(ui, EDITOR_BUSY, MessageKind::Info);
        return;
    };
    let checked = ensure_current(&state.design.tiers).map(|()| state.design.clone());
    drop(state);
    let design = match checked {
        Ok(design) => design,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Info);
            return;
        }
    };
    let n_d = key.n_d;
    let request = next_fix_request();
    SLOT.with_mut(|slot| slot.busy = true);
    present::set_busy(ui, true);
    let reference = design.tiers.clone();
    let ui_weak = ui.as_weak();
    let started = start_thread("design-fix-plan", move || {
        let planned = catch_unwind(AssertUnwindSafe(|| plan_fix(&design, &action, n_d)))
            .unwrap_or_else(|_| Err(PLANNER_FAILED.to_string()));
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            let land = move |ui: &MainWindow| finish_fix(ui, &action, key, reference, planned);
            #[cfg(feature = "ui-harness")]
            crate::harness_support::VERDICT_FIX_PLANS.deliver(request, &ui, land);
            #[cfg(not(feature = "ui-harness"))]
            land(&ui);
        });
    });
    #[cfg(feature = "ui-harness")]
    if started.is_ok() {
        crate::harness_support::VERDICT_FIX_PLANS.opened(request);
    }
    #[cfg(not(feature = "ui-harness"))]
    let _ = request;
    if let Err(error) = started {
        SLOT.with_mut(|slot| slot.busy = false);
        present::set_busy(ui, false);
        let sentence = refusal_sentence("The fix could not be planned", &error);
        show_toast(ui, &sentence, MessageKind::Error);
    }
}

/// The planner's answer, back on the UI thread: a refusal is toasted; a plan that carries a
/// question asks it first (nothing is applied unless the cutter agrees); any other plan is
/// applied when it still fits the design. Returns whether the plan was taken (applied, or
/// asked about).
fn finish_fix(
    ui: &MainWindow,
    action: &FixAction,
    key: FixKey,
    reference: Vec<ConstraintTier>,
    planned: Result<FixPlan, String>,
) -> bool {
    SLOT.with_mut(|slot| slot.busy = false);
    present::set_busy(ui, false);
    let plan = match planned {
        Ok(plan) => plan,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return false;
        }
    };
    if let Some(question) = plan.confirm.clone() {
        ask_write_confirm(
            ui,
            action.confirm_heading(),
            question,
            action.confirm_button(),
            None,
            move |ui| {
                apply_plan(ui, key, &reference, plan);
            },
        );
        return true;
    }
    apply_plan(ui, key, &reference, plan)
}

/// Applies `plan`, made for a design with the tiers `reference`, when the design is still the one
/// `key` authorized (document, generation, index) and still has them. Returns whether it was
/// applied.
fn apply_plan(ui: &MainWindow, key: FixKey, reference: &[ConstraintTier], plan: FixPlan) -> bool {
    let Some(services) = services() else {
        return false;
    };
    if !key.holds(&services) {
        show_toast(ui, CHANGED_AFTER_PRESS, MessageKind::Info);
        return false;
    }
    let Ok(mut st) = services.editor.try_borrow_mut() else {
        show_toast(ui, EDITOR_BUSY, MessageKind::Error);
        return false;
    };
    // The plan was made for `reference`; any edit since (even a one-tier change) voids it,
    // including one made while its question was open.
    if st.design.tiers != reference {
        drop(st);
        show_toast(
            ui,
            "The design changed while the fix was being planned. Nothing was changed.",
            MessageKind::Info,
        );
        return false;
    }
    let FixPlan {
        edit,
        message,
        select,
        ..
    } = plan;
    match st.try_apply_mapped(edit, None) {
        Ok((change, renumbering)) => {
            // The same refresh an Undo makes: the selected row first follows its tier (a fix
            // that removes tiers moves the rows below them), then a full re-solve, the form
            // re-seeded, the preview replanned. The solve's result reaches the verdict
            // through the usual hook, so the fix is re-validated by the next verdict.
            refresh_after_renumbering_move(
                ui,
                &services.render_ctx,
                &services.preview_state,
                &services.solid_last_solved,
                &st,
                &HistoryMove::new(change, renumbering),
            );
            // A fix that removes a tier other tiers' relations read frees those relations:
            // say so here, so the notice does not wait for an unrelated message.
            let freed = take_cleared_relations_sentence(&mut st);
            drop(st);
            if let Some(tier) = select.and_then(|tier| i32::try_from(tier).ok()) {
                ui.global::<EditorModel>().set_selected_tier_index(tier);
            }
            let mut text = format!("{message} Undo (Ctrl+Z) puts it back.");
            if let Some(freed) = freed {
                text.push(' ');
                text.push_str(&freed);
            }
            show_toast(ui, &text, MessageKind::Success);
            true
        }
        Err(error) => {
            drop(st);
            show_toast(ui, &error.to_string(), MessageKind::Error);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Fix is authorized against the document and the exact design state
    /// it was pressed on. The same tiers after a replaced document (epoch) or after any edit that
    /// leaves the tiers alone, such as a changed refractive index or preform (generation), do
    /// not authorize it. Neither does a verdict worked out for another index
    /// (a custom material edited in Optics moves no counter).
    #[test]
    fn a_fix_holds_only_for_the_document_and_generation_it_was_pressed_on() {
        let key = FixKey {
            epoch: 3,
            generation: 40,
            n_d: 1.76,
        };
        assert!(key.holds_at(3, 40, 1.76));
        assert!(
            !key.holds_at(4, 40, 1.76),
            "another document with the same tiers"
        );
        assert!(
            !key.holds_at(3, 41, 1.76),
            "an edit that left the tiers alone"
        );
        assert!(!key.holds_at(3, 39, 1.76), "an undo");
        assert!(!key.holds_at(3, 40, 1.9), "the material's index changed");
    }
}
