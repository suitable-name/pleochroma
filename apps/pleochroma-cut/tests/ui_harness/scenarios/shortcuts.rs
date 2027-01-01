//! Scenarios: the main window's keyboard shortcuts (`global_shortcuts` in `ui/app.slint`).
//!
//! `shortcut_chords` drives every chord from a state where it applies and checks its effect;
//! `shortcut_modal_and_text_guards` (in `guards`) proves the two things a shortcut must NOT do:
//! act while a modal overlay is open, and steal plain digits from a text field.
//!
//! GAP: Ctrl+Meta variants (the same arms test `event.modifiers.meta`) are not repeated, and the
//! cutting-mode key table (`CuttingModeModel.handle_key`) is not covered here.

mod guards;
mod overlay;

use super::{
    Scenario, dialogs,
    editor::{Card, template_design},
    existing_install,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    effects::Credit,
};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, SolverState, KeyboardModel, LibraryModel, MainWindow, ParametersModel, PreferencesModel,
    ShortcutsModel, SolidPreviewModel, TrialsModel, VariantsModel, ViewportModel, harness_support,
};
use slint::{ComponentHandle, Model};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    time::Duration,
};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "shortcut_chords",
            seed: existing_install,
            run: shortcut_chords,
        },
        Scenario {
            name: "shortcut_modal_and_text_guards",
            seed: existing_install,
            run: guards::shortcut_modal_and_text_guards,
        },
        Scenario {
            name: "the_shortcut_list_is_announced_as_a_dialog_in_the_app",
            seed: existing_install,
            run: overlay::the_shortcut_list_is_announced_as_a_dialog_in_the_app,
        },
    ]
}

/// One chord and what it must do. The probe is a number read from the UI before and after; the
/// expectation compares the two.
struct Case {
    /// The chord, in `Ctx::press` syntax.
    chord: &'static str,
    /// The effect, in words, for the finding.
    effect: &'static str,
    /// The global callback this proves (recorded for the coverage gate), if any.
    record: Option<&'static str>,
    /// Brings the app to a state where the chord applies; `false`: the setup failed (already a
    /// finding) and the chord is skipped.
    setup: fn(&mut Ctx<'_>) -> bool,
    /// The number that shows the effect.
    probe: fn(&MainWindow) -> i64,
    /// Whether (before, after) shows the effect.
    expect: fn(i64, i64) -> bool,
}

const fn nothing(_: &mut Ctx<'_>) -> bool {
    true
}

fn flag(value: bool) -> i64 {
    i64::from(value)
}

fn design_hash(_: &MainWindow) -> i64 {
    let mut hasher = DefaultHasher::new();
    harness_support::editor_design_dump().hash(&mut hasher);
    // Wrap-around is fine: only equality of two hashes matters.
    hasher.finish().cast_signed()
}

fn tab_to(ctx: &Ctx<'_>, tab: i32) -> bool {
    ctx.app.ui().set_active_tab(tab);
    true
}

/// The place on screen and the side panel's state as one number: the place times ten plus 1 while
/// the panel is unfolded.
fn place_and_panel(ui: &MainWindow) -> i64 {
    i64::from(ui.get_active_tab()) * 10 + flag(ui.global::<ParametersModel>().get_open())
}

/// The place on screen and the side panel's state as one number: the place times a hundred plus
/// [`parameters_state`].
fn place_and_parameters(ui: &MainWindow) -> i64 {
    i64::from(ui.get_active_tab()) * 100 + parameters_state(ui)
}

/// Cutting Instructions with the library list folded to its rail. The tab change is
/// pumped first: changing the place may reopen a list that the window's width had folded
/// (`WindowState.sync_library_auto_collapse`), and the fold below must come after that.
fn library_folded_on_cutting_tab(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    ui.set_active_tab(1);
    pump(150);
    ui.global::<LibraryModel>().set_panel_collapsed(true);
    true
}

/// The Design place with the library list folded to its rail (same order as above).
fn library_folded_on_design_place(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    ui.set_active_tab(0);
    pump(150);
    ui.global::<LibraryModel>().set_panel_collapsed(true);
    true
}

/// The side panel folded to its rail.
fn panel_folded(ctx: &mut Ctx<'_>) -> bool {
    ctx.app.ui().global::<ParametersModel>().set_open(false);
    true
}

/// The side panel on its Lighting tab, so the Tiers tab is not the one on screen.
fn panel_on_lighting_tab(ctx: &mut Ctx<'_>) -> bool {
    ctx.app
        .ui()
        .global::<ParametersModel>()
        .invoke_show_panel(2);
    pump(150);
    true
}

/// The picture shows a library design (`ViewportModel.view_owner` 2), not the editor's.
fn picture_of_a_library_design(ctx: &Ctx<'_>) -> bool {
    let viewport = ctx.app.ui().global::<ViewportModel>();
    viewport.set_view_owner(2);
    viewport.set_shows_editor_design(false);
    true
}

/// The Tiers tab with the tier table folded to its header.
fn tier_table_folded(ctx: &mut Ctx<'_>) -> bool {
    ctx.app
        .ui()
        .global::<EditorModel>()
        .set_tier_table_collapsed(true);
    true
}

fn view_mode_to(ctx: &Ctx<'_>, mode: i32) -> bool {
    ctx.app
        .ui()
        .global::<SolidPreviewModel>()
        .set_view_mode(mode);
    true
}

fn picker_cancel(_: &mut Ctx<'_>) -> bool {
    harness_support::queue_picker_cancel();
    true
}

fn after_edit(ctx: &mut Ctx<'_>) -> bool {
    dialogs::edit_design(ctx)
}

/// An edit with the Inspector's History tab showing the Trials view: the view's rows model is
/// built only while the Trials view is shown, so the Ctrl+Shift+K probe can read the new row.
fn after_edit_in_trials_view(ctx: &mut Ctx<'_>) -> bool {
    if !after_edit(ctx) {
        return false;
    }
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(4);
    editor.set_inspector_collapsed(false);
    ui.global::<VariantsModel>().set_view(2);
    pump(300);
    true
}

/// An edit that leaves the design stale: the design's first solve ends first (an edit that
/// lands while it runs would be solved by it), auto-solve goes off so nothing solves the edit,
/// and the setup waits until the design reads stale. This turns auto-solve off for the
/// remaining cases, which do not depend on it.
fn after_edit_stale(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the design's solve ends", SOLVE_BOUND, || {
        !editor.get_solve_running()
    }) {
        return false;
    }
    editor.set_auto_solve_budget_ms(0);
    pump(100);
    if !dialogs::edit_design(ctx) {
        return false;
    }
    ctx.wait_for("the edit leaves the design stale", SOLVE_BOUND, || {
        solve_rank(&ui) != 2 && !editor.get_solve_running()
    })
}

