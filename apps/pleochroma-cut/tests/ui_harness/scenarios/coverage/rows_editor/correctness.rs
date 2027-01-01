//! Behavioral rows for pending editor edits and rejected form submissions.

use super::super::{
    common::require,
    table::{Invoke, Row, Setup},
};
use crate::support::{
    app::{pump, wait_until},
    query::WindowView,
};
use pleochroma_cut::*;
use slint::{ComponentHandle, LogicalSize, Model, SharedString};
use std::time::Duration;

mod detach;
mod preform;
mod removal;
mod results;

use detach::detach_applies_a_waiting_nudge_first;
use removal::cascade_confirms_the_original_selection;
use results::{
    a_solve_brings_the_millimeters_back_without_a_frame, clear_empties_the_group,
    clearing_the_group_tells_the_optimize_tab, ctrl_and_shift_click_show_the_same_group,
};

fn pending_effect_blocks_open(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    require(
        !editor.get_is_dirty(),
        "the loaded fixture must start clean",
    )?;
    require(
        wait_until(Duration::from_secs(10), || {
            ui.global::<ViewportModel>().get_shows_editor_design()
        }),
        "the editor did not claim the viewport",
    )?;
    let settings = ui.global::<SettingsModel>();
    settings.set_girdle_frosted(!settings.get_girdle_frosted());
    settings.invoke_stone_effects_edited();
    editor.invoke_open_native();
    require(
        editor.get_unsaved_dialog_open(),
        "Open passed a pending stone-effects edit",
    )?;
    require(
        editor.get_is_dirty() && editor.get_can_undo(),
        "the drained edit must be undoable",
    )?;
    require(
        !editor.get_live_effect_edit_pending(),
        "Open did not settle the effect request",
    )?;
    editor.invoke_unsaved_dialog_cancel();
    editor.invoke_undo();
    require(
        !editor.get_is_dirty(),
        "undo did not return to the clean design",
    )
}

fn blocked_effect_retry_keeps_its_inputs(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let axis = ui.global::<CrystalAxisModel>();
    let settings = ui.global::<SettingsModel>();
    require(
        !editor.get_is_dirty(),
        "the loaded fixture must start clean",
    )?;
    require(
        wait_until(Duration::from_secs(10), || {
            viewport.get_shows_editor_design()
        }),
        "the editor did not claim the viewport",
    )?;
    let before = settings.get_girdle_frosted();
    axis.set_dragging(true);
    settings.set_girdle_frosted(!before);
    settings.invoke_stone_effects_edited();
    pump(400);
    require(
        !editor.get_is_dirty() && editor.get_live_effect_edit_pending(),
        "the blocked debounce did not retain the original request",
    )?;
    viewport.set_shows_editor_design(false);
    settings.set_girdle_frosted(before);
    settings.invoke_stone_effects_edited();
    viewport.set_shows_editor_design(true);
    axis.set_dragging(false);
    editor.invoke_snapshot_design();
    require(
        editor.get_is_dirty() && settings.get_girdle_frosted() != before,
        "the effects commit sampled the replacement controls",
    )?;
    settings.set_girdle_frosted(before);
    settings.invoke_stone_effects_edited();
    require(
        wait_until(Duration::from_secs(4), || {
            !editor.get_live_effect_edit_pending()
        }),
        "the new effects request did not settle",
    )?;
    editor.invoke_undo();
    require(
        settings.get_girdle_frosted() != before,
        "the newer request was lost or applied twice",
    )?;
    editor.invoke_undo();
    require(
        !editor.get_is_dirty(),
        "the old retry duplicated the first request",
    )
}

/// Picks the Material list's row called `name`, as the list does.
fn pick_material(ui: &MainWindow, name: &str) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let row = editor
        .get_material_combo_options()
        .iter()
        .position(|option| option.as_str() == name)
        .and_then(|row| i32::try_from(row).ok())
        .ok_or_else(|| format!("the Material list has no {name}"))?;
    editor.invoke_material_picked(row);
    Ok(())
}

/// Waits for the fixture to claim the viewport, picks Labradorite and lets it settle.
fn start_from_labradorite(ui: &MainWindow) -> Result<(), String> {
    require(
        wait_until(Duration::from_secs(10), || {
            ui.global::<ViewportModel>().get_shows_editor_design()
        }),
        "the editor did not claim the viewport",
    )?;
    pick_material(ui, "Labradorite")?;
    pump(600);
    require(
        ui.global::<RenderEffectsModel>().get_structure_on(),
        "the labradorite has no schiller",
    )
}

