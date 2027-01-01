//! Checked rows whose effect is a stored state: the Library flags, the Preform form, the Y-offset,
//! the symmetry order and the facet removal. The Library rows are in [`library`].
//!
//! An absent error toast is not an effect. Each row reads the state
//! BEFORE, picks a target that differs from it, calls the handler and waits (bounded) for the
//! state the handler itself publishes after it committed (the Library list is rebuilt from the
//! database, the applied preform and the symmetry text are pushed from the stored design). A
//! no-op handler therefore fails its own row with the state it left.

use super::rows_checked::{first_tier, toast_error};
use crate::support::app::{pump, wait_until};
use pleochroma_cut::{
    harness_effects::judges::{saved_design::unclean_after_save, tier_edits::ring_distance},
    *,
};
use pleochroma_cut_core::expected_orbit;
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod library;

pub(super) use library::{toggle_ignored, toggle_planner_excluded};

/// How long a committed edit may take to show in the published state.
const COMMIT_WAIT: Duration = Duration::from_secs(5);

/// The text of the newest error or warning after `mark`, or "no toast", for a failure message.
fn toast_text(mark: usize) -> String {
    toast_error(mark).unwrap_or_else(|| "no toast".to_owned())
}

/// A published number text as a number.
fn number(text: &str) -> Option<f64> {
    text.trim().parse().ok()
}

/// Whether `text` reads as `target`.
fn is_number(text: &str, target: f64) -> bool {
    number(text).is_some_and(|value| (value - target).abs() < 1e-6)
}

/// A target that differs from `current`: `first`, or `second` when `current` already is `first`.
fn distinct_target(current: f64, first: f64, second: f64) -> f64 {
    if (current - first).abs() > 1e-6 {
        first
    } else {
        second
    }
}

/// Job-generation matching: the replan job the action started has landed
/// for the live design. The app publishes the design generation of each landed preview job
/// (`harness_support::preview_job_generation`); the landing count must have grown past
/// `before_landed` and the newest landing must carry the live design generation, so a frame of an
/// older job cannot stand for this replan and a reopened design whose generation restarts cannot
/// hide the new landing.
fn replan_carries_generation(before_landed: usize, name: &str) -> Result<(), String> {
    let landed = wait_until(COMMIT_WAIT, || {
        let job = harness_support::preview_job_generation();
        harness_support::preview_jobs_landed() > before_landed
            && harness_support::editor_generation() == Some(job)
    });
    if landed {
        Ok(())
    } else {
        Err(format!(
            "invoked {name}: no replan job landed for the live design (live generation {:?}, landed job generation {}, landed jobs before {before_landed})",
            harness_support::editor_generation(),
            harness_support::preview_job_generation()
        ))
    }
}

/// Saves the open design through the real native Save As and reopens it through File > Open.
/// A saved design is clean, so File > Open must not ask.
///
/// The file lies in the profile's working directory. The editor rows that call this judge
/// the design that was stored, not only the live editor model; a save or open that does not
/// land fails the row with the toast it left.
fn save_and_reopen(ui: &MainWindow, row: &str) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let dir = std::env::current_dir().map_err(|e| format!("no working directory: {e}"))?;
    let path = dir.join(format!("harness_rows_{row}.psdd"));
    let _ = std::fs::remove_file(&path);
    let wanted = path.display().to_string();
    let mark = harness_support::message_mark();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(path.clone());
    editor.invoke_save_native_as();
    let saved = wait_until(Duration::from_secs(15), || {
        std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 0)
            && editor.get_last_saved_path().as_str() == wanted
    });
    harness_support::clear_picker_answers();
    if !saved {
        return Err(format!(
            "Save As wrote no design to {wanted} (last saved {:?}, {})",
            editor.get_last_saved_path(),
            toast_text(mark)
        ));
    }
    if let Some(why) = unclean_after_save(&wanted, editor.get_is_dirty(), false) {
        return Err(why);
    }
    let opened_before = harness_support::opened_designs();
    let revision_before = harness_support::design_revision();
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(150);
    let asked = editor.get_unsaved_dialog_open();
    if let Some(why) = unclean_after_save(&wanted, false, asked) {
        editor.invoke_unsaved_dialog_cancel();
        harness_support::clear_picker_answers();
        return Err(why);
    }
    let reopened = wait_until(Duration::from_secs(10), || {
        harness_support::verdicts::open_receipt(
            &wanted,
            &opened_before,
            &harness_support::opened_designs(),
        )
        .is_ok()
            && harness_support::design_revision() != revision_before
    });
    harness_support::clear_picker_answers();
    if !reopened {
        return Err(format!(
            "File > Open did not reopen the saved design at {wanted} (opened {:?}, {})",
            harness_support::opened_designs(),
            toast_text(mark)
        ));
    }
    pump(200);
    Ok(())
}