/// An edit, then one undo: the state in which a redo applies.
fn after_edit_and_undo(ctx: &mut Ctx<'_>) -> bool {
    if !dialogs::edit_design(ctx) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let edited = harness_support::editor_design_dump();
    if !ctx.expect(edited.is_some(), "edit-design", "no design is open") {
        return false;
    }
    ui.global::<EditorModel>().invoke_undo();
    ctx.wait_for(
        "the setup undo takes effect",
        Duration::from_secs(5),
        || harness_support::editor_design_dump() != edited,
    )
}

fn open_preferences(ctx: &mut Ctx<'_>) -> bool {
    ctx.app
        .ui()
        .global::<PreferencesModel>()
        .set_dialog_open(true);
    pump(250);
    true
}

fn open_shortcuts(ctx: &mut Ctx<'_>) -> bool {
    ctx.app.ui().global::<ShortcutsModel>().set_open(true);
    pump(250);
    true
}

fn select_first_tier(ctx: &mut Ctx<'_>) -> bool {
    ctx.app
        .ui()
        .global::<EditorModel>()
        .set_selected_tier_index(0);
    true
}

/// How "solved" the design is: stale 0, solving 1, solved 2, failed 3.
fn solve_rank(ui: &MainWindow) -> i64 {
    match ui.global::<EditorModel>().get_solve_state() {
        SolverState::Stale => 0,
        SolverState::Solving => 1,
        SolverState::Solved => 2,
        SolverState::Failed => 3,
    }
}

/// The side panel's state as one number: 10 while it is unfolded plus the tab on screen (0 Tiers,
/// 1 Stone, 2 Lighting, 3 Render).
fn parameters_state(ui: &MainWindow) -> i64 {
    let params = ui.global::<ParametersModel>();
    flag(params.get_open()) * 10 + i64::from(params.get_panel_tab())
}