/// A Stone tab change still waiting when another material is picked lands first: the new
/// material keeps its own look and Undo takes the two changes back in order.
fn a_waiting_stone_change_does_not_follow_the_old_material(
    ui: &MainWindow,
) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let settings = ui.global::<SettingsModel>();
    let effects = ui.global::<RenderEffectsModel>();
    start_from_labradorite(ui)?;
    let frosted = !settings.get_girdle_frosted();
    settings.set_girdle_frosted(frosted);
    settings.invoke_stone_effects_edited();
    pick_material(ui, "Sapphire")?;
    pump(600);
    require(
        !effects.get_structure_on(),
        "the schiller of the labradorite is back",
    )?;
    require(
        settings.get_girdle_frosted() == frosted,
        "the waiting frosting was lost",
    )?;
    editor.invoke_undo();
    require(
        effects.get_structure_on() && settings.get_girdle_frosted() == frosted,
        "the first undo did not take back the pick alone",
    )?;
    editor.invoke_undo();
    require(
        settings.get_girdle_frosted() != frosted,
        "the second undo did not take back the frosting",
    )
}

/// While a waiting change cannot land, the banner refuses with a reason and keeps its offer.
fn a_refused_banner_keeps_its_offer(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let axis = ui.global::<CrystalAxisModel>();
    let settings = ui.global::<SettingsModel>();
    start_from_labradorite(ui)?;
    editor.set_material_suggestion_name("Sapphire".into());
    editor.set_material_suggestion_text("Set material to Sapphire?".into());
    axis.set_dragging(true);
    settings.set_girdle_frosted(!settings.get_girdle_frosted());
    settings.invoke_stone_effects_edited();
    let mark = harness_support::message_mark();
    editor.invoke_material_suggestion_accept("Sapphire".into());
    let said = harness_support::messages_since(mark)
        .iter()
        .any(|message| message.text.contains("Finish the active design edit"));
    let kept = editor.get_material_suggestion_name().as_str() == "Sapphire";
    axis.set_dragging(false);
    pump(600);
    require(said, "the refused accept gave no reason")?;
    require(kept, "the refused accept dropped the offer")
}

fn angle_rows(ui: &MainWindow) -> Result<[(i32, EditorTierItem, f64); 2], String> {
    let tiers = ui.global::<EditorModel>().get_tiers();
    let mut candidates = tiers.iter().filter_map(|tier| {
        let angle = tier.angle_full.parse::<f64>().ok()?.abs();
        (tier.relation_text.is_empty() && (1.0..89.0).contains(&angle))
            .then_some((tier.index, tier, angle))
    });
    let a = candidates
        .next()
        .ok_or("the fixture needs an editable tier")?;
    let b = candidates
        .next()
        .ok_or("the fixture needs a second editable tier")?;
    Ok([a, b])
}

fn two_targets_in_one_tick(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let rows = angle_rows(ui)?;
    for (row, _, _) in &rows {
        editor.invoke_nudge_angle(*row, 0.125);
    }
    editor.invoke_snapshot_design();
    for (row, _, before) in &rows {
        let live = editor
            .get_tiers()
            .row_data(usize::try_from(*row).map_err(|e| e.to_string())?)
            .ok_or("nudged tier disappeared")?;
        let after = live
            .angle_full
            .parse::<f64>()
            .map_err(|e| e.to_string())?
            .abs();
        require(
            after.to_bits() == (before + 0.125).to_bits(),
            "queued nudge did not land exactly once",
        )?;
    }
    Ok(())
}

