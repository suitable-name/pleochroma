//! The Angle Sweep dialog follows the open design: after an edit, Undo or Redo it lists its
//! tiers again and keeps each choice on its tier, another document closes it, and results of
//! an earlier design are marked as old.

use super::{Controller, controller, present, present2d};
use crate::{
    EditorModel, MainWindow, SweepModel,
    gui::{messages::MessageKind, model_sync::set_options, show_toast},
};
use pleochroma_editor::{
    HistoryDesignId,
    sweep::{
        NOTHING_TO_SWEEP, TierChoice, default_b_choice, default_choice, followed, form_notice,
        left_out_notice, tier_choices,
    },
};
use slint::{ComponentHandle, SharedString};

/// What the dialog says when it closed because another design was opened.
const CLOSED_FOR_ANOTHER_DESIGN: &str =
    "The Angle Sweep was closed, because another design was opened.";

/// What a change of the design means for the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogStep {
    /// The dialog is closed.
    Nothing,
    /// Another document is open: the dialog closes.
    OtherDesign,
    /// No tier can be swept any more: the dialog closes.
    NothingToSweep,
    /// The same document after an edit: the dialog follows.
    Follow,
}

/// The first decision of [`design_moved`]: `opened_on` is the design the dialog was opened on
/// (`None` counts as another one), `tiers` how many tiers a sweep can vary now.
pub(super) fn dialog_step(
    open: bool,
    opened_on: Option<&HistoryDesignId>,
    now: &HistoryDesignId,
    tiers: usize,
) -> DialogStep {
    if !open {
        DialogStep::Nothing
    } else if !opened_on.is_some_and(|opened| opened.same_document(now)) {
        DialogStep::OtherDesign
    } else if tiers == 0 {
        DialogStep::NothingToSweep
    } else {
        DialogStep::Follow
    }
}

/// The open design is another one now. Called by `design_moved` with no borrow held.
pub(in crate::gui::editor) fn design_moved(ui: &MainWindow, design: &HistoryDesignId) {
    let Some(controller) = controller() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    if !model.get_dialog_open() {
        return;
    }
    let choices = tier_choices(&controller.editor.borrow().design);
    let step = dialog_step(
        true,
        controller.opened_on.borrow().as_ref(),
        design,
        choices.len(),
    );
    match step {
        DialogStep::Nothing => {}
        DialogStep::OtherDesign => {
            controller.close();
            show_toast(ui, CLOSED_FOR_ANOTHER_DESIGN, MessageKind::Info);
        }
        DialogStep::NothingToSweep => {
            controller.close();
            show_toast(ui, NOTHING_TO_SWEEP, MessageKind::Info);
        }
        DialogStep::Follow => {
            controller.follow_design(ui, choices);
            controller.push_result_state(ui);
        }
    }
}

impl Controller {
    /// Lists `choices` again and keeps each choice of the form on its tier.
    fn follow_design(&self, ui: &MainWindow, choices: Vec<TierChoice>) {
        let model = ui.global::<SweepModel>();
        // A waiting tilt question was asked about the design before.
        self.two.borrow_mut().pending = None;
        model.set_confirm_tilt_text("".into());
        let selected = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok();
        let shown = self.two.borrow().shown;
        let (found_a, found_b, saved) = {
            let dialog = self.dialog.borrow();
            let two = self.two.borrow();
            (
                dialog.follow(&choices, model.get_tier_index()),
                dialog.follow(&choices, model.get_tier_b_index()),
                two.saved
                    .as_ref()
                    .and_then(|saved| saved.follow(&dialog, &choices)),
            )
        };
        let (across, gone_a) = followed(found_a, default_choice(&choices, selected));
        let (down, gone_b) = if shown {
            let tiers: Vec<usize> = choices.iter().map(|choice| choice.tier).collect();
            let fallback = default_b_choice(
                &self.editor.borrow().design,
                &tiers,
                usize::try_from(across).unwrap_or(0),
            );
            followed(found_b, fallback)
        } else {
            (found_b.unwrap_or(0), false)
        };
        let labels: Vec<SharedString> = choices
            .iter()
            .map(|choice| choice.label.as_str().into())
            .collect();
        self.dialog.borrow_mut().list(choices);
        self.two.borrow_mut().saved = saved;
        // The entries first: a combo box corrects its index when it gets a new list.
        set_options(&model.get_tier_names(), &labels, |new| {
            model.set_tier_names(new);
        });
        model.set_tier_index(across);
        model.set_tier_b_index(down);
        self.judge_form(ui, shown, gone_a, gone_b);
        let left_out = left_out_notice(&self.editor.borrow().design);
        model.set_notice_text(form_notice(gone_a || gone_b, &left_out).into());
    }

    /// Judges the form after its tiers were followed: a tier that is gone gives its
    /// replacement its own starting range, everything typed stays otherwise.
    fn judge_form(&self, ui: &MainWindow, shown: bool, gone_a: bool, gone_b: bool) {
        if !shown {
            if gone_a {
                self.tier_changed();
            } else {
                self.form_changed();
            }
            return;
        }
        if gone_a {
            self.tier_a_changed();
        }
        if gone_b {
            self.tier_b_changed();
        }
        self.check_two_tier(ui);
    }

    /// Says for both modes whether the shown results can still be used.
    fn push_result_state(&self, ui: &MainWindow) {
        let (rows, cells) = (self.rows_are_old(), self.cells_are_old());
        present::push_pointer(ui, &self.dialog.borrow(), rows);
        present2d::push_marks(ui, &self.two.borrow(), cells);
        let model = ui.global::<SweepModel>();
        model.set_stale_text(present::stale_text(rows));
        model.set_stale_text_2d(present::stale_text(cells));
    }
}