/// The whole table, one row per chord of `global_shortcuts`.
const CASES: &[Case] = &[
    Case {
        chord: "Ctrl+2",
        effect: "goes to Cutting Instructions (1)",
        record: None,
        setup: |ctx| tab_to(ctx, 0),
        probe: |ui| i64::from(ui.get_active_tab()),
        expect: |_, after| after == 1,
    },
    Case {
        chord: "Ctrl+3",
        effect: "goes to Files & Downloads (2)",
        record: None,
        setup: |ctx| tab_to(ctx, 0),
        probe: |ui| i64::from(ui.get_active_tab()),
        expect: |_, after| after == 2,
    },
    Case {
        chord: "Ctrl+1",
        effect: "goes back to the Design place (0)",
        record: None,
        setup: |ctx| tab_to(ctx, 2),
        probe: |ui| i64::from(ui.get_active_tab()),
        expect: |_, after| after == 0,
    },
    Case {
        chord: "Ctrl+K",
        effect: "opens the command palette",
        record: Some("CommandPaletteModel.opened"),
        setup: nothing,
        probe: |ui| flag(ui.global::<CommandPaletteModel>().get_open()),
        expect: |before, after| before == 0 && after == 1,
    },
    Case {
        chord: "Ctrl+Shift+P",
        effect: "opens the command palette",
        record: None,
        setup: nothing,
        probe: |ui| flag(ui.global::<CommandPaletteModel>().get_open()),
        expect: |before, after| before == 0 && after == 1,
    },
    Case {
        chord: "Ctrl+Shift+K",
        effect: "keeps the design as a trial (the Trials list gets a row)",
        record: Some("TrialsModel.keep_trial"),
        setup: after_edit_in_trials_view,
        probe: |ui| {
            i64::try_from(ui.global::<TrialsModel>().get_rows().row_count()).unwrap_or(i64::MAX)
        },
        expect: |before, after| after == before + 1,
    },
    Case {
        chord: "Ctrl+,",
        effect: "opens Preferences",
        record: None,
        setup: nothing,
        probe: |ui| flag(ui.global::<PreferencesModel>().get_dialog_open()),
        expect: |before, after| before == 0 && after == 1,
    },
    Case {
        chord: "F1",
        effect: "opens the Help window",
        record: Some("HelpModel.open_context_help"),
        setup: nothing,
        probe: |_| flag(harness_support::is_window_open(SecondaryWindow::Help)),
        expect: |before, after| before == 0 && after == 1,
    },
    Case {
        chord: "?",
        effect: "opens the keyboard shortcuts overlay",
        record: None,
        setup: nothing,
        probe: |ui| flag(ui.global::<ShortcutsModel>().get_open()),
        expect: |before, after| before == 0 && after == 1,
    },
    Case {
        chord: "Ctrl+E",
        effect: "folds the Design place's side panel to its rail",
        record: None,
        setup: nothing,
        probe: |ui| flag(ui.global::<ParametersModel>().get_open()),
        expect: |before, after| before == 1 && after == 0,
    },
    Case {
        chord: "Ctrl+E",
        effect: "unfolds the folded side panel",
        record: None,
        setup: panel_folded,
        probe: |ui| flag(ui.global::<ParametersModel>().get_open()),
        expect: |before, after| before == 0 && after == 1,
    },
    Case {
        chord: "Ctrl+E",
        effect: "goes from Files & Downloads (2) to the Design place (0) and leaves the panel unfolded",
        record: None,
        setup: |ctx| tab_to(ctx, 2),
        probe: place_and_panel,
        expect: |before, after| before == 21 && after == 1,
    },
    Case {
        chord: "Ctrl+E",
        effect: "goes from Cutting Instructions (1) to the Design place (0) and leaves the panel unfolded",
        record: None,
        setup: |ctx| tab_to(ctx, 1),
        probe: place_and_panel,
        expect: |before, after| before == 11 && after == 1,
    },
    Case {
        chord: "Ctrl+F",
        effect: "unfolds the library list before it focuses the search (Cutting Instructions)",
        record: None,
        setup: library_folded_on_cutting_tab,
        probe: |ui| flag(ui.global::<LibraryModel>().get_panel_collapsed()),
        expect: |before, after| before == 1 && after == 0,
    },
    Case {
        chord: "Ctrl+F",
        effect: "unfolds the library list before it focuses the search (Design place)",
        record: None,
        setup: library_folded_on_design_place,
        probe: |ui| flag(ui.global::<LibraryModel>().get_panel_collapsed()),
        expect: |before, after| before == 1 && after == 0,
    },
    Case {
        chord: "Ctrl+F",
        effect: "leaves the tier filter alone on the Design place (it is the library search)",
        record: None,
        setup: nothing,
        probe: |ui| i64::from(ui.global::<EditorModel>().get_filter_focus_pulse()),
        expect: |before, after| after == before,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "unfolds the tier table before it focuses the tier filter",
        record: None,
        setup: tier_table_folded,
        probe: |ui| flag(ui.global::<EditorModel>().get_tier_table_collapsed()),
        expect: |before, after| before == 1 && after == 0,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "leaves the folded library list alone (it is the tier filter)",
        record: None,
        setup: library_folded_on_design_place,
        probe: |ui| flag(ui.global::<LibraryModel>().get_panel_collapsed()),
        expect: |before, after| before == 1 && after == 1,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "pulses the tier filter's focus request",
        record: None,
        setup: nothing,
        probe: |ui| i64::from(ui.global::<EditorModel>().get_filter_focus_pulse()),
        expect: |before, after| after > before,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "opens the side panel's Tiers tab (from the Lighting tab)",
        record: None,
        setup: panel_on_lighting_tab,
        probe: parameters_state,
        expect: |before, after| before == 12 && after == 10,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "unfolds the folded side panel on its Tiers tab",
        record: None,
        setup: panel_folded,
        probe: parameters_state,
        expect: |before, after| before == 0 && after == 10,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "goes from Files & Downloads (2) to the Design place with the Tiers tab shown",
        record: None,
        setup: |ctx| panel_on_lighting_tab(ctx) && tab_to(ctx, 2),
        probe: place_and_parameters,
        expect: |before, after| before == 212 && after == 10,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "goes from Cutting Instructions (1) to the Design place with the Tiers tab shown",
        record: None,
        setup: |ctx| panel_on_lighting_tab(ctx) && tab_to(ctx, 1),
        probe: place_and_parameters,
        expect: |before, after| before == 112 && after == 10,
    },
    Case {
        chord: "Ctrl+Shift+F",
        effect: "pulses the tier filter's focus request from Files & Downloads",
        record: None,
        setup: |ctx| tab_to(ctx, 2),
        probe: |ui| i64::from(ui.global::<EditorModel>().get_filter_focus_pulse()),
        expect: |before, after| after > before,
    },
    Case {
        chord: "Ctrl+Alt+1",
        effect: "unfolds the side panel on its Stone tab",
        record: None,
        setup: panel_folded,
        probe: parameters_state,
        expect: |_, after| after == 11,
    },
    Case {
        chord: "Ctrl+Alt+2",
        effect: "unfolds the side panel on its Lighting tab",
        record: None,
        setup: panel_folded,
        probe: parameters_state,
        expect: |_, after| after == 12,
    },
    Case {
        chord: "Ctrl+Alt+3",
        effect: "unfolds the side panel on its Render tab",
        record: None,
        setup: panel_folded,
        probe: parameters_state,
        expect: |_, after| after == 13,
    },
    Case {
        chord: "Ctrl+Alt+2",
        effect: "goes from Files & Downloads (2) to the Design place with the Lighting tab shown",
        record: None,
        setup: |ctx| tab_to(ctx, 2),
        probe: |ui| i64::from(ui.get_active_tab()) * 100 + parameters_state(ui),
        expect: |before, after| before == 210 && after == 12,
    },
    Case {
        chord: "Ctrl+N",
        effect: "opens the New Design dialog",
        record: None,
        setup: nothing,
        probe: |ui| flag(ui.global::<EditorModel>().get_new_dialog_open()),
        expect: |before, after| before == 0 && after == 1,
    },
    Case {
        chord: "Ctrl+S",
        effect: "asks the file picker (a never-saved design: Save As)",
        record: Some("EditorModel.save_native"),
        setup: picker_cancel,
        probe: |_| i64::try_from(harness_support::pending_picker_answers()).unwrap_or(i64::MAX),
        expect: |before, after| before == 1 && after == 0,
    },
    Case {
        chord: "Ctrl+Shift+S",
        effect: "asks the file picker (Save As)",
        record: Some("EditorModel.save_native_as"),
        setup: picker_cancel,
        probe: |_| i64::try_from(harness_support::pending_picker_answers()).unwrap_or(i64::MAX),
        expect: |before, after| before == 1 && after == 0,
    },
    // Ctrl+O is not in the table: with an unsaved design it asks "discard the changes?" first
    // (`native_io::open_native`); only Discard reaches the picker, see `ctrl_o_opens_picker`.
    Case {
        chord: "Ctrl+Z",
        effect: "undoes the last edit (the design changes)",
        record: Some("EditorModel.undo"),
        setup: after_edit,
        probe: design_hash,
        expect: |before, after| after != before,
    },
    Case {
        chord: "Ctrl+Y",
        effect: "redoes the undone edit (the design changes)",
        record: Some("EditorModel.redo"),
        setup: after_edit_and_undo,
        probe: design_hash,
        expect: |before, after| after != before,
    },
    Case {
        chord: "Ctrl+Shift+Z",
        effect: "redoes the undone edit (the design changes)",
        record: None,
        setup: after_edit_and_undo,
        probe: design_hash,
        expect: |before, after| after != before,
    },
    Case {
        chord: "F5",
        effect: "solves the design (stale -> solved)",
        record: Some("EditorModel.solve"),
        setup: after_edit_stale,
        probe: solve_rank,
        expect: |before, after| before != 2 && after == 2,
    },
    Case {
        chord: "Escape",
        effect: "closes the Preferences dialog",
        record: None,
        setup: open_preferences,
        probe: |ui| flag(ui.global::<PreferencesModel>().get_dialog_open()),
        expect: |before, after| before == 1 && after == 0,
    },
    Case {
        chord: "Escape",
        effect: "closes the keyboard shortcuts overlay",
        record: None,
        setup: open_shortcuts,
        probe: |ui| flag(ui.global::<ShortcutsModel>().get_open()),
        expect: |before, after| before == 1 && after == 0,
    },
    Case {
        chord: "Escape",
        effect: "clears the tier selection",
        record: None,
        setup: select_first_tier,
        probe: |ui| i64::from(ui.global::<EditorModel>().get_selected_tier_index()),
        expect: |_, after| after == -1,
    },
    Case {
        chord: "1",
        effect: "sets the picture's view to mode 0 (Solid)",
        record: None,
        setup: |ctx| view_mode_to(ctx, 3),
        probe: |ui| i64::from(ui.global::<SolidPreviewModel>().get_view_mode()),
        expect: |_, after| after == 0,
    },
    Case {
        chord: "2",
        effect: "sets the picture's view to mode 1 (Path-Traced)",
        record: None,
        setup: |ctx| view_mode_to(ctx, 0),
        probe: |ui| i64::from(ui.global::<SolidPreviewModel>().get_view_mode()),
        expect: |_, after| after == 1,
    },
    Case {
        chord: "3",
        effect: "sets the picture's view to mode 2 (Solid + Path)",
        record: None,
        setup: |ctx| view_mode_to(ctx, 0),
        probe: |ui| i64::from(ui.global::<SolidPreviewModel>().get_view_mode()),
        expect: |_, after| after == 2,
    },
    Case {
        chord: "4",
        effect: "sets the picture's view to mode 3 (Diagram) while the editor's design is on the picture",
        record: None,
        setup: |ctx| view_mode_to(ctx, 0),
        probe: |ui| i64::from(ui.global::<SolidPreviewModel>().get_view_mode()),
        expect: |_, after| after == 3,
    },
    Case {
        chord: "4",
        effect: "leaves the view alone while a library design is on the picture (no Diagram for it)",
        record: None,
        setup: |ctx| picture_of_a_library_design(ctx) && view_mode_to(ctx, 0),
        probe: |ui| i64::from(ui.global::<SolidPreviewModel>().get_view_mode()),
        expect: |_, after| after == 0,
    },
    Case {
        chord: "5",
        effect: "sets the picture's view to mode 4 (Ray-Traced)",
        record: None,
        setup: |ctx| view_mode_to(ctx, 0),
        probe: |ui| i64::from(ui.global::<SolidPreviewModel>().get_view_mode()),
        expect: |_, after| after == 4,
    },
    Case {
        chord: "2",
        effect: "leaves the picture's view alone outside the Design place",
        record: None,
        setup: |ctx| view_mode_to(ctx, 0) && tab_to(ctx, 1),
        probe: |ui| i64::from(ui.global::<SolidPreviewModel>().get_view_mode()),
        expect: |_, after| after == 0,
    },
];