/// "Apply Preform": first a new shape size, then a new girdle offset, each checked in the
/// stored design.
pub(super) fn commit_preform(ui: &MainWindow) -> Result<(), String> {
    commit_preform_size(ui)?;
    commit_preform_offset(ui)
}

/// The Preform form with a half width that differs from the applied one: the applied half width
/// the stored design reports becomes the new one, and the replan job of that edit lands with the
/// live generation.
///
/// The saved design is reopened and its applied half width compared,
/// so a change that only reached the live model fails.
fn commit_preform_size(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let applied = editor.get_applied_preform_half_width();
    let current = number(&applied)
        .ok_or_else(|| format!("the applied preform half width {applied:?} is not a number"))?;
    let target = distinct_target(current, 1.3, 1.4);
    let mark = harness_support::message_mark();
    let before_landed = harness_support::preview_jobs_landed();
    editor.invoke_commit_preform(
        editor.get_preform_shape_index(),
        format!("{target:.2}").into(),
        editor.get_preform_length_over_width(),
        editor.get_preform_depth(),
        slint::SharedString::default(),
    );
    if !wait_until(COMMIT_WAIT, || {
        is_number(&editor.get_applied_preform_half_width(), target)
    }) {
        return Err(format!(
            "invoked commit_preform(half width {target}): the applied one is {:?}, was {applied:?} ({})",
            editor.get_applied_preform_half_width(),
            toast_text(mark)
        ));
    }
    replan_carries_generation(
        before_landed,
        &format!("commit_preform(half width {target})"),
    )?;
    save_and_reopen(ui, "commit_preform_size")?;
    let reopened = wait_until(COMMIT_WAIT, || {
        is_number(
            &ui.global::<EditorModel>().get_applied_preform_half_width(),
            target,
        )
    });
    if reopened {
        Ok(())
    } else {
        Err(format!(
            "commit_preform(half width {target}) is not in the stored design: the reopened design's applied half width is {:?}, was {applied:?}",
            ui.global::<EditorModel>().get_applied_preform_half_width()
        ))
    }
}

