//! Scenarios: the Design place's Tiers tab -- New Design from a template, tier edits with undo and redo, Solve,
//! Edit as Text, the unsaved-changes guard and click-everything over the editor.
//!
//! The design-creation helpers (`template_design`, `try_template`, `start_template`, ...)
//! stand in `editor/setup.rs` and are shared with other scenario files. All but
//! `template_design` take the app, not the scenario context, so the click-everything engine
//! can call them from its `prepare` closure.

use super::{
    Scenario,
    design_helpers::{ANGLE_FIELD, raise_inspector, tier_row, type_into},
    existing_install,
    main_window::select_render_view,
    presses::press_and_see,
};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, SolverState,
    harness_effects::judges::{solving::SolveShown, verdicts::pavilion_angle_problem},
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod angles;
mod notice_and_text;
mod setup;

pub(super) use angles::set_pavilion_angle;
pub(super) use setup::{
    Card, duplicate_first_tier, expect_template_replacement, install_template_replacement,
    open_new_design_dialog, reach_tier_row, replace_template, request_template_on_another_gear,
    solved_template, solved_template_within, start_template, template_design, template_design_waiting_for,
    try_template,
};

/// The angle that makes the first pavilion tier cut the girdle facets away.
const STEEP_PAVILION_DEG: f64 = 85.0;

/// Cuts facets of the open design away: the first pavilion tier is set near vertical.
///
/// # Errors
///
/// The design has no pavilion tier, or the angle did not arrive.
pub(super) fn cut_facets_away(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_tiers();
    let place = (0..tiers.row_count())
        .find(|&i| {
            tiers
                .row_data(i)
                .is_some_and(|row| row.name.to_lowercase().contains("pavilion"))
        })
        .ok_or("the design has no pavilion tier")?;
    let row = i32::try_from(place).map_err(|error| error.to_string())?;
    editor.invoke_inline_set_angle(row, format!("{STEEP_PAVILION_DEG}").into());
    // The stored tiers are flat and in the order of the table's rows.
    let stored = harness_support::editor_tiers()
        .and_then(|(_, flat)| flat.get(place).map(|tier| tier.angle_deg));
    pavilion_angle_problem(stored, STEEP_PAVILION_DEG).map_or(Ok(()), Err)
}

/// Shows the Design place with the editor's design on the picture and the Tiers tab open.
pub(super) fn show_edit_tab(app: &HarnessApp) {
    select_render_view(app, 1);
}

/// Number of rows in the tier table.
pub(super) fn tier_count(ui: &MainWindow) -> usize {
    ui.global::<EditorModel>().get_tiers().row_count()
}

/// The signed angle of every tier of the live design.
pub(in crate::scenarios) fn signed_angles() -> Vec<f64> {
    harness_support::editor_tiers()
        .map_or_default(|(_, tiers)| tiers.iter().map(|tier| tier.angle_deg).collect())
}

/// The angle as the table shows it: without a sign.
///
/// Unrounded, and empty when there is no such row.
pub(super) fn tier_angle(ui: &MainWindow, index: usize) -> String {
    ui.global::<EditorModel>()
        .get_tiers()
        .row_data(index)
        .map_or_default(|row| row.angle_full.to_string())
}

