//! What the rows of the open design read off the window.

use pleochroma_cut::{EditorModel, MainWindow, RetargetModel, VerdictModel};
use slint::{ComponentHandle, Model};

/// What the solve and the checks show, for the message of a failed row.
pub(super) fn solve_state_seen(ui: &MainWindow) -> String {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    format!(
        "solve state {:?}, running {}, status {:?}, checks stale {}, busy {}, {} tiers",
        editor.get_solve_state(),
        editor.get_solve_running(),
        editor.get_status_text(),
        verdict.get_stale(),
        verdict.get_busy(),
        editor.get_tiers().row_count()
    )
}

/// The index of the reason whose Fix button reads `label`.
pub(super) fn reason_with_fix(ui: &MainWindow, label: &str) -> Option<i32> {
    let reasons = ui.global::<VerdictModel>().get_reasons();
    (0..reasons.row_count())
        .find(|&i| {
            reasons
                .row_data(i)
                .is_some_and(|reason| reason.fix_label == label)
        })
        .and_then(|i| i32::try_from(i).ok())
}

/// The place of the target `name` in the Retarget dialog's list.
pub(super) fn target_place(ui: &MainWindow, name: &str) -> Option<i32> {
    ui.global::<RetargetModel>()
        .get_material_options()
        .iter()
        .position(|option| option.as_str() == name)
        .and_then(|index| i32::try_from(index).ok())
}