/// The Y-offset box with a value that differs from the applied one: the applied offset becomes
/// the new one.
///
/// A design without a girdle width refuses a millimetre offset; that refusal is the failure of
/// this row, not a pass. The saved design is reopened and its applied
/// offset compared, so a change that only reached the live model fails.
fn commit_preform_offset(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let mark = harness_support::message_mark();
    let current_width =
        number(&editor.get_design_girdle_diameter_text()).filter(|width| *width > 0.0);
    if current_width.is_none() {
        let width = 6.0;
        let before_landed = harness_support::preview_jobs_landed();
        let answer = editor.invoke_commit_stone_width(format!("{width:.2}").into());
        if !answer.is_empty() {
            return Err(format!("commit_stone_width({width:.2}) was refused: {answer}"));
        }
        if !wait_until(COMMIT_WAIT, || {
            is_number(&editor.get_design_girdle_diameter_text(), width)
        }) {
            return Err(format!(
                "set the girdle width to {width} first: the design reads {:?} ({})",
                editor.get_design_girdle_diameter_text(),
                toast_text(mark)
            ));
        }
        replan_carries_generation(before_landed, "commit_stone_width(6.00)")?;
    }
    let applied = editor.get_applied_preform_y();
    let current = number(&applied).unwrap_or(0.0);
    let target = distinct_target(current, 0.25, 0.5);
    let mark = harness_support::message_mark();
    let before_landed = harness_support::preview_jobs_landed();
    let empty = slint::SharedString::default;
    // Answers `false`: the offset lands after the solve of the proposed preform.
    editor.invoke_commit_preform(
        -1,
        empty(),
        empty(),
        empty(),
        format!("{target:.2}").into(),
    );
    if !wait_until(COMMIT_WAIT, || {
        is_number(&editor.get_applied_preform_y(), target)
    }) {
        return Err(format!(
            "invoked commit_preform(offset {target}): the applied one is {:?}, was {applied:?} ({})",
            editor.get_applied_preform_y(),
            toast_text(mark)
        ));
    }
    replan_carries_generation(before_landed, &format!("commit_preform(offset {target})"))?;
    save_and_reopen(ui, "commit_preform_offset")?;
    let reopened = wait_until(COMMIT_WAIT, || {
        is_number(&ui.global::<EditorModel>().get_applied_preform_y(), target)
    });
    if reopened {
        Ok(())
    } else {
        Err(format!(
            "commit_preform(offset {target}) is not in the stored design: the reopened design's applied offset is {:?}, was {applied:?}",
            ui.global::<EditorModel>().get_applied_preform_y()
        ))
    }
}

/// The symmetry form with an order that differs from the current one: the design's symmetry
/// order, which the editor republishes from the stored design, becomes the new one.
///
/// The saved design is reopened and its symmetry order compared.
pub(super) fn apply_symmetry(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let current = editor.get_symmetry_order_text().trim().to_owned();
    let target = if current == "4" { "8" } else { "4" };
    let mark = harness_support::message_mark();
    if !editor.invoke_apply_symmetry(target.into(), editor.get_mirror()) {
        return Err(format!(
            "an order of {target} was refused, was {current:?} ({})",
            toast_text(mark)
        ));
    }
    if !wait_until(COMMIT_WAIT, || {
        editor.get_symmetry_order_text().trim() == target
    }) {
        return Err(format!(
            "an order of {target} left the symmetry at {:?}, was {current:?} ({})",
            editor.get_symmetry_order_text(),
            toast_text(mark)
        ));
    }
    save_and_reopen(ui, "apply_symmetry")?;
    let reopened = wait_until(COMMIT_WAIT, || {
        ui.global::<EditorModel>().get_symmetry_order_text().trim() == target
    });
    if reopened {
        Ok(())
    } else {
        Err(format!(
            "an order of {target} is not in the stored design: the reopened design's symmetry is {:?}, was {current:?}",
            ui.global::<EditorModel>().get_symmetry_order_text()
        ))
    }
}

/// Design Paths "Open Gallery": the gallery was closed and is open afterwards.
pub(super) fn paths_open_gallery(ui: &MainWindow) -> Result<(), String> {
    let paths = ui.global::<PathsModel>();
    if paths.get_gallery_open() {
        return Err("the Paths gallery was already open before the press".to_owned());
    }
    paths.invoke_open_gallery();
    if wait_until(COMMIT_WAIT, || paths.get_gallery_open()) {
        Ok(())
    } else {
        Err("Open Gallery left the Paths gallery closed".to_owned())
    }
}

/// Design Paths "Pop Out": the gallery moves into a window of its own (`popped_out`) and stays
/// open.
pub(super) fn paths_pop_out(ui: &MainWindow) -> Result<(), String> {
    let paths = ui.global::<PathsModel>();
    if paths.get_popped_out() {
        return Err("the Paths gallery was already popped out before the press".to_owned());
    }
    paths.invoke_pop_out();
    if wait_until(COMMIT_WAIT, || {
        paths.get_popped_out() && paths.get_gallery_open()
    }) {
        Ok(())
    } else {
        Err(format!(
            "Pop Out left popped_out {} and gallery_open {}",
            paths.get_popped_out(),
            paths.get_gallery_open()
        ))
    }
}