/// Mirror pressed right after a wheel nudge: both changes land, as two undo steps in that order.
fn mirror_lands_after_a_waiting_nudge(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let [(row, item, before), _] = angle_rows(ui)?;
    let at = usize::try_from(row).map_err(|e| e.to_string())?;
    let live = || -> Result<(u64, SharedString), String> {
        let tier = editor
            .get_tiers()
            .row_data(at)
            .ok_or("the nudged tier disappeared")?;
        let angle = tier
            .angle_full
            .parse::<f64>()
            .map_err(|e| e.to_string())?;
        Ok((angle.abs().to_bits(), tier.indices_full))
    };
    // A set that is not its own mirror image on any gear.
    editor.set_selected_tier_index(row);
    editor.invoke_selected_tier_changed(row);
    editor.invoke_save_tier(
        row,
        item.angle_full,
        0,
        SharedString::default(),
        item.name,
        "1, 2".into(),
    );
    let (angle, indices) = live()?;
    require(angle == before.to_bits(), "the save moved the angle")?;
    let mark = harness_support::message_mark();
    editor.invoke_nudge_angle(row, 0.125);
    editor.invoke_tier_mirror_indices(row);
    let nudged = (before + 0.125).to_bits();
    let (after, mirrored) = live()?;
    require(after == nudged, "the waiting nudge did not land")?;
    require(mirrored != indices, "the mirror did not land")?;
    require(
        !harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.contains("older design revision")),
        "the nudge was dropped as old",
    )?;
    editor.invoke_undo();
    require(
        live()? == (nudged, indices.clone()),
        "the first undo did not take back the mirror alone",
    )?;
    editor.invoke_undo();
    require(
        live()? == (before.to_bits(), indices),
        "the second undo did not take back the nudge",
    )
}

fn stale_tier_revision_cannot_commit(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let [(row, item, _), _] = angle_rows(ui)?;
    let identity = editor
        .get_tier_form_identities()
        .row_data(usize::try_from(row).map_err(|e| e.to_string())?)
        .ok_or("missing tier identity")?;
    let revision = editor.get_tier_form_revision();
    editor.invoke_nudge_angle(row, 0.125);
    editor.invoke_snapshot_design();
    editor.set_tier_form_commit_identity(identity);
    editor.set_tier_form_commit_revision(revision);
    editor.invoke_save_tier(
        row,
        item.angle_full,
        0,
        SharedString::default(),
        "Conflicting Draft".into(),
        item.indices_full,
    );
    editor.set_tier_form_commit_identity(SharedString::default());
    editor.set_tier_form_commit_revision(SharedString::default());
    let after = editor
        .get_tiers()
        .row_data(usize::try_from(row).map_err(|e| e.to_string())?)
        .ok_or("draft tier disappeared")?;
    require(
        !editor.get_tier_form_error().is_empty(),
        "a stale tier form commit did not report conflict",
    )?;
    require(
        after.name == item.name,
        "a stale tier draft changed the saved tier",
    )
}

fn preserve_existing_facet_finish(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let [(row, _, _), _] = angle_rows(ui)?;
    editor.set_selected_tier_index(row);
    editor.invoke_selected_tier_changed(row);
    let chip = editor
        .get_selected_tier_chips()
        .row_data(0)
        .ok_or("the fixture tier needs a facet")?;
    let finish = ui.global::<SurfaceModel>();
    finish.invoke_facet_picked(row, 0);
    finish.invoke_facet_option_chosen(row, chip.position, 5);
    require(
        finish.get_facet_option() == 5,
        "setting the facet override did not take effect",
    )?;
    for invalid in [-1, 999] {
        finish.invoke_facet_option_chosen(row, chip.position, invalid);
        finish.invoke_facet_picked(row, 0);
        require(
            finish.get_facet_option() == 5,
            "an invalid option removed the valid override",
        )?;
    }
    finish.invoke_facet_option_chosen(row, chip.position, 0);
    require(
        finish.get_facet_option() == 0,
        "Follow Tier did not clear the override",
    )
}

fn invalid_preform_does_not_apply(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let revision = editor.get_tier_form_revision();
    let prior = editor.get_applied_preform_depth();
    editor.set_preform_depth("0.5".into());
    editor.set_preform_edit_pending(true);
    let applied =
        editor.invoke_commit_preform(0, "1.25".into(), "1".into(), "0.5".into(), "1/0".into());
    require(
        !applied && editor.get_preform_edit_pending(),
        "invalid Y-offset consumed the draft",
    )?;
    require(
        editor.get_preform_depth().as_str() == "0.5",
        "invalid Y-offset erased the depth draft",
    )?;
    require(
        editor.get_tier_form_revision() == revision && editor.get_applied_preform_depth() == prior,
        "an invalid preform draft partially changed the design",
    )
}