/// Name, angle, indices and constraint (kind and text) of every tier row, joined: two designs
/// with the same signature have the same tier table (a name, angle and
/// indices signature missed a changed constraint).
pub(super) fn tier_signature(ui: &MainWindow) -> String {
    let tiers = ui.global::<EditorModel>().get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .map(|row| {
            format!(
                "{}|{}|{}|{}|{}",
                row.name,
                row.angle_full,
                row.indices_full,
                row.constraint_kind,
                row.constraint_text
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// What the window shows of the design: the tier table and the design's settings.
///
/// The settings are title, extra headers, footnotes, gear and symmetry, index offset, the
/// preform, the girdle width, the specific gravity and refractive index overrides and the
/// chosen material: a recovered or reopened design with the right tiers can still have lost
/// its material, its preform or its notes.
pub(super) fn shown_design(ui: &MainWindow) -> String {
    let editor = ui.global::<EditorModel>();
    let extras = [
        editor.get_design_title().to_string(),
        editor.get_design_extra_headers().to_string(),
        editor.get_design_footnotes().to_string(),
        editor.get_design_gear_index_offset().to_string(),
        editor.get_gear_teeth().to_string(),
        editor.get_gear_custom_text().to_string(),
        editor.get_symmetry_order_text().to_string(),
        editor.get_preform_shape_index().to_string(),
        editor.get_preform_half_width().to_string(),
        editor.get_preform_length_over_width().to_string(),
        editor.get_preform_depth().to_string(),
        editor.get_design_girdle_diameter_text().to_string(),
        editor.get_design_specific_gravity_text().to_string(),
        editor.get_design_ri_override_text().to_string(),
        editor.get_material_combo_index().to_string(),
    ];
    format!("{}#{}", tier_signature(ui), extras.join("|"))
}

/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// Makes the Inspector's History tab the showing one (its pill) and waits until its list holds
/// the "Start" row. The list is only filled while the tab is on screen
/// (`gui::editor::history_panel::refresh`), so every History check opens the tab first. Returns
/// whether the list got a row.
fn open_history_tab(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let history = ui.global::<HistoryModel>();
    press_and_see(
        ctx,
        Control::named("History").role(AccessibleRole::Tab),
        "history-pill",
        |ui| {
            let editor = ui.global::<EditorModel>();
            editor.set_inspector_collapsed(false);
            editor.set_inspector_tab(HISTORY_TAB);
        },
        || editor.get_inspector_tab() == HISTORY_TAB && !editor.get_inspector_collapsed(),
    );
    ctx.wait_for(
        "History lists its first row",
        Duration::from_secs(3),
        || history.get_rows().row_count() >= 1,
    )
}

/// Presses Undo and waits until `seen` holds.
pub(super) fn undo(ctx: &mut Ctx<'_>, seen: impl FnMut() -> bool) -> bool {
    press_and_see(
        ctx,
        Control::named("Undo"),
        "undo-button",
        |ui| ui.global::<EditorModel>().invoke_undo(),
        seen,
    )
}

/// Presses Redo and waits until `seen` holds.
pub(super) fn redo(ctx: &mut Ctx<'_>, seen: impl FnMut() -> bool) -> bool {
    press_and_see(
        ctx,
        Control::named("Redo"),
        "redo-button",
        |ui| ui.global::<EditorModel>().invoke_redo(),
        seen,
    )
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "template_readiness_reports_failures",
            seed: existing_install,
            run: setup::template_readiness_reports_failures,
        },
        Scenario {
            name: "new_design_from_template",
            seed: existing_install,
            run: new_design_from_template,
        },
        Scenario {
            name: "edit_tiers_undo_redo",
            seed: existing_install,
            run: edit_tiers_undo_redo,
        },
        Scenario {
            name: "tier_change_applied_on_moving_on",
            seed: existing_install,
            run: tier_change_applied_on_moving_on,
        },
        Scenario {
            name: "solve_and_verdict",
            seed: existing_install,
            run: solve_and_verdict,
        },
        Scenario {
            name: "vanished_facet_notice",
            seed: existing_install,
            run: notice_and_text::vanished_facet_notice,
        },
        Scenario {
            name: "edit_as_text_round_trip",
            seed: existing_install,
            run: notice_and_text::edit_as_text_round_trip,
        },
        Scenario {
            name: "unsaved_changes_guard",
            seed: existing_install,
            run: unsaved_changes_guard,
        },
        Scenario {
            name: "editor_click_everything",
            seed: existing_install,
            run: editor_click_everything,
        },
    ]
}

/// Opens New Design, picks the first template and creates it. Proves the editor ends up holding
/// a design with at least one tier and the dialog closes; sweeps the dialog and the result.
fn new_design_from_template(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "new-design-dialog", why);
    }
    pump(300);
    ctx.check_health("New Design dialog open");
    ctx.sweep_main_at_sizes("New Design overlay");

    template_design(ctx, Card::First);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        editor.get_has_design() && editor.get_tiers().row_count() >= 1,
        "template-tiers",
        format!(
            "has_design={}, tiers={}",
            editor.get_has_design(),
            editor.get_tiers().row_count()
        ),
    );
    ctx.expect(
        !editor.get_new_dialog_open(),
        "new-design-closed",
        "the New Design dialog is still open after Create",
    );
    // A design made from a template is unsaved until it is saved.
    ctx.expect(
        editor.get_is_dirty(),
        "new-design-dirty",
        "a design just created from a template is not marked as unsaved",
    );
    ctx.check_health("design created from a template");
    ctx.sweep_main_at_sizes("Design place with a template design");
}

