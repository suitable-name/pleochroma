//! What the scenarios of the comparisons wait for: a result, never the end of a status text.

use super::{dialogs, wait_open};
use crate::{
    scenarios::editor::{Card, replace_template, show_edit_tab, try_template},
    support::{HarnessApp, SecondaryWindow, app::wait_until, reach},
};
use pleochroma_cut::{
    CompareModel, EditorModel,
    harness_effects::judges::comparison::{ComparisonShown, PaneShown},
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// What the Compare window still misses of its result; `None` when it shows it.
fn missing_result() -> Option<String> {
    let Some(window) = harness_support::compare_window() else {
        return Some("the Compare window is not there".to_owned());
    };
    let model = window.global::<CompareModel>();
    let status = model.get_status();
    ComparisonShown {
        figure_rows: model.get_metric_rows().row_count(),
        before_width: model.get_before_image().size().width,
        after_width: model.get_after_image().size().width,
        status: &status,
    }
    .problem()
}

/// Whether the Compare window shows its result: figure rows and both pictures.
pub(in super::super) fn comparison_shown() -> bool {
    missing_result().is_none()
}

/// Waits for [`comparison_shown`]; the error holds the status line.
pub(in super::super) fn wait_for_comparison(timeout: Duration) -> Result<(), String> {
    let mut last = None;
    if wait_until(timeout, || {
        last = missing_result();
        last.is_none()
    }) {
        return Ok(());
    }
    let problem = last.or_else(missing_result).unwrap_or_default();
    Err(format!("the comparison did not finish: {problem}"))
}

/// Whether the pane of the main window shows a picture of every side it has.
pub(super) fn pane_shown(main: &CompareModel<'_>) -> bool {
    let status = main.get_status();
    PaneShown {
        is_open: main.get_is_open(),
        before_width: main.get_before_image().size().width,
        before_unavailable: main.get_before_unavailable(),
        after_width: main.get_after_image().size().width,
        after_waiting: main.get_after_waiting(),
        status: &status,
    }
    .problem()
    .is_none()
}

/// Brings a design and a snapshot of it up, edits the design, and opens the snapshot compare
/// window (what "Compare visually" does); returns once the window shows its result.
///
/// # Errors
///
/// The step that failed.
pub(in crate::scenarios) fn open_snapshot_compare(app: &HarnessApp) -> Result<(), String> {
    let ui = app.ui().clone_strong();
    // New Design is on the command bar of the Design place.
    show_edit_tab(app);
    // A design that is open already has unsaved changes, so Create asks before it replaces it.
    if ui.global::<EditorModel>().get_has_design() {
        replace_template(app, Card::First)?;
    } else {
        try_template(app, Card::First)?;
    }
    ui.global::<EditorModel>().invoke_snapshot_design();
    reach("the Baseline", Duration::from_secs(15), || {
        ui.global::<EditorModel>().get_has_snapshot()
    })
    .map_err(|why| format!("no Baseline was held: {why}"))?;
    if !dialogs::nudge_first_tier(&ui) {
        return Err("the first tier could not be edited".to_owned());
    }
    ui.global::<CompareModel>().invoke_open_snapshot();
    if !wait_open(SecondaryWindow::Compare, true, 10) {
        return Err("the Compare window did not open".to_owned());
    }
    wait_for_comparison(Duration::from_secs(40))
}
