//! Checked rows of the cancel callbacks. Each row starts the work, looks that it runs, cancels
//! it, waits for it to end, and expects the design to be as it was before the start.

use super::{
    super::{
        drag_cancel::{handles_ready, press_and_pull, select_crown},
    },
    rows_checked::toast_error,
    table::{Invoke, Row, Setup},
};
use crate::support::{app::pump, reach, waits::WORKER};
use pleochroma_cut::*;
use pleochroma_editor::solve_policy::SOLVE_CANCELLED_TEXT;
use slint::{ComponentHandle, Model};
use std::{path::PathBuf, time::Duration};

/// How long the tilt curves of the design may take to be measured.
const CURVES_WAIT: Duration = Duration::from_secs(120);

/// A one-line fingerprint of the design a cancel must not touch.
fn design_state(ui: &MainWindow) -> String {
    let editor = ui.global::<EditorModel>();
    format!(
        "{:?} | dirty={} undo={} redo={} solving={}",
        harness_support::editor_design_dump(),
        editor.get_is_dirty(),
        editor.get_can_undo(),
        editor.get_can_redo(),
        editor.get_solve_running()
    )
}

/// Expects the design to read as `before`.
fn unchanged(ui: &MainWindow, before: &str) -> Result<(), String> {
    if harness_support::editor_design_dump().is_none() {
        return Err("there is no design to compare".to_owned());
    }
    let after = design_state(ui);
    if before == after {
        Ok(())
    } else {
        Err(format!(
            "the cancel changed the design state: {before} -> {after}"
        ))
    }
}

/// The text of the newest error or warning after `mark`, or "no toast", for a failure message.
fn toast_text(mark: usize) -> String {
    toast_error(mark).unwrap_or_else(|| "no toast".to_owned())
}

/// An empty folder `name` in the working directory.
fn new_folder(name: &str) -> Result<PathBuf, String> {
    let dir = std::env::current_dir()
        .map_err(|e| format!("no working directory: {e}"))?
        .join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("cannot empty {}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Solve with its worker held: Cancel stops it and says so.
fn solve_cancel(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let before = design_state(ui);
    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    editor.invoke_solve();
    reach("the solve's worker is held", WORKER, || hold.waiting() == 1)?;
    editor.invoke_solve_cancel();
    reach("the solve ends", WORKER, || !editor.get_solve_running())?;
    let status = editor.get_status_text();
    drop(hold);
    pump(100);
    if status.as_str() != SOLVE_CANCELLED_TEXT {
        return Err(format!("after the cancel the status reads {status:?}"));
    }
    unchanged(ui, &before)
}

/// A still export of many samples: Cancel ends it, and no picture is written.
fn cancel_export(ui: &MainWindow) -> Result<(), String> {
    let folder = new_folder("harness_cancel_export")?;
    let export = ui.global::<ExportModel>();
    let mark = harness_support::message_mark();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(folder.clone());
    let before = design_state(ui);
    export.invoke_start_export(256, 256, 16_384, 0, 0, 4);
    let started = export.get_is_exporting() || export.get_preparing() == 1;
    if !started {
        return Err(format!(
            "the export did not start ({:?}, {})",
            export.get_status_message(),
            toast_text(mark)
        ));
    }
    reach("the export renders", WORKER, || export.get_is_exporting())?;
    // The pictures are counted in this folder, so the export must be writing to it.
    let written_to = export.get_directory();
    if written_to.as_str() != folder.to_string_lossy() {
        export.invoke_cancel_export();
        return Err(format!(
            "the export writes to {written_to:?}, not to {}",
            folder.display()
        ));
    }
    export.invoke_cancel_export();
    reach("the export ends", WORKER, || {
        !export.get_is_exporting() && export.get_preparing() == 0
    })?;
    let status = export.get_status_message();
    if status.as_str() != "Export cancelled." {
        return Err(format!("after the cancel the export reads {status:?}"));
    }
    let pictures = std::fs::read_dir(&folder)
        .map_err(|e| format!("cannot read {}: {e}", folder.display()))?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.path().extension().is_some_and(|extension| {
                extension.eq_ignore_ascii_case("png") || extension.eq_ignore_ascii_case("exr")
            })
        })
        .count();
    if pictures != 0 {
        return Err(format!("the cancelled export left {pictures} picture(s)"));
    }
    unchanged(ui, &before)
}