/// Brings the window to the neutral baseline every chord starts from: no overlay, the Design place
/// with the editor's design on the picture, the picture's view Solid (mode 0), the side panel
/// unfolded on its Tiers tab, the tier table and the library unfolded, no queued picker answer,
/// the Help window closed, and the keyboard back on the main scope.
fn reset(ctx: &Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_dialog_open(false);
    ui.global::<ShortcutsModel>().set_open(false);
    let editor = ui.global::<EditorModel>();
    editor.set_new_dialog_open(false);
    editor.set_selected_tier_index(-1);
    editor.set_tier_table_collapsed(false);
    editor.set_inspector_tab(0);
    editor.set_inspector_collapsed(false);
    ui.global::<VariantsModel>().set_view(0);
    ui.global::<LibraryModel>().set_panel_collapsed(false);
    ui.global::<ParametersModel>().invoke_show_panel(0);
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_owner(1);
    viewport.set_shows_editor_design(true);
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    ui.set_active_tab(0);
    pleochroma_cut::gui::help::close_help_window();
    harness_support::clear_picker_answers();
    pump(150);
    ui.global::<CommandPaletteModel>().invoke_close_palette();
    // A text field the last case left focused would keep the keys: hand them to the main scope.
    ui.global::<KeyboardModel>().invoke_call_home();
    pump(150);
}

