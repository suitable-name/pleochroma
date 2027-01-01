//! Direct-invoke rows of the secondary windows: Rough Planner, Compare and Help.
//!
//! Callbacks on the allow list (`coverage_allow.rs`) have no row. Default arguments are the empty
//! value of each parameter type, except where a row gives its own value.

use super::{table::{Invoke, Row, Setup}, windows_reach::plan_block};
use crate::scenarios::planner_runs::save_plan_as;
use crate::support::reach;
use pleochroma_cut::*;
use pleochroma_vault::{db::sqlite::Database, model::saved_rough_plan::SavedRoughPlan};
use std::path::Path;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// Planner setup, Planner window, shared state.
const PLANNER_PLANNER_SHARED: &[Row] = rows!(RoughPlannerWindow, Planner, Planner, false;
    RoughPlanModel.invoke_add_cut(Default::default());
    RoughPlanModel.invoke_add_inclusion();
    RoughPlanModel.invoke_base_field_committed();
    RoughPlanModel.invoke_begin_save(Default::default());
    RoughPlanModel.invoke_cut_faces_changed(Default::default(), Default::default());
    RoughPlanModel.invoke_cut_field_committed(Default::default());
    RoughPlanModel.invoke_cut_selected();
    RoughPlanModel.invoke_dismiss_scan_refusal();
    RoughPlanModel.invoke_export_saved(Default::default());
    RoughPlanModel.invoke_finding_show(Default::default());
    RoughPlanModel.invoke_fit_to_weight();
    RoughPlanModel.invoke_legend_picked(Default::default());
    RoughPlanModel.invoke_locate_inclusion();
    RoughPlanModel.invoke_plan_more_time();
    RoughPlanModel.invoke_redo_shape();
    RoughPlanModel.invoke_select_design(Default::default());
    RoughPlanModel.invoke_select_group(Default::default(), Default::default());
    RoughPlanModel.invoke_select_result(Default::default());
    RoughPlanModel.invoke_settle_fields();
    RoughPlanModel.invoke_show_all_in_library();
    RoughPlanModel.invoke_show_result_in_library(Default::default());
    RoughPlanModel.invoke_toggle_exclude(Default::default());
    RoughPlanModel.invoke_toggle_keep(Default::default());
    RoughPlanModel.invoke_undo_shape();
    RoughPlanModel.invoke_view_click(Default::default(), Default::default());
    RoughPlanModel.invoke_view_double_click(Default::default(), Default::default());
    RoughPlanModel.invoke_view_drag_begin(Default::default(), Default::default());
    RoughPlanModel.invoke_view_drag_end();
    RoughPlanModel.invoke_view_hover(Default::default(), Default::default());
    RoughPlanModel.invoke_view_key(Default::default());
    RoughPlanModel.invoke_view_orbit(Default::default(), Default::default());
    RoughPlanModel.invoke_view_preset(Default::default());
    RoughPlanModel.invoke_view_resized(Default::default(), Default::default());
    RoughPlanModel.invoke_view_toggles_changed();
    RoughPlanModel.invoke_view_zoom(Default::default());
);

/// Planner setup, Planner window, fresh state per row.
const PLANNER_PLANNER_FRESH: &[Row] = rows!(RoughPlannerWindow, Planner, Planner, true;
    RoughPlanModel.invoke_cancel();
    RoughPlanModel.invoke_confirm_overwrite(Default::default());
    RoughPlanModel.invoke_confirm_replace(Default::default());
    RoughPlanModel.invoke_confirm_save();
    RoughPlanModel.invoke_delete_saved(Default::default());
    RoughPlanModel.invoke_import_obj();
    RoughPlanModel.invoke_import_saved();
    RoughPlanModel.invoke_new_model();
    RoughPlanModel.invoke_open_help();
    RoughPlanModel.invoke_open_in_editor(Default::default(), Default::default());
    RoughPlanModel.invoke_open_saved(Default::default());
    RoughPlanModel.invoke_plan();
    RoughPlanModel.invoke_remove_cut(Default::default());
    RoughPlanModel.invoke_remove_inclusion(Default::default());
    RoughPlanModel.invoke_replan_loaded();
    RoughPlanModel.invoke_rescan_units(Default::default());
    RoughPlanModel.invoke_restore_all_excluded();
    RoughPlanModel.invoke_restore_excluded(Default::default());
    RoughPlanModel.invoke_set_base(Default::default());
);

const PLANNER_RENAME: &[Row] = checked_rows!(Planner, true;
    RoughPlanModel.rename_saved => planner_refuses_a_blank_saved_name;
);

fn read_saved_plan(id: i32) -> Result<SavedRoughPlan, String> {
    let path = harness_support::database_path();
    super::read_back("saved-plan-read", move || {
        let file = path.to_str().ok_or("the fixture library path is not UTF-8")?;
        let db = Database::open_read_only(file).map_err(|why| format!("cannot open the fixture library: {why:#}"))?;
        db.get_saved_rough_plan(i64::from(id)).map_err(|why| format!("cannot read the saved plan: {why:#}"))?
            .ok_or_else(|| format!("the saved plan {id} is missing"))
    })
}