/// A tilt video over the whole range: Cancel ends it.
fn cancel_video_export(ui: &MainWindow) -> Result<(), String> {
    let folder = new_folder("harness_cancel_video")?;
    let model = ui.global::<TiltVideoExportModel>();
    model.set_start_angle_deg(-90);
    model.set_end_angle_deg(90);
    model.set_step_text("1".into());
    // The export is refused until the tilt curves of the design are measured.
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    reach("the tilt curves are measured", CURVES_WAIT, || {
        tilt.get_graph_brilliance_extra_axes().row_count() > 0
            && !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale()
    })?;
    let mark = harness_support::message_mark();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(folder);
    let before = design_state(ui);
    model.invoke_start_video_export(0);
    if !model.get_is_exporting() {
        return Err(format!(
            "the export did not start ({:?}, {})",
            model.get_status_message(),
            toast_text(mark)
        ));
    }
    model.invoke_cancel_video_export();
    reach("the video export ends", WORKER, || !model.get_is_exporting())?;
    let status = model.get_status_message();
    tilt.invoke_toggle_dialog();
    // A frame may have been finished before the cancel arrived; the text then says more.
    if !status.starts_with("Video export cancelled.") {
        return Err(format!("after the cancel the export reads {status:?}"));
    }
    unchanged(ui, &before)
}

/// The angle sweep of the dialog: Cancel ends it and says so. A sweep that only ran to its end
/// reports "Done", not "Stopped".
fn sweep_cancel(ui: &MainWindow) -> Result<(), String> {
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(200);
    let mark = harness_support::message_mark();
    let before = design_state(ui);
    sweep.invoke_run();
    if !sweep.get_running() {
        return Err(format!("the sweep did not start ({})", toast_text(mark)));
    }
    sweep.invoke_cancel();
    reach("the sweep ends", WORKER, || !sweep.get_running())?;
    let status = sweep.get_status_text();
    if !status.starts_with("Stopped:") {
        return Err(format!("after the cancel the sweep reads {status:?}"));
    }
    unchanged(ui, &before)
}

/// The longest Optimize search of the Retarget dialog: Cancel ends it and says so.
fn cancel_optimize(ui: &MainWindow) -> Result<(), String> {
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    pump(100);
    reach("the Retarget check ends", WORKER, || {
        retarget.get_validity_state() != 1
    })?;
    retarget.set_mode_index(1);
    retarget.invoke_proposal_changed();
    pump(100);
    reach("the Optimize check ends", WORKER, || {
        retarget.get_validity_state() != 1
    })?;
    retarget.set_effort_index(2);
    let mark = harness_support::message_mark();
    let before = design_state(ui);
    retarget.invoke_search();
    if !retarget.get_is_busy() {
        return Err(format!("the search did not start ({})", toast_text(mark)));
    }
    retarget.invoke_cancel_optimize();
    reach("the search ends", WORKER, || !retarget.get_is_busy())?;
    let summary = retarget.get_search_summary();
    retarget.invoke_close();
    if summary.as_str() != "The search was cancelled." {
        return Err(format!("after the cancel the search reads {summary:?}"));
    }
    unchanged(ui, &before)
}

/// A pull of the angle handle: the cancel ends the gesture.
fn drag_cancel(ui: &MainWindow) -> Result<(), String> {
    if !(select_crown(ui) && handles_ready(ui)) {
        return Err("no handles to drag".to_owned());
    }
    let manipulate = ui.global::<ManipulateModel>();
    let before = design_state(ui);
    let pressed = press_and_pull(ui);
    if !(pressed && manipulate.get_dragging()) {
        return Err("the drag did not start".to_owned());
    }
    manipulate.invoke_drag_cancel();
    reach("the drag ends", WORKER, || !manipulate.get_dragging())?;
    pump(100);
    unchanged(ui, &before)
}

/// A slice line being drawn: the cancel takes it away.
fn slice_cancel(ui: &MainWindow) -> Result<(), String> {
    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_slice_mode(true);
    let before = design_state(ui);
    manipulate.invoke_slice_begin(100.0, 100.0);
    if !manipulate.get_slice_line_visible() {
        return Err("the line did not start".to_owned());
    }
    manipulate.invoke_slice_cancel();
    let ended = reach("the line goes", WORKER, || {
        !manipulate.get_slice_line_visible()
    });
    manipulate.set_slice_mode(false);
    ended?;
    unchanged(ui, &before)
}

const CANCEL_CHECKED: &[Row] = checked_rows!(Editor, true;
    EditorModel.solve_cancel => solve_cancel;
    ExportModel.cancel_export => cancel_export;
    ManipulateModel.drag_cancel => drag_cancel;
    ManipulateModel.slice_cancel => slice_cancel;
    SweepModel.cancel => sweep_cancel;
    TiltVideoExportModel.cancel_video_export => cancel_video_export;
    RetargetModel.cancel_optimize => cancel_optimize;
);

/// The rows of the cancel callbacks, in run order.
pub fn rows() -> Vec<&'static Row> {
    CANCEL_CHECKED.iter().collect()
}