fn proposed_preform_calibrates_y_and_undoes_as_one_step(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    invalid_preform_does_not_apply(ui)?;
    editor.set_preform_edit_pending(false);
    set_width(ui, "6")?;
    editor.invoke_solve();
    require(
        wait_until(Duration::from_secs(12), || {
            editor.get_solve_state() == SolverState::Solved
                && !editor.get_applied_preform_y().is_empty()
        }),
        "the fixture preform did not establish its original Y scale",
    )?;
    let original_depth = editor.get_applied_preform_depth();
    let original_shape = editor.get_applied_preform_shape();
    let original_y = editor
        .get_applied_preform_y()
        .parse::<f64>()
        .map_err(|error| error.to_string())?;
    let tiers = editor.get_tiers().row_count();
    editor.set_preform_edit_pending(true);
    editor.set_preform_shape_index(0);
    editor.set_preform_half_width("1.7".into());
    editor.set_preform_length_over_width("1.03".into());
    editor.set_preform_depth("1.18".into());
    editor.set_preform_y_offset_mm("0.123".into());
    editor.set_preform_y_typed(true);
    require(
        !editor.invoke_commit_preform(
            0,
            "1.7".into(),
            "1.03".into(),
            "1.18".into(),
            "0.123".into(),
        ),
        "the proposed solve did not wait for calibration",
    )?;
    require(
        wait_until(Duration::from_secs(12), || {
            !editor.get_preform_edit_pending()
                && editor.get_applied_preform_depth().as_str() == "1.18"
        }),
        "the calibrated proposal did not land",
    )?;
    require(
        editor.get_tiers().row_count() == tiers,
        "preform calibration changed the tier count",
    )?;
    verify_preform_y_after_solve(ui, 0.123)?;
    editor.invoke_undo();
    require(
        editor.get_applied_preform_shape() == original_shape
            && editor.get_applied_preform_depth() == original_depth,
        "one Undo did not restore the old preform",
    )?;
    verify_preform_y_after_solve(ui, original_y)?;
    preform::the_draft_keeps_only_what_was_typed(ui)
}

fn verify_preform_y_after_solve(ui: &MainWindow, expected: f64) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    editor.set_applied_preform_y(SharedString::default());
    editor.invoke_solve();
    require(
        wait_until(Duration::from_secs(12), || {
            editor.get_solve_state() == SolverState::Solved
                && !editor.get_applied_preform_y().is_empty()
        }),
        "a refresh never published the solved Y-offset",
    )?;
    let actual = editor
        .get_applied_preform_y()
        .parse::<f64>()
        .map_err(|error| error.to_string())?;
    require(
        (actual - expected).abs() <= f64::EPSILON,
        "the refreshed shape uses a different Y-offset",
    )
}

fn meet_unit_waits_for_a_fresh_value(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    ui.global::<ParametersModel>().invoke_show_panel(0);
    editor.set_inspector_tab(0);
    editor.set_inspector_collapsed(false);
    editor.set_inspector_height(2400.0);
    ui.window().set_size(LogicalSize::new(1366.0, 3200.0));
    pump(300);
    let [(row, item, _), _] = angle_rows(ui)?;
    set_width(ui, "6")?;
    editor.set_selected_tier_index(row);
    editor.invoke_selected_tier_changed(row);
    editor.invoke_save_tier(
        row,
        item.angle_full,
        4,
        "0.15".into(),
        item.name,
        item.indices_full,
    );
    require(
        wait_until(Duration::from_secs(10), || {
            let view = WindowView::of("MainWindow", ui);
            view.has("Girdle Thickness (mm)") && view.has("Value in Millimeters")
        }),
        "Girdle controls did not name the active millimeter unit",
    )?;
    let view = WindowView::of("MainWindow", ui);
    let revision = editor.get_tier_form_revision();
    let percent = view
        .by_label("Percent of Girdle Width")
        .into_iter()
        .find(|element| {
            element.accessible_role() == Some(uiprobe::AccessibleRole::RadioButton)
                && element.accessible_enabled() != Some(false)
        })
        .ok_or("the enabled percent unit radio button was not reachable")?;
    percent.invoke_accessible_default_action();
    require(
        wait_until(Duration::from_secs(5), || {
            let view = WindowView::of("MainWindow", ui);
            view.has("Girdle Thickness (%)") && view.has("Table Width (%)")
        }),
        "the Girdle and Table controls did not name the percent unit",
    )?;
    let view = WindowView::of("MainWindow", ui);
    let value = view
        .by_label("Value in Percent of Girdle Width")
        .into_iter()
        .find_map(|field| field.accessible_value())
        .ok_or("percent value input was not accessible")?;
    require(
        value.is_empty(),
        "the old millimeter value was reinterpreted as a percent",
    )?;
    require(
        editor.get_tier_form_revision() == revision,
        "switching units changed the saved tier",
    )
}