/// Design Paths "Dock": a popped-out gallery comes back into the window and stays open.
pub(super) fn paths_dock(ui: &MainWindow) -> Result<(), String> {
    let paths = ui.global::<PathsModel>();
    paths.invoke_pop_out();
    if !wait_until(COMMIT_WAIT, || paths.get_popped_out()) {
        return Err("the gallery could not be popped out to be docked again".to_owned());
    }
    paths.invoke_dock();
    if wait_until(COMMIT_WAIT, || {
        !paths.get_popped_out() && paths.get_gallery_open()
    }) {
        Ok(())
    } else {
        Err(format!(
            "Dock left popped_out {} and gallery_open {}",
            paths.get_popped_out(),
            paths.get_gallery_open()
        ))
    }
}

/// Raw Text "Open": the dialog was closed and shows the design's text afterwards.
pub(super) fn raw_text_open(ui: &MainWindow) -> Result<(), String> {
    let raw = ui.global::<RawTextModel>();
    if raw.get_is_open() {
        return Err("the Raw Text dialog was already open before the press".to_owned());
    }
    raw.invoke_open();
    if !wait_until(COMMIT_WAIT, || raw.get_is_open()) {
        return Err("Open left the Raw Text dialog closed".to_owned());
    }
    if wait_until(COMMIT_WAIT, || !raw.get_text().trim().is_empty()) {
        Ok(())
    } else {
        Err("the Raw Text dialog opened with no text of the design".to_owned())
    }
}

/// Raw Text "Close" of an unedited dialog: the dialog was open and is closed afterwards, with no
/// question.
pub(super) fn raw_text_close(ui: &MainWindow) -> Result<(), String> {
    raw_text_open(ui)?;
    let raw = ui.global::<RawTextModel>();
    raw.invoke_close();
    if wait_until(COMMIT_WAIT, || !raw.get_is_open()) {
        Ok(())
    } else {
        Err("Close left the unedited Raw Text dialog open".to_owned())
    }
}

/// The index positions of a tier's `indices_full` text.
fn index_tokens(indices: &str) -> Vec<String> {
    indices
        .replace(',', " ")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Every tier's angle text and index positions.
fn facet_snapshot(ui: &MainWindow) -> Vec<(String, Vec<String>)> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .map(|tier| {
            (
                tier.angle_full.to_string(),
                index_tokens(&tier.indices_full),
            )
        })
        .collect()
}

/// How many facets the snapshot lists.
fn facet_total(snapshot: &[(String, Vec<String>)]) -> usize {
    snapshot.iter().map(|(_, tokens)| tokens.len()).sum()
}

/// The index positions the symmetry of the open design gives the facet at `position`.
pub(super) fn orbit_of(ui: &MainWindow, position: f64) -> Result<Vec<f64>, String> {
    let editor = ui.global::<EditorModel>();
    let order: u32 = editor
        .get_symmetry_order_text()
        .trim()
        .parse()
        .map_err(|_| {
            format!(
                "symmetry order {:?} is not a number",
                editor.get_symmetry_order_text()
            )
        })?;
    let gear = editor.get_gear_teeth().unsigned_abs();
    Ok(expected_orbit(position, order, editor.get_mirror(), gear))
}

