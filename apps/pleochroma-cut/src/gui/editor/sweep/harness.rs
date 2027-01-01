//! The Angle Sweep dialog's seam for the UI harness and the unit tests: a finished sweep
//! written by hand, handed to the open dialog the way the worker thread's answer is.

use super::controller;
use crate::SweepModel;
use pleochroma_editor::{
    ResultBasis,
    sweep::{Sweep2dOutcome, SweepOutcome},
};
use slint::ComponentHandle as _;

/// Delivers `outcome` as the One Tier sweep of the design now open; `false` without an open
/// dialog, which is then left as it is.
pub(in crate::gui::editor) fn publish_sweep(outcome: SweepOutcome) -> bool {
    let Some(controller) = controller() else {
        return false;
    };
    let Some(ui) = controller.ui.upgrade() else {
        return false;
    };
    if !ui.global::<SweepModel>().get_dialog_open() {
        return false;
    }
    let basis = ResultBasis::of(&controller.editor.borrow().session);
    controller.dialog.borrow_mut().basis = Some(basis);
    controller.finish(&ui, outcome);
    true
}

/// Delivers `outcome` as the Two Tiers sweep of the design now open; `false` without an open
/// dialog in Two Tiers mode, which is then left as it is.
pub(in crate::gui::editor) fn publish_sweep_2d(outcome: Sweep2dOutcome) -> bool {
    let Some(controller) = controller() else {
        return false;
    };
    let Some(ui) = controller.ui.upgrade() else {
        return false;
    };
    let model = ui.global::<SweepModel>();
    if !model.get_dialog_open() || model.get_mode() != 1 {
        return false;
    }
    let basis = ResultBasis::of(&controller.editor.borrow().session);
    controller.two.borrow_mut().basis = Some(basis);
    controller.finish_2d(&ui, outcome);
    true
}