/// Applies a girdle width; the sentence of a refusal is the failure.
fn set_width(ui: &MainWindow, text: &str) -> Result<(), String> {
    let answer = ui
        .global::<EditorModel>()
        .invoke_commit_stone_width(text.into());
    require(
        answer.is_empty(),
        &format!("the width {text} was refused: {answer}"),
    )
}

/// The two yield callbacks refuse with their sentence and change nothing; one good value is one
/// undo step, and Undo takes it back.
fn a_specific_gravity_is_one_undoable_edit_of_its_own(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let revision = editor.get_tier_form_revision();
    let gravity_at_start = editor.get_design_specific_gravity_text();
    let width = editor.get_design_girdle_diameter_text();
    let answer = editor.invoke_commit_specific_gravity("-1".into());
    require(
        answer.as_str() == "Specific gravity override must be a positive, finite number.",
        &format!("a negative gravity answered {answer:?}"),
    )?;
    let answer = editor.invoke_commit_stone_width("-1".into());
    require(
        answer.as_str() == "Girdle width must be a positive, finite number.",
        &format!("a negative width answered {answer:?}"),
    )?;
    require(
        editor.get_tier_form_revision() == revision,
        "a refused value changed the design",
    )?;
    let answer = editor.invoke_commit_specific_gravity("3.5".into());
    require(answer.is_empty(), "a good gravity was refused")?;
    require(
        editor.get_design_specific_gravity_text().as_str() == "3.5000"
            && editor.get_design_girdle_diameter_text() == width,
        "the gravity did not land alone",
    )?;
    editor.invoke_undo();
    require(
        editor.get_design_specific_gravity_text() == gravity_at_start,
        "one Undo did not take the gravity back",
    )
}

fn cheater_precision_survives_two_submissions(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let [(row, _, _), _] = angle_rows(ui)?;
    editor.set_selected_tier_index(row);
    editor.invoke_selected_tier_changed(row);
    let identity = editor
        .get_tier_form_identities()
        .row_data(usize::try_from(row).map_err(|error| error.to_string())?)
        .ok_or("missing tier identity")?;
    require(
        editor
            .invoke_commit_tier_cheater(identity.clone(), "0.123".into())
            .is_empty(),
        "valid cheater offset was refused",
    )?;
    let revision = editor.get_tier_form_revision();
    let canonical = editor.invoke_saved_tier_annotation(identity.clone(), true, revision.clone());
    require(
        canonical.as_str() == "0.123",
        "cheater offset was rounded on refresh",
    )?;
    require(
        editor
            .invoke_commit_tier_cheater(identity, canonical)
            .is_empty(),
        "unchanged cheater offset failed validation",
    )?;
    require(
        editor.get_tier_form_revision() == revision,
        "resubmitting canonical text spent an undo step",
    )
}

fn an_annotation_is_applied_to_the_tier_it_names(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let [(a, _, _), (b, _, _)] = angle_rows(ui)?;
    let at = |row: i32| usize::try_from(row).map_err(|error| error.to_string());
    let identity = editor
        .get_tier_form_identities()
        .row_data(at(a)?)
        .ok_or("missing tier identity")?;
    editor.set_selected_tier_index(b);
    editor.invoke_selected_tier_changed(b);
    require(
        editor
            .invoke_commit_tier_note(identity, "Named tier".into())
            .is_empty(),
        "the note of the named tier was refused",
    )?;
    let design = harness_support::editor_design().ok_or("no design is open")?;
    require(
        design.tier_note(at(a)?) == Some("Named tier") && design.tier_note(at(b)?).is_none(),
        "the note did not go to the tier it names",
    )
}

/// The first pickable ring of the armed pick mode.
fn pickable_ring(ui: &MainWindow) -> Option<(f32, f32)> {
    ui.global::<ManipulateModel>()
        .get_pick_rings()
        .iter()
        .find(|ring| ring.kind == 0)
        .map(|ring| (ring.x, ring.y))
}