fn planner_refuses_a_blank_saved_name(_: &MainWindow) -> Result<(), String> {
    const NAME: &str = "Checked Planner Rename Fixture";
    const RENAMED: &str = "Checked Planner Rename Result";
    const REFUSAL: &str = "A saved plan needs a name.";
    plan_block(3)?;
    save_plan_as(Some(NAME))?;
    let planner = harness_support::rough_planner_window().ok_or("the planner is gone")?;
    let model = planner.global::<RoughPlanModel>();
    let find_plan = || model.get_saved_plans().iter().find(|row| row.name == NAME);
    reach("the saved plan for Rename is listed", Duration::from_secs(10), || find_plan().is_some())?;
    let row = find_plan().ok_or("the saved plan disappeared from the list")?;
    let before = read_saved_plan(row.id)?;
    if before.meta.name != NAME {
        return Err(format!("the plan {} has unexpected stored name {:?}", row.id, before.meta.name));
    }

    // Outside Saved Plans the real refusal goes to the planner's message board as well.
    model.set_results_tab(0);
    let mark = harness_support::message_mark();
    model.invoke_rename_saved(row.id, "  ".into());
    let notes = harness_support::messages_since(mark);
    let warnings: Vec<_> = notes.iter().filter(|note| matches!(note.kind.as_str(), "warning" | "error")).collect();
    let [warning] = warnings.as_slice() else {
        return Err(format!("the blank rename should raise one planner warning, got {notes:?}"));
    };
    if warning.window != "RoughPlannerWindow" || warning.kind != "warning" || warning.text != REFUSAL {
        return Err(format!("the blank rename raised the wrong message: {warning:?}"));
    }
    let messages = planner.global::<MessageModel>();
    let rows = messages.get_rows();
    let cards: Vec<_> = rows.iter().filter(|card| card.kind == "warning" && card.text == REFUSAL).collect();
    let [card] = cards.as_slice() else {
        return Err(format!("the planner shows {} cards for the blank rename", cards.len()));
    };
    messages.invoke_dismiss(card.id);
    reach("the planner's exact rename warning is dismissed", Duration::from_secs(5), || {
        messages.get_rows().iter().all(|row| row.id != card.id && row.text != REFUSAL)
    })?;
    if model.get_error_text() != REFUSAL {
        return Err(format!("the planner error line was {:?}", model.get_error_text()));
    }
    if read_saved_plan(row.id)? != before
        || find_plan().is_none_or(|current| current.id != row.id || current.name != row.name)
    {
        return Err(format!("the blank rename changed saved plan {}", row.id));
    }

    let retry = harness_support::message_mark();
    model.invoke_rename_saved(row.id, RENAMED.into());
    reach("the renamed plan appears under its original ID", Duration::from_secs(10), || {
        model.get_saved_plans().iter().any(|plan| plan.id == row.id && plan.name == RENAMED)
    })?;
    let renamed = read_saved_plan(row.id)?;
    if renamed.meta.name != RENAMED || renamed.meta.created_at != before.meta.created_at
        || renamed.meta.summary != before.meta.summary || renamed.payload_version != before.payload_version
    {
        return Err(format!("the valid rename did not retain the saved record for plan {}", row.id));
    }
    let shown = harness_support::planner_plan_contents()
        .ok_or("the saved plan has no shown revision")?.revision.0;
    model.invoke_open_saved(row.id);
    reach("the renamed plan opens and clears the old refusal", Duration::from_secs(10), || {
        model.get_loaded_banner().contains(RENAMED) && model.get_error_text().is_empty()
            && harness_support::planner_plan_contents().is_some_and(|plan| plan.revision.0 != shown)
    })?;
    let later = harness_support::messages_since(retry);
    if let Some(problem) = harness_support::first_problem(&later) {
        return Err(format!("the valid rename or reopening raised {problem:?}"));
    }
    Ok(())
}

const PLANNER_CUT: &[Row] = checked_rows!(Planner, true;
    RoughPlanModel.invoke_cut_field_edited => planner_checks_live_cut_depth;
);

fn planner_checks_live_cut_depth(_: &MainWindow) -> Result<(), String> {
    let planner = harness_support::rough_planner_window().ok_or("the planner is gone")?;
    let model = planner.global::<RoughPlanModel>();
    model.invoke_cut_field_edited(999, 5, "a number from a missing row".into());
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    let index = model.get_cuts().row_count();
    model.invoke_add_cut(2);
    let initial = model.get_cuts().row_data(index).ok_or("the missing row poisoned a new face cut")?;
    let index_i32 = i32::try_from(index).map_err(|error| error.to_string())?;
    model.invoke_cut_field_edited(index_i32, 5, "abc".into());
    let refused = model.get_cuts().row_data(index).ok_or("the face cut disappeared")?;
    if refused.error != "Depth must be a number in mm." || refused.depth != initial.depth {
        return Err(format!("invalid depth changed the cut or reported {:?}", refused.error));
    }
    model.invoke_cut_field_edited(index_i32, 5, "2.75".into());
    let corrected = model.get_cuts().row_data(index).ok_or("the corrected cut disappeared")?;
    if !corrected.error.is_empty() {
        return Err(format!("the valid depth still reports {:?}", corrected.error));
    }
    model.invoke_cut_field_committed(index_i32);
    model.invoke_undo_shape();
    let undone = model.get_cuts().row_data(index).ok_or("Undo removed the face cut")?;
    model.invoke_redo_shape();
    let redone = model.get_cuts().row_data(index).ok_or("Redo removed the face cut")?;
    if undone.depth == initial.depth && redone.depth == "2.75" && redone.error.is_empty() {
        Ok(())
    } else {
        Err(format!("the committed depth should undo to {:?} and redo to 2.75, found {:?} and {:?}", initial.depth, undone.depth, redone.depth))
    }
}