/// Time bound for a solve, including on a slow machine.
const SOLVE_BOUND: Duration = Duration::from_secs(30);

/// How long a chord's effect may take to show: a solve gets [`SOLVE_BOUND`].
fn effect_bound(case: &Case) -> Duration {
    if case.record == Some("EditorModel.solve") {
        SOLVE_BOUND
    } else {
        Duration::from_secs(3)
    }
}

fn run_case(ctx: &mut Ctx<'_>, case: &Case) {
    reset(ctx);
    if !(case.setup)(ctx) {
        return;
    }
    pump(150);
    let ui = ctx.app.ui().clone_strong();
    let before = (case.probe)(&ui);
    let credit = case.record.map(Credit::callback);
    ctx.press(case.chord);
    let held = wait_until(effect_bound(case), || {
        (case.expect)(before, (case.probe)(&ui))
    });
    let after = (case.probe)(&ui);
    ctx.expect(
        held,
        "shortcut-effect",
        format!(
            "{} should {} (probe before {before}, after {after})",
            case.chord, case.effect
        ),
    );
    if let Some(credit) = credit {
        credit.judge(held);
    }
    ctx.check_health(&format!("shortcut {}", case.chord));
}

/// Each place chord opens the place with that name.
fn places_have_their_names(ctx: &mut Ctx<'_>) {
    reset(ctx);
    for (chord, name) in [
        ("Ctrl+2", "Cutting Instructions"),
        ("Ctrl+3", "Files & Downloads"),
        ("Ctrl+1", "Design"),
    ] {
        ctx.press(chord);
        let selected = wait_until(Duration::from_secs(3), || {
            ctx.app.main_view().by_label(name).iter().any(|element| {
                element.accessible_role() == Some(AccessibleRole::Tab)
                    && element.accessible_item_selected() == Some(true)
            })
        });
        ctx.expect(
            selected,
            "place-name",
            format!("{chord} did not select the place named {name:?}"),
        );
    }
}

/// Every chord of `global_shortcuts`, table-driven, from a template design on the Design place:
/// the place, palette, preferences, help, shortcut-overlay, side-panel, new-design, library-search
/// and tier-filter chords open or switch what they name (Ctrl+E folds the side panel, Ctrl+F is
/// the library search, Ctrl+Shift+F the tier filter, Ctrl+Alt+1-3 the Stone, Lighting and Render
/// tabs); Ctrl+S, Ctrl+Shift+S and Ctrl+O ask the file picker (answered cancel; the queue
/// drains); undo, redo and F5 change the design / solve it; Esc closes the top overlay or clears
/// the selection; the digits 1-5 set the picture's view on the Design place (4, the Diagram, only
/// while the editor's design is on the picture).
fn shortcut_chords(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    ctx.check_health("template design for the shortcuts");
    for case in CASES {
        run_case(ctx, case);
    }
    places_have_their_names(ctx);
    guards::ctrl_o_opens_picker(ctx);
    guards::the_filter_key_says_why_in_simple(ctx);
    reset(ctx);
}