/// Removes the first index-wheel member of tier 0 through the per-facet Remove. In a complete
/// attached orbit every member of that position's orbit leaves the tier with it; in an
/// incomplete orbit only that position leaves. The tier table matches the orbit rule, and a
/// detached fixture is refused because its rule depends on which occurrence is detached.
///
/// The saved design is reopened and its tier table compared with the live one, so a removal
/// that was not stored fails the row.
pub(super) fn facet_remove(ui: &MainWindow) -> Result<(), String> {
    first_tier(ui)?;
    let editor = ui.global::<EditorModel>();
    let detached = editor
        .get_tiers()
        .row_data(0)
        .is_some_and(|tier| tier.is_detached);
    if detached {
        return Err("the fixture tier holds detached occurrences".to_owned());
    }
    let before = facet_snapshot(ui);
    let (angle, tokens) = before.first().cloned().ok_or("the editor lists no tier")?;
    let first = tokens
        .first()
        .cloned()
        .ok_or_else(|| format!("tier 0 ({angle}) holds no position"))?;
    let position: f32 = first
        .parse()
        .map_err(|_| format!("tier 0 position {first:?} does not parse"))?;
    let gear_f = f64::from(editor.get_gear_teeth().unsigned_abs());
    let orbit = orbit_of(ui, f64::from(position))?;
    let parsed: Vec<f64> = tokens
        .iter()
        .map(|token| {
            token
                .parse::<f64>()
                .map_err(|_| format!("tier 0 position {token:?} does not parse"))
        })
        .collect::<Result<_, _>>()?;
    let complete = orbit.iter().all(|wanted| {
        parsed
            .iter()
            .any(|&v| ring_distance(v, *wanted, gear_f) < 1e-4)
    });
    let target_orbit = if complete {
        orbit
    } else {
        vec![f64::from(position)]
    };
    let expected_tokens: Vec<String> = tokens
        .iter()
        .zip(&parsed)
        .filter(|(_, value)| {
            !target_orbit
                .iter()
                .any(|removed| ring_distance(**value, *removed, gear_f) < 1e-4)
        })
        .map(|(token, _)| token.clone())
        .collect();
    let removed_count = tokens.len() - expected_tokens.len();
    let mark = harness_support::message_mark();
    editor.invoke_facet_remove(0, position);
    let total = facet_total(&before);
    let removed = wait_until(COMMIT_WAIT, || {
        facet_total(&facet_snapshot(ui)) + removed_count == total
    });
    let toast = toast_text(mark);
    if !removed {
        return Err(format!(
            "removing position {position} of tier 0 left {} of {total} facet(s), expected {} removed ({toast})",
            facet_total(&facet_snapshot(ui)),
            removed_count
        ));
    }
    let after = facet_snapshot(ui);
    let mut expected_after = before;
    let first_tier = expected_after
        .first_mut()
        .ok_or("the editor lists no tier")?;
    first_tier.1 = expected_tokens;
    if after != expected_after {
        return Err(format!(
            "removing {first} of tier 0 left {after:?}, not {expected_after:?}"
        ));
    }
    save_and_reopen(ui, "facet_remove")?;
    if wait_until(COMMIT_WAIT, || facet_snapshot(ui) == after) {
        Ok(())
    } else {
        Err(format!(
            "removing {first} of tier 0 is not in the stored design: the reopened design lists {:?}, the live one {after:?}",
            facet_snapshot(ui)
        ))
    }
}

/// The design settings' gear-offset callback turns an index offset and a tooth count into the
/// real angle in degrees, and refuses non-numeric text.
pub(super) fn gear_offset_degrees(ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<DesignSettingsModel>();
    let degrees = model.invoke_gear_offset_degrees("3".into(), "96".into());
    if degrees.as_str() != "11.25" {
        return Err(format!(
            "a 3-tooth offset on a 96-tooth gear read {degrees:?}, not \"11.25\""
        ));
    }
    let invalid = model.invoke_gear_offset_degrees("x".into(), "96".into());
    if invalid.is_empty() {
        Ok(())
    } else {
        Err(format!("a non-numeric offset read {invalid:?}, not empty"))
    }
}

/// The Design Paths gallery's column count callback rebuilds the grid for the new count.
pub(super) fn grid_shape_changed(ui: &MainWindow) -> Result<(), String> {
    let paths = ui.global::<PathsModel>();
    let target = if paths.get_grid_cols() == 2 { 3 } else { 2 };
    paths.invoke_grid_shape_changed(target);
    if wait_until(COMMIT_WAIT, || paths.get_grid_cols() == target) {
        Ok(())
    } else {
        Err(format!(
            "grid_shape_changed({target}) left grid_cols {}",
            paths.get_grid_cols()
        ))
    }
}