const PLANNER_CLOSE: &[Row] = checked_rows!(Planner, true;
    RoughPlannerWindow.close_window => planner_close_keeps_its_tab;
);

/// Hides the open planner by direct callback and reopens it through the main window.
fn planner_close_keeps_its_tab(ui: &MainWindow) -> Result<(), String> {
    let planner = harness_support::rough_planner_window().ok_or("the planner is gone")?;
    let model = planner.global::<RoughPlanModel>();
    if !planner.window().is_visible() {
        return Err("the planner did not start open".to_owned());
    }
    model.set_results_tab(1);
    planner.invoke_close_window();
    reach("Close hides the planner", Duration::from_secs(5), || {
        !planner.window().is_visible()
    })?;
    ui.global::<RoughPlanModel>().invoke_open();
    reach("the planner reopens on Saved Plans", Duration::from_secs(5), || {
        harness_support::rough_planner_window().is_some_and(|window| {
            window.window().is_visible() && window.global::<RoughPlanModel>().get_results_tab() == 1
        })
    })
}

/// Compare setup, Compare window, shared state.
const COMPARE_COMPARE_SHARED: &[Row] = rows!(CompareWindow, Compare, Compare, false;
    CompareModel.invoke_drag_begin();
    CompareModel.invoke_drag_end();
    CompareModel.invoke_mode_changed();
    CompareModel.invoke_orbit(Default::default(), Default::default());
    CompareModel.invoke_renderer_changed(Default::default());
    CompareModel.invoke_renderer_changed(2);
    CompareModel.invoke_reset_pose();
    CompareModel.invoke_size_changed(Default::default(), Default::default());
    CompareModel.invoke_tilt_cancelled();
    CompareModel.invoke_tilt_requested();
    CompareModel.invoke_zoom(Default::default());
);

/// Compare setup, Compare window, fresh state per row.
const COMPARE_COMPARE_FRESH: &[Row] = rows!(CompareWindow, Compare, Compare, true;
    CompareModel.invoke_close();
);

/// Help setup, Help window, shared state.
const HELP_HELP_SHARED: &[Row] = rows!(HelpWindow, Help, Help, false;
    HelpModel.invoke_back();
    HelpModel.invoke_forward();
    HelpModel.invoke_link_clicked(slint::SharedString::default());
    HelpModel.invoke_search(slint::SharedString::default());
);

/// The optimized desktop harness has the plain manual in the checkout.
const HELP_MANUAL: &[Row] = checked_rows!(Help, false;
    HelpModel.open_manual_files => opens_the_checkout_manual;
);

fn opens_the_checkout_manual(_: &MainWindow) -> Result<(), String> {
    let help = harness_support::help_window().ok_or("Help is not open")?;
    let before = harness_support::take_opened();
    if !before.is_empty() {
        return Err(format!("{} unasked opener capture(s) preceded Open the manual folder", before.len()));
    }
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/manual");
    let expected = expected.canonicalize().map_err(|error| error.to_string())?;
    help.global::<HelpModel>().invoke_open_manual_files();
    let mut targets = Vec::new();
    reach("the opener receives the manual folder", Duration::from_secs(5), || {
        targets.extend(harness_support::take_opened());
        !targets.is_empty()
    })?;
    if let [target] = targets.as_slice()
        && Path::new(target).canonicalize().is_ok_and(|opened| {
            opened == expected && opened.join("README.md").is_file()
        })
    {
        return Ok(());
    }
    Err(format!("the opener received {} target(s), expected exactly the checkout manual folder", targets.len()))
}

/// Help setup, Help window, fresh state per row.
const HELP_HELP_FRESH: &[Row] = rows!(HelpWindow, Help, Help, true;
    HelpModel.invoke_close_window();
);

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    [
        PLANNER_PLANNER_SHARED,
        PLANNER_RENAME,
        PLANNER_PLANNER_FRESH,
        PLANNER_CUT,
        PLANNER_CLOSE,
        COMPARE_COMPARE_SHARED,
        COMPARE_COMPARE_FRESH,
        HELP_HELP_SHARED,
        HELP_MANUAL,
        HELP_HELP_FRESH,
    ]
    .into_iter()
    .flatten()
    .collect()
}