/// Picks a corner for `row` through pick mode. `false` when the row offers none.
fn pick_a_corner_of(ui: &MainWindow, row: i32) -> bool {
    let editor = ui.global::<EditorModel>();
    let manipulate = ui.global::<ManipulateModel>();
    editor.set_selected_tier_index(row);
    editor.invoke_selected_tier_changed(row);
    if !wait_until(Duration::from_millis(500), || manipulate.get_pick_available()) {
        return false;
    }
    manipulate.set_pick_mode(true);
    manipulate.invoke_pick_toggled();
    let mut at = None;
    let lit = wait_until(Duration::from_secs(10), || {
        let Some((x, y)) = pickable_ring(ui) else {
            return false;
        };
        manipulate.invoke_pick_hover(x, y);
        at = Some((x, y));
        manipulate.get_pick_lit() >= 0
    });
    let Some((x, y)) = at.filter(|_| lit) else {
        manipulate.set_pick_mode(false);
        manipulate.invoke_pick_toggled();
        return false;
    };
    manipulate.invoke_pick_click(x, y);
    wait_until(Duration::from_secs(30), || editor.get_meet_pick_state() == 1)
}

/// Pin on a tier that is cut to a picked corner forgets the corner; Undo brings it back.
fn the_pin_button_replaces_a_picked_corner(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    require(
        wait_until(Duration::from_secs(10), || {
            ui.global::<ViewportModel>().get_shows_editor_design()
        }),
        "the editor did not claim the viewport",
    )?;
    let rows: Vec<i32> = editor.get_tiers().iter().map(|tier| tier.index).collect();
    let row = rows
        .into_iter()
        .find(|&row| pick_a_corner_of(ui, row))
        .ok_or("no tier of the fixture offers a corner to pick")?;
    editor.invoke_solve();
    require(
        wait_until(Duration::from_secs(12), || {
            editor.get_solve_state() == SolverState::Solved
        }),
        "the picked design did not solve",
    )?;
    let at = usize::try_from(row).map_err(|error| error.to_string())?;
    let mark = harness_support::message_mark();
    require(
        wait_until(Duration::from_secs(12), || {
            editor.invoke_pin_to_mast(row);
            editor
                .get_tiers()
                .row_data(at)
                .is_some_and(|tier| tier.constraint_kind == 2)
        }),
        "Pin did not fix the depth",
    )?;
    require(
        editor.get_meet_pick_state() == 0,
        "the pinned tier kept its picked corner",
    )?;
    require(
        harness_support::messages_since(mark).iter().any(|message| {
            message.text.starts_with("Pinned ") && message.text.ends_with("(was: picked corner)")
        }),
        "Pin did not say what it replaced",
    )?;
    editor.invoke_undo();
    require(
        wait_until(Duration::from_secs(10), || editor.get_meet_pick_state() == 1),
        "Undo did not bring the picked corner back",
    )
}

pub(super) const CHECKS: &[Row] = checked_rows!(Editor, true;
    EditorModel.invoke_clear_multi_select => clear_empties_the_group;
    EditorModel.invoke_toggle_multi_select => clearing_the_group_tells_the_optimize_tab;
    EditorModel.invoke_select_tier_range => ctrl_and_shift_click_show_the_same_group;
    EditorModel.invoke_solve => a_solve_brings_the_millimeters_back_without_a_frame;
    EditorModel.invoke_pin_to_mast => the_pin_button_replaces_a_picked_corner;
    EditorModel.invoke_open_native => pending_effect_blocks_open;
    SettingsModel.invoke_stone_effects_edited => blocked_effect_retry_keeps_its_inputs;
    EditorModel.invoke_remove_tier => cascade_confirms_the_original_selection;
    EditorModel.invoke_commit_tier_note => an_annotation_is_applied_to_the_tier_it_names;
    EditorModel.invoke_nudge_angle => two_targets_in_one_tick;
    EditorModel.invoke_tier_mirror_indices => mirror_lands_after_a_waiting_nudge;
    EditorModel.invoke_toggle_detach => detach_applies_a_waiting_nudge_first;
    EditorModel.invoke_save_tier => stale_tier_revision_cannot_commit;
    EditorModel.invoke_commit_preform => proposed_preform_calibrates_y_and_undoes_as_one_step;
    EditorModel.invoke_selected_tier_changed => meet_unit_waits_for_a_fresh_value;
    EditorModel.invoke_commit_specific_gravity => a_specific_gravity_is_one_undoable_edit_of_its_own;
    EditorModel.invoke_commit_tier_cheater => cheater_precision_survives_two_submissions;
    SurfaceModel.invoke_facet_option_chosen => preserve_existing_facet_finish;
    EditorModel.invoke_material_picked => a_waiting_stone_change_does_not_follow_the_old_material;
    EditorModel.invoke_material_suggestion_accept => a_refused_banner_keeps_its_offer;
);