/// Waits for the "Start" row's picture and checks that it was drawn for the height of its box
/// and the window's scale.
fn check_history_picture_size(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let history = ui.global::<HistoryModel>();
    ctx.wait_for("the start step's picture", Duration::from_secs(20), || {
        !history
            .invoke_thumbnail(0, history.get_thumb_version())
            .waiting
    });
    let drawn = history
        .invoke_thumbnail(0, history.get_thumb_version())
        .picture
        .size()
        .height;
    let wanted = (history.get_picture_height() * 1.5 * ui.window().scale_factor()).round();
    ctx.expect(
        (f64::from(drawn) - f64::from(wanted)).abs() < 0.5,
        "history-picture-size",
        format!("the picture is {drawn} px high, wanted {wanted}"),
    );
}

/// Adds a tier, nudges an angle, then undoes twice and redoes once, watching the History tab.
/// Proves the tier count, the angle, the undo/redo flags and the History position follow.
fn edit_tiers_undo_redo(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    open_history_tab(ctx);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let history = ui.global::<HistoryModel>();
    let tiers0 = tier_count(&ui);
    let angle0 = tier_angle(&ui, 0);
    let rows0 = history.get_rows().row_count();
    ctx.expect(
        rows0 >= 1 && history.get_current_position() == 0,
        "history-start",
        format!(
            "fresh design: {rows0} history row(s), position {}",
            history.get_current_position()
        ),
    );
    check_history_picture_size(ctx, &ui);

    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    ctx.expect(
        editor.get_can_undo(),
        "undo-enabled",
        "Undo is not available after adding a tier",
    );
    let nudge = crate::support::effects::Credit::callback("EditorModel.nudge_angle");
    editor.invoke_nudge_angle(0, 0.5);
    nudge.judge(
        ctx.wait_for("the angle changes", Duration::from_secs(5), || {
            tier_angle(&ui, 0) != angle0
        }),
    );
    ctx.wait_for("History reaches step 2", Duration::from_secs(5), || {
        history.get_current_position() == 2
    });
    ctx.expect(
        history.get_rows().row_count() >= rows0 + 2,
        "history-rows",
        format!(
            "two edits made, History has {} row(s) (started with {rows0})",
            history.get_rows().row_count()
        ),
    );
    ctx.check_health("two edits");
    ctx.sweep_main_at_sizes("History tab after two edits");

    undo(ctx, || tier_angle(&ui, 0) == angle0);
    undo(ctx, || tier_count(&ui) == tiers0);
    ctx.wait_for(
        "History is back at the start",
        Duration::from_secs(5),
        || history.get_current_position() == 0,
    );
    ctx.expect(
        editor.get_can_redo(),
        "redo-enabled",
        "Redo is not available after two undos",
    );
    redo(ctx, || tier_count(&ui) == tiers0 + 1);
    ctx.wait_for("History is at step 1", Duration::from_secs(5), || {
        history.get_current_position() == 1
    });
    ctx.check_health("undo and redo");
    ctx.sweep_main_at_sizes("History tab after undo and redo");
}

