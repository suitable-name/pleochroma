//! Hand-written rows of the direct-invoke table: callbacks called with VALID arguments and an
//! asserted effect. The cancel callbacks are in `rows_cancel.rs`.
//!
//! A callback with a checked row has no generated row. The
//! generated rows pass the empty value of each parameter type, which only reaches a handler's
//! validation ("... is not a number"); these reach the success path. A check that fails is a
//! `coverage-effect` finding, the callback still counts as invoked.

use super::{
    rows_checked_state::{
        apply_symmetry, commit_preform, facet_remove, gear_offset_degrees, grid_shape_changed,
        orbit_of, paths_dock, paths_open_gallery, paths_pop_out, raw_text_close, raw_text_open,
        toggle_ignored, toggle_planner_excluded,
    },
    table::{Invoke, Row, Setup},
};
use crate::{
    scenarios::editor::tier_count,
    support::{
        Ctx,
        app::{pump, wait_until},
        reach,
        waits::WORKER,
    },
};
use pleochroma_cut::{
    harness_effects::judges::tier_edits::{facet_added, panned_right, ring_distance},
    harness_support::verdicts,
    *,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod copy_metrics;

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// The newest error or warning raised after `mark`, if one was.
pub(super) fn toast_error(mark: usize) -> Option<String> {
    harness_support::messages_since(mark)
        .into_iter()
        .rev()
        .find(|message| matches!(message.kind.as_str(), "error" | "warning"))
        .map(|message| message.text)
}

/// Tier 0 as the table shows it: its angle as a number and its indices joined with commas.
pub(super) fn first_tier(ui: &MainWindow) -> Result<(f64, String), String> {
    let tier = ui
        .global::<EditorModel>()
        .get_tiers()
        .row_data(0)
        .ok_or("the editor lists no tier")?;
    let digits: String = tier
        .angle_full
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let angle = digits
        .parse::<f64>()
        .map_err(|_| format!("tier 0 angle {:?} does not parse", tier.angle_full))?;
    let indices = tier
        .indices_full
        .replace(',', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(",");
    Ok((angle, indices))
}

/// The index positions of tier 0.
fn tier0_positions<T: std::str::FromStr>(ui: &MainWindow) -> Result<Vec<T>, String> {
    let (_, indices) = first_tier(ui)?;
    indices
        .split(',')
        .filter(|token| !token.is_empty())
        .map(|token| {
            token
                .parse::<T>()
                .map_err(|_| format!("tier 0 position {token:?} does not parse"))
        })
        .collect()
}

/// The first `count` tiers of the block "Crown" that have index positions.
fn crown_rows(ui: &MainWindow, count: usize) -> Result<Vec<i32>, String> {
    let rows: Vec<i32> = ui
        .global::<EditorModel>()
        .get_tiers()
        .iter()
        .filter(|row| row.block == "Crown" && !row.indices_full.trim().is_empty())
        .map(|row| row.index)
        .take(count)
        .collect();
    if rows.len() == count {
        Ok(rows)
    } else {
        Err(format!(
            "the design has {} crown tier(s) with positions, {count} are needed",
            rows.len()
        ))
    }
}

/// The library entry the Library and Editor groups selected.
pub(super) fn selected_entry(ui: &MainWindow) -> i32 {
    ui.global::<LibraryModel>().get_selected_entry_id()
}

// ---------------------------------------------------------------------------------------------
// Startup group
// ---------------------------------------------------------------------------------------------

/// Loads a real (1x1) environment map from the profile's working directory: no error toast.
fn load_env_map(ui: &MainWindow) -> Result<(), String> {
    let dir = std::env::current_dir().map_err(|e| format!("no working directory: {e}"))?;
    let path = dir.join("harness_environment.hdr");
    let picture = crate::support::one_pixel_hdr([0x80, 0x80, 0x80, 0x81]);
    std::fs::write(&path, picture).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let mark = harness_support::message_mark();
    let settings = ui.global::<SettingsModel>();
    // The row's queued cancels would answer the dialog before the map.
    harness_support::clear_picker_answers();
    crate::support::choose_hdr_map(ui, &path);
    if !wait_until(Duration::from_secs(10), || settings.get_env_map_loaded()) {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        return Err(format!("a valid 1x1 HDR file did not load ({toast})"));
    }
    pump(200);
    toast_error(mark).map_or(Ok(()), |message| {
        Err(format!("loading a valid 1x1 HDR file raised: {message}"))
    })
}

/// Waits (the settings file is written after a short quiet time) for the settings file to hold
/// `needle`.
fn settings_file_holds(needle: &str) -> bool {
    wait_until(Duration::from_secs(5), || {
        std::fs::read_to_string(harness_support::settings_path())
            .is_ok_and(|text| text.contains(needle))
    })
}

/// The Map Rotation slider reports 135 degrees with a map loaded: the readout stays and the
/// settings file keeps the yaw.
fn env_map_turn_changed(ui: &MainWindow) -> Result<(), String> {
    load_env_map(ui)?;
    let settings = ui.global::<SettingsModel>();
    // The slider has set its own value by the time it reports it.
    settings.set_env_map_yaw_deg(135.0);
    ui.global::<ViewportModel>()
        .invoke_env_map_turn_changed(135.0);
    pump(100);
    let shown = settings.get_env_map_yaw_deg();
    if (shown - 135.0).abs() > 1e-3 {
        return Err(format!("the map rotation reads {shown} after 135 was set"));
    }
    if settings_file_holds("env_map_yaw_deg = 135.0") {
        Ok(())
    } else {
        Err("the settings file does not hold the 135 degree map rotation".to_owned())
    }
}

/// Switches the map's follow-the-camera on and off again at a map rotation of 90 degrees: on
/// takes the camera's yaw out of the rotation, off puts it back.
fn env_map_follow_changed(ui: &MainWindow) -> Result<(), String> {
    load_env_map(ui)?;
    let settings = ui.global::<SettingsModel>();
    let viewport = ui.global::<ViewportModel>();
    settings.set_env_map_yaw_deg(90.0);
    viewport.invoke_env_map_turn_changed(90.0);
    viewport.invoke_env_map_follow_changed(true);
    pump(100);
    if !settings.get_env_map_follows_camera() {
        return Err("the switch did not turn on".to_owned());
    }
    let following = settings.get_env_map_yaw_deg();
    if (following - 90.0).abs() < 1.0 {
        return Err(format!(
            "turning the switch on left the rotation at {following}: the picture would jump"
        ));
    }
    viewport.invoke_env_map_follow_changed(false);
    pump(100);
    let restored = settings.get_env_map_yaw_deg();
    if settings.get_env_map_follows_camera() || (restored - 90.0).abs() > 1e-2 {
        return Err(format!(
            "turning the switch off again left the rotation at {restored}, not 90"
        ));
    }
    Ok(())
}

/// A right-drag with a map loaded turns the map by 0.01 radian a pixel and leaves the light
/// where it is.
fn light_move_turns_the_map(ui: &MainWindow) -> Result<(), String> {
    load_env_map(ui)?;
    let settings = ui.global::<SettingsModel>();
    let light_before = (settings.get_light_yaw_deg(), settings.get_light_pitch_deg());
    ui.global::<ViewportModel>().invoke_light_move(10.0, 25.0);
    pump(100);
    let expected = 0.1_f32.to_degrees();
    let turned = settings.get_env_map_yaw_deg();
    if (turned - expected).abs() > 1e-2 {
        return Err(format!("the map turned to {turned}, not {expected}"));
    }
    let light_after = (settings.get_light_yaw_deg(), settings.get_light_pitch_deg());
    if light_before == light_after {
        Ok(())
    } else {
        Err(format!(
            "the light moved with a map loaded: {light_before:?} -> {light_after:?}"
        ))
    }
}

/// The Empty form's Create with a readable form: the editor holds a design afterwards, and the
/// window shows the Design place on its Tiers tab for it.
fn new_design_create(ui: &MainWindow) -> Result<(), String> {
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_new_design_create(
        1,
        "1.5".into(),
        "1.0".into(),
        "1.5".into(),
        0,
        "96".into(),
        "8".into(),
        true,
        0,
        0,
    );
    if !wait_until(Duration::from_secs(15), || {
        ui.global::<EditorModel>().get_has_design()
    }) {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        return Err(format!(
            "no design was created from a readable form ({toast})"
        ));
    }
    // The place and the tab are shown one event-loop turn after the design is there.
    let panel = ui.global::<ParametersModel>();
    if wait_until(Duration::from_secs(5), || {
        ui.get_active_tab() == 0 && panel.get_panel_tab() == 0 && panel.get_open()
    }) {
        Ok(())
    } else {
        Err(format!(
            "the new design did not bring up the Tiers tab (top tab {}, panel tab {}, panel open {})",
            ui.get_active_tab(),
            panel.get_panel_tab(),
            panel.get_open()
        ))
    }
}

/// The check of one field of the Empty form: a calculation is taken, 0 gets its sentence.
fn new_design_problem(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let answer =
        |text: &str| editor.invoke_new_design_problem(NewDesignField::HalfWidth, text.into());
    let (fine, refused) = (answer("3/2"), answer("0"));
    if fine.is_empty() && refused.as_str() == "Half-width: enter a number above 0." {
        Ok(())
    } else {
        Err(format!("3/2 answered {fine:?}, 0 answered {refused:?}"))
    }
}

const STARTUP_CHECKED: &[Row] = checked_rows!(Startup, true;
    ViewportModel.env_map_choose => load_env_map;
    ViewportModel.env_map_turn_changed => env_map_turn_changed;
    ViewportModel.env_map_follow_changed => env_map_follow_changed;
    ViewportModel.light_move => light_move_turns_the_map;
    EditorModel.new_design_create => new_design_create;
    EditorModel.new_design_problem => new_design_problem;
);

// ---------------------------------------------------------------------------------------------
// Library group
// ---------------------------------------------------------------------------------------------

// `toggle_ignored` and `toggle_planner_excluded` read the flag back from
// the rebuilt library list (`rows_checked_state.rs`).

const LIBRARY_CHECKED: &[Row] = checked_rows!(Library, true;
    LibraryModel.toggle_ignored => toggle_ignored;
    LibraryModel.toggle_planner_excluded => toggle_planner_excluded;
);

// ---------------------------------------------------------------------------------------------
// Editor group
// ---------------------------------------------------------------------------------------------

/// The inline angle box with a new angle for tier 0: tier 0 shows the angle that was typed.
fn inline_set_angle(ui: &MainWindow) -> Result<(), String> {
    let (angle, _) = first_tier(ui)?;
    let typed = format!("{:.3}", angle + 0.25);
    let wanted: f64 = typed
        .parse()
        .map_err(|_| format!("{typed:?} does not parse"))?;
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>()
        .invoke_inline_set_angle(0, typed.as_str().into());
    if wait_until(Duration::from_secs(5), || {
        first_tier(ui).is_ok_and(|(now, _)| (now - wanted).abs() < 1e-6)
    }) {
        Ok(())
    } else {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        Err(format!(
            "tier 0 does not show the typed angle {typed} ({:?}, {toast})",
            first_tier(ui)
        ))
    }
}

/// The tier count must reach three new tiers before its wait expires and stay there after settling.
fn exactly_three_added(
    before: usize,
    remaining_wait: Duration,
    count: impl Fn() -> usize,
) -> Result<(), String> {
    if !wait_until(Duration::from_secs(5), || count() > before) {
        return Err(format!("no tier was added (still {before})"));
    }
    if !wait_until(remaining_wait, || count() >= before + 3) {
        return Err(format!(
            "the third new tier did not arrive within {remaining_wait:?} (tier count {before} -> {})",
            count(),
        ));
    }
    pump(200);
    let after = count();
    if after == before + 3 {
        Ok(())
    } else {
        Err(format!(
            "{} of 3 tiers were added (tier count {before} -> {after})",
            after.saturating_sub(before)
        ))
    }
}

pub(super) fn check_missing_third_tier(ctx: &mut Ctx<'_>) {
    let result = exactly_three_added(10, Duration::from_millis(10), || 12);
    ctx.expect(
        result.as_ref().is_err_and(|why| {
            why.contains("the third new tier did not arrive") && why.contains("10 -> 12")
        }),
        "tier-series-timeout",
        format!("the two-tier series gave {result:?}"),
    );
}

/// Generates three more tiers from tier 0's indices: exactly 3 of 3 tiers are added. A failure names the invoked arguments and the before/after tier count.
fn generate_step_series(ui: &MainWindow) -> Result<(), String> {
    let (angle, indices) = first_tier(ui)?;
    let mark = harness_support::message_mark();
    let before = tier_count(ui);
    ui.global::<EditorModel>().invoke_generate_step_series(
        "H".into(),
        format!("{:.2}", angle + 3.0).into(),
        "1.5".into(),
        "3".into(),
        indices.as_str().into(),
        "".into(),
    );
    exactly_three_added(before, Duration::from_secs(2), || tier_count(ui)).map_err(|why| {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        format!(
            "invoke_generate_step_series(\"H\", {:.2}, \"1.5\", 3, {indices:?}): {why} ({toast})",
            angle + 3.0
        )
    })
}

/// The same with "Keep linked": exactly 3 of 3 tiers are added.
fn generate_step_series_linked(ui: &MainWindow) -> Result<(), String> {
    let (angle, indices) = first_tier(ui)?;
    let mark = harness_support::message_mark();
    let before = tier_count(ui);
    ui.global::<RelationModel>()
        .invoke_generate_step_series_linked(
            "L".into(),
            format!("{:.2}", angle + 3.0).into(),
            "1.5".into(),
            "3".into(),
            indices.as_str().into(),
            "".into(),
        );
    exactly_three_added(before, Duration::from_secs(2), || tier_count(ui)).map_err(|why| {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        format!(
            "invoke_generate_step_series_linked(\"L\", {:.2}, \"1.5\", 3, {indices:?}): {why} ({toast})",
            angle + 3.0
        )
    })
}

// `commit_preform`, `apply_symmetry` and `facet_remove` compare the state before and after with a
// distinct target (`rows_checked_state.rs`).

/// The design-details form with a new title: the design's title follows, and the solved design
/// stays solved without a new solve.
fn commit_design_title(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let solved = || editor.get_solve_state() == SolverState::Solved;
    if !solved() {
        editor.invoke_solve();
    }
    if !wait_until(Duration::from_secs(15), solved) {
        return Err(format!(
            "the design is {:?}, not solved, before the title edit",
            editor.get_solve_state()
        ));
    }
    pump(200);
    let entries = harness_support::solve_entries();
    let mark = harness_support::message_mark();
    editor.invoke_commit_design_title("Harness Title".into());
    if !wait_until(Duration::from_secs(5), || {
        editor.get_design_title().as_str() == "Harness Title"
    }) {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        return Err(format!(
            "the design title is {:?} after applying \"Harness Title\" ({toast})",
            editor.get_design_title()
        ));
    }
    // Long enough for a solve the edit had asked for to be launched.
    pump(1_000);
    if solved()
        && harness_support::solved_masts_match_design()
        && harness_support::solve_entries() == entries
    {
        Ok(())
    } else {
        Err(format!(
            "a new title touched the solve: state {:?}, masts current {}, solves {entries:?} -> {:?}",
            editor.get_solve_state(),
            harness_support::solved_masts_match_design(),
            harness_support::solve_entries()
        ))
    }
}

/// The "+ Add" facet box on tier 0 with a position no member of which the tier holds: tier 0
/// gains exactly the orbit of that position.
fn add_facet(ui: &MainWindow) -> Result<(), String> {
    let before = tier0_positions::<f64>(ui)?;
    let teeth = ui.global::<EditorModel>().get_gear_teeth().unsigned_abs();
    let gear = f64::from(teeth);
    let mut free = None;
    for position in 1..teeth {
        let orbit = orbit_of(ui, f64::from(position))?;
        let held = orbit.iter().any(|&wanted| {
            before
                .iter()
                .any(|&have| ring_distance(have, wanted, gear) < 1e-4)
        });
        if !held {
            free = Some((position, orbit));
            break;
        }
    }
    let (position, orbit) = free.ok_or("tier 0 holds a member of every orbit")?;
    let mark = harness_support::message_mark();
    let accepted = ui
        .global::<TierTableModel>()
        .invoke_add_facet(0, position.to_string().into());
    let after = || tier0_positions::<f64>(ui).unwrap_or_default();
    if accepted
        && reach("the facet is added", WORKER, || {
            facet_added(&before, &orbit, &after(), gear)
        })
        .is_ok()
    {
        Ok(())
    } else {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        Err(format!(
            "adding position {position} (accepted {accepted}): tier 0 held {before:?}, the orbit is {orbit:?}, it now holds {:?} ({toast})",
            after()
        ))
    }
}

/// The multi-select Offset box with "0.5" on two ticked crown tiers: both move by 0.5 degrees
/// and no other row changes.
fn offset_selected(ui: &MainWindow) -> Result<(), String> {
    let rows = crown_rows(ui, 2)?;
    let editor = ui.global::<EditorModel>();
    editor.invoke_clear_multi_select();
    for row in rows {
        editor.invoke_toggle_multi_select(row);
    }
    reach("two tiers are ticked", WORKER, || {
        editor.get_multi_selected_count() == 2
    })?;
    let before: Vec<(bool, String)> = editor
        .get_tiers()
        .iter()
        .map(|tier| (tier.multi_selected, tier.angle_full.to_string()))
        .collect();
    let after = || -> Vec<String> {
        editor
            .get_tiers()
            .iter()
            .map(|tier| tier.angle_full.to_string())
            .collect()
    };
    let mark = harness_support::message_mark();
    let accepted = ui
        .global::<TierTableModel>()
        .invoke_offset_selected("0.5".into());
    let answer = if accepted
        && reach("the ticked tiers are offset", WORKER, || {
            verdicts::offset_applied(&before, &after(), 0.5)
        })
        .is_ok()
    {
        Ok(())
    } else {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        Err(format!(
            "an offset of 0.5 (accepted {accepted}): {before:?} became {:?} ({toast})",
            after()
        ))
    };
    editor.invoke_clear_multi_select();
    answer
}

/// The Rotate button with one tooth: every position of tier 0 stands one tooth further.
fn rotate_tier(ui: &MainWindow) -> Result<(), String> {
    let before = tier0_positions::<f32>(ui)?;
    let gear = ui.global::<EditorModel>().get_gear_teeth().unsigned_abs();
    let mark = harness_support::message_mark();
    let accepted = ui
        .global::<TierTableModel>()
        .invoke_rotate_tier(0, "1".into(), 1);
    let after = || tier0_positions::<f32>(ui).unwrap_or_default();
    if accepted
        && reach("tier 0 is rotated", WORKER, || {
            let now = after();
            now != before && verdicts::rotation_applied(&before, &now, 1.0, gear)
        })
        .is_ok()
    {
        Ok(())
    } else {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        Err(format!(
            "rotating tier 0 by 1 tooth (accepted {accepted}): {before:?} became {:?} ({toast})",
            after()
        ))
    }
}

/// "Add to Queue" with a 1920 x 1080, 64-sample still: the queue lists one more job (nothing
/// starts it). With no export folder configured the handler first asks for one
/// (`render_export::wiring::resolve_export_dir_then`), so the row answers that dialog with a
/// folder in the working directory. The finished stone arrives from a worker thread.
fn add_still_jobs(ui: &MainWindow) -> Result<(), String> {
    let jobs = ui.global::<RenderJobsModel>();
    let before = jobs.get_rows().row_count();
    let dir = std::env::current_dir()
        .map_err(|e| format!("no working directory: {e}"))?
        .join("harness_queue_exports");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mark = harness_support::message_mark();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(dir);
    jobs.invoke_add_still_jobs(1920, 1080, 64, 0, 0, 2);
    if wait_until(Duration::from_secs(20), || {
        jobs.get_rows().row_count() > before
    }) {
        Ok(())
    } else {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        Err(format!("the queue still lists {before} job(s) ({toast})"))
    }
}

/// The pure name check behind the Table / Girdle / Culet buttons of the tier toolbar: a name
/// that a tier of the design carries is taken (any letter case), an unused name and the empty
/// name are not.
fn tier_name_taken(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_tiers();
    let named = tiers
        .iter()
        .map(|tier| tier.name.to_string())
        .find(|name| !name.trim().is_empty() && !name.contains('/'));
    let unused = "No Such Tier Name 7";
    if editor.invoke_tier_name_taken(tiers.clone(), unused.into()) {
        return Err(format!("{unused:?} was reported as taken"));
    }
    if editor.invoke_tier_name_taken(tiers.clone(), "".into()) {
        return Err("the empty name was reported as taken".to_owned());
    }
    let Some(name) = named else {
        // The template design names none of its tiers: only the negative answers can be checked.
        return Ok(());
    };
    for spelling in [name.clone(), name.to_uppercase(), name.to_lowercase()] {
        if !editor.invoke_tier_name_taken(tiers.clone(), spelling.as_str().into()) {
            return Err(format!(
                "tier name {name:?} was reported as free when asked as {spelling:?}"
            ));
        }
    }
    Ok(())
}

/// A pan drag of 40 logical pixels to the right moves the picture right of where it was, and
/// not up or down.
fn camera_pan_moves_the_stone(ui: &MainWindow) -> Result<(), String> {
    let before = harness_support::camera_pan();
    ui.global::<ViewportModel>().invoke_camera_pan(40.0, 0.0);
    pump(100);
    let after = harness_support::camera_pan();
    if panned_right(before, after) {
        Ok(())
    } else {
        Err(format!(
            "a 40 px drag to the right left the pan at {after:?} (it was {before:?})"
        ))
    }
}

/// "Copy Step" on a list of one row puts that row's text on the clipboard.
fn copy_row_of_copies_its_row(ui: &MainWindow) -> Result<(), String> {
    let rows = slint::ModelRc::new(slint::VecModel::from(vec![AngleItem {
        code: "P1".into(),
        ..AngleItem::default()
    }]));
    let _ = harness_support::take_clipboard_writes();
    ui.global::<CuttingTableModel>().invoke_copy_row_of(rows, 0);
    let mut copies = Vec::new();
    let captured = wait_until(Duration::from_secs(3), || {
        copies.extend(harness_support::take_clipboard_writes());
        !copies.is_empty()
    });
    if captured && copies.iter().any(|text| text.starts_with("Facet: P1")) {
        Ok(())
    } else {
        Err(format!(
            "copying row 0 did not copy the row it was given ({} text(s) captured)",
            copies.len()
        ))
    }
}

/// "Show in Folder" after a save opens the folder of the saved file. The button exists only once
/// something was saved, so the path is set here, to a file in the working directory.
fn reveal_last_saved_path(ui: &MainWindow) -> Result<(), String> {
    let dir = std::env::current_dir().map_err(|e| format!("no working directory: {e}"))?;
    let saved = dir.join("saved.psdd");
    let editor = ui.global::<EditorModel>();
    editor.set_last_saved_path(saved.to_string_lossy().as_ref().into());
    let _ = harness_support::take_opened();
    editor.invoke_reveal_last_saved_path();
    opened_exactly(&dir)
}

/// Open Exports Folder with a folder of the working directory opens that folder.
fn open_exports_folder(ui: &MainWindow) -> Result<(), String> {
    let dir = std::env::current_dir()
        .map_err(|e| format!("no working directory: {e}"))?
        .join("harness_exports");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let _ = harness_support::take_opened();
    ui.global::<ExportModel>()
        .invoke_open_exports_folder(dir.to_string_lossy().as_ref().into());
    opened_exactly(&dir)
}

/// Waits until a target was opened, which must be `folder` and nothing else.
fn opened_exactly(folder: &std::path::Path) -> Result<(), String> {
    let mut opened = Vec::new();
    let _arrived = wait_until(Duration::from_secs(3), || {
        opened.extend(harness_support::take_opened());
        !opened.is_empty()
    });
    if opened.len() == 1 && std::path::Path::new(&opened[0]) == folder {
        Ok(())
    } else {
        Err(format!(
            "expected {} to be opened, got {opened:?}",
            folder.display()
        ))
    }
}

const EDITOR_CHECKED: &[Row] = checked_rows!(Editor, true;
    EditorModel.inline_set_angle => inline_set_angle;
    EditorModel.generate_step_series => generate_step_series;
    RelationModel.generate_step_series_linked => generate_step_series_linked;
    EditorModel.commit_preform => commit_preform;
    EditorModel.apply_symmetry => apply_symmetry;
    EditorModel.commit_design_title => commit_design_title;
    RenderJobsModel.add_still_jobs => add_still_jobs;
    EditorModel.tier_name_taken => tier_name_taken;
    TierTableModel.add_facet => add_facet;
    TierTableModel.offset_selected => offset_selected;
    TierTableModel.rotate_tier => rotate_tier;
    EditorModel.facet_remove => facet_remove;
    CuttingTableModel.copy_row_of => copy_row_of_copies_its_row;
    EditorModel.reveal_last_saved_path => reveal_last_saved_path;
    ExportModel.open_exports_folder => open_exports_folder;
    DesignSettingsModel.gear_offset_degrees => gear_offset_degrees;
    PathsModel.grid_shape_changed => grid_shape_changed;
    PathsModel.open_gallery => paths_open_gallery;
    PathsModel.pop_out => paths_pop_out;
    PathsModel.dock => paths_dock;
    RawTextModel.open => raw_text_open;
    RawTextModel.close => raw_text_close;
    ViewportModel.camera_pan => camera_pan_moves_the_stone;
    ViewportModel.copy_metrics => copy_metrics::copy_current_metrics;
);

/// Every checked row, in run order.
pub fn rows() -> Vec<&'static Row> {
    [STARTUP_CHECKED, LIBRARY_CHECKED, EDITOR_CHECKED]
        .into_iter()
        .flatten()
        .collect()
}