/// Types a valid new angle into a saved tier's form and moves the selection to another tier.
/// Proves the change is applied first (no "Keep Draft" notice, the angle in the table, the form on
/// the other tier) and that one Undo puts the angle back.
fn tier_change_applied_on_moving_on(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    raise_inspector(ctx.app);
    editor.set_inspector_tab(0);
    editor.set_selected_tier_index(0);
    pump(300);
    let angle0 = tier_angle(&ui, 0);
    let Ok(old) = angle0.trim().parse::<f64>() else {
        ctx.expect(
            false,
            "tier-angle-number",
            format!("tier 0's angle text {angle0:?} is not a number"),
        );
        return;
    };
    let typed = if old > 0.0 { old - 1.5 } else { old + 1.5 };
    let typed_text = format!("{typed:.2}");
    let typed_ok = type_into(ctx, ANGLE_FIELD, &typed_text);
    if !ctx.expect(
        typed_ok && tier_count(&ui) >= 2,
        "angle-typed",
        format!(
            "angle field found = {typed_ok}, tiers = {}, selected = {}, window = {:?}, \
             inspector height = {}",
            tier_count(&ui),
            editor.get_selected_tier_index(),
            ctx.app.main_view().size,
            editor.get_inspector_height()
        ),
    ) {
        return;
    }

    click_second_tier_row(ctx, &ui);
    let table_angle = tier_angle(&ui, 0);
    let applied = table_angle
        .parse::<f64>()
        .is_ok_and(|now| (now - typed).abs() < 1e-6);
    let notice_up = !ctx.app.main_view().by_label("Keep Draft").is_empty();
    let form_text = driving::field_text(ctx.app, ANGLE_FIELD).unwrap_or_default();
    let form_state = format!(
        "selected = {}, tier 0 angle in the table = {table_angle:?} (typed {typed_text:?}, was {angle0:?}), \
         tier 1 angle = {:?}, form shows {form_text:?}, notice up = {notice_up}, form error = {:?}",
        editor.get_selected_tier_index(),
        tier_angle(&ui, 1),
        editor.get_tier_form_error()
    );
    ctx.expect(
        !notice_up,
        "move-on-no-notice",
        format!("the Keep Draft notice came up: {form_state}"),
    );
    ctx.expect(
        applied,
        "move-on-applied",
        format!("the typed angle was not applied to tier 0: {form_state}"),
    );
    ctx.expect(
        // Both sides must parse: `None == None` would pass for an empty form and an empty row.
        editor.get_selected_tier_index() == 1
            && form_text.parse::<f64>().is_ok()
            && form_text.parse::<f64>().ok() == tier_angle(&ui, 1).parse::<f64>().ok(),
        "move-on-form-loaded",
        format!("the form does not show tier 1: {form_state}"),
    );
    ctx.check_health("angle applied on moving on");
    // One Undo puts the angle back.
    undo(ctx, || tier_angle(&ui, 0) == angle0);
}

/// Activates the tier table's second row, the way a row click does (a programmatic selection is
/// not the cutter's and keeps the notice), and expects the row to exist.
fn click_second_tier_row(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let row = tier_row(ctx.app, 2);
    let row_found = row.is_some();
    if let Some(row) = row {
        row.invoke_accessible_default_action();
    }
    pump(400);
    ctx.expect(
        row_found,
        "tier-row-found",
        format!(
            "no list item labelled \"Tier 2, ...\"; selected = {}",
            ui.global::<EditorModel>().get_selected_tier_index()
        ),
    );
}

/// The name of a solver state, as [`SolveShown`] takes it.
fn state_name(state: SolverState) -> &'static str {
    if state == SolverState::Solved {
        "solved"
    } else if state == SolverState::Solving {
        "solving"
    } else if state == SolverState::Stale {
        "stale"
    } else {
        "failed"
    }
}

/// Makes the design stale (auto-solve off, a small angle nudge), presses Solve and waits for the
/// result. Proves that the press starts a solve which finishes in the "solved" state with facets
/// and raises no error toast.
fn solve_and_verdict(ctx: &mut Ctx<'_>) {
    // The new design's first solve must be over: Solve does nothing while one runs.
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(0);
    pump(100);
    editor.invoke_nudge_angle(0, 0.1);
    pump(300);
    let shown = || SolveShown {
        started: harness_support::solve_entries().background,
        running: editor.get_solve_running(),
        state: state_name(editor.get_solve_state()),
    };
    if let Some(why) = shown().unsolved_problem() {
        ctx.expect(false, "unsolved-before-solve", why);
        return;
    }
    ctx.check_health("edit before Solve");

    let before = shown().started;
    press_and_see(
        ctx,
        Control::named("Solve"),
        "solve-button",
        |ui| ui.global::<EditorModel>().invoke_solve(),
        || shown().solved_since(before),
    );
    ctx.expect(
        harness_support::solved_masts_match_design(),
        "solve-masts",
        "the solved masts are not the design's after Solve",
    );
    let state = editor.get_solve_state();
    ctx.expect(
        state == SolverState::Solved,
        "solve-verdict",
        format!(
            "solve_state is {state:?} after Solve; status: {}",
            editor.get_status_text()
        ),
    );
    ctx.expect(
        editor.get_facet_count() > 0,
        "solve-facets",
        format!("facet_count is {} after Solve", editor.get_facet_count()),
    );
    ctx.check_health("Solve");
    ctx.sweep_main_at_sizes("Design place after Solve");
}

/// Makes the design dirty, then starts New Design. Proves the unsaved-changes confirm appears,
/// Cancel keeps the design untouched and Discard replaces it.
fn unsaved_changes_guard(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    pump(300);
    let edited = tier_signature(&ui);
    if !ctx.expect(
        editor.get_is_dirty(),
        "dirty-after-edit",
        "the design is not dirty after adding a tier",
    ) {
        return;
    }

    // Cancel keeps the design.
    if let Err(why) = start_template(ctx.app, Card::Last) {
        ctx.expect(false, "guard-start", why);
        return;
    }
    let asked = ctx.wait_for(
        "the unsaved-changes confirm",
        Duration::from_secs(5),
        || editor.get_unsaved_dialog_open(),
    );
    if !asked {
        return;
    }
    ctx.sweep_main_at_sizes("Unsaved changes confirm");
    press_and_see(
        ctx,
        Control::named("Cancel").inside_component("ConfirmActionDialog"),
        "guard-cancel-button",
        |ui| {
            let editor = ui.global::<EditorModel>();
            editor.invoke_unsaved_dialog_cancel();
            editor.set_unsaved_dialog_open(false);
        },
        || !editor.get_unsaved_dialog_open(),
    );
    pump(300);
    ctx.expect(
        tier_signature(&ui) == edited && editor.get_is_dirty(),
        "guard-cancel-keeps",
        "Cancel on the unsaved-changes confirm changed or cleaned the design",
    );
    ctx.check_health("guard cancelled");

    // Discard replaces it.
    editor.set_new_dialog_open(false);
    pump(100);
    if let Err(why) = start_template(ctx.app, Card::Last) {
        ctx.expect(false, "guard-start", why);
        return;
    }
    ctx.wait_for("the confirm again", Duration::from_secs(5), || {
        editor.get_unsaved_dialog_open()
    });
    press_and_see(
        ctx,
        Control::named("Discard").inside_component("ConfirmActionDialog"),
        "guard-discard-button",
        |ui| ui.global::<EditorModel>().invoke_unsaved_dialog_discard(),
        || !editor.get_unsaved_dialog_open() && !editor.get_new_dialog_open(),
    );
    pump(300);
    ctx.expect(
        tier_signature(&ui) != edited,
        "guard-discard-replaces",
        "Discard did not replace the edited design with the new template",
    );
    ctx.check_health("guard discarded");
    ctx.sweep_main_at_sizes("Design place after Discard");
}

/// The click-everything pass over the Design place holding a template design.
fn editor_click_everything(ctx: &mut Ctx<'_>) {
    ctx.smoke_main(
        "Design place with a template design",
        &mut |app: &mut HarnessApp| {
            show_edit_tab(app);
            try_template(app, Card::First)
        },
    );
    ctx.check_health("editor click-everything");
}
