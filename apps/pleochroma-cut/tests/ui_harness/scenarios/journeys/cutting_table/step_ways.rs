//! The ways from a step of the Cutting Instructions list into its tier.

use super::super::{
    super::{
        dialogs::nudge_first_tier,
        editor::{Card, show_edit_tab, solved_template, template_design},
        hdr_lighting::open_design,
        main_window::select_top_tab,
    },
    OPEN_BOUND, wait_cutting_rows,
};
use crate::support::{Ctx, app::pump, driving, library_designs, reach};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{
    AngleItem, CommandModel, EditorModel, LibraryModel, MainWindow, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_to_string},
};
use slint::{ComponentHandle, Model, ModelRc, VecModel, platform::Key};
use std::{fs, path::Path};
use uiprobe::AccessibleRole;

/// Activates the card of the step numbered `number`, which moves the cursor there. `false`
/// without such a card.
pub(super) fn activate_step(ctx: &Ctx<'_>, number: usize) -> bool {
    let prefix = format!("Step {number}:");
    let card = ctx.app.main_view().elements().into_iter().find(|e| {
        e.accessible_role() == Some(AccessibleRole::ListItem)
            && e.accessible_label()
                .is_some_and(|label| label.starts_with(&prefix))
    });
    let found = card.is_some();
    if let Some(card) = card {
        card.invoke_accessible_default_action();
    }
    pump(250);
    found
}

/// Presses the button "Open in Design" of the step panel. `false` without the button.
fn press_open_in_design(ctx: &Ctx<'_>) -> bool {
    let button = ctx
        .app
        .main_view()
        .by_label("Open in Design")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button)
            && e.accessible_enabled() != Some(false));
    let found = button.is_some();
    if let Some(button) = button {
        button.invoke_accessible_default_action();
    }
    pump(300);
    found
}

/// Waits until the open design has `steps` solved cutting rows, then presses "Open in Design"
/// on each of them: the Design place shows with the tier of that very step selected.
fn every_step_opens_its_own_tier(ctx: &mut Ctx<'_>, ui: &MainWindow, steps: usize) -> bool {
    let editor = ui.global::<EditorModel>();
    let ready = reach("the design's cutting rows exist", OPEN_BOUND, || {
        !editor.get_solve_running()
            && editor.get_tiers().row_count() == steps
            && editor.get_cutting_rows().row_count() == steps
    });
    if let Err(why) = ready {
        let viewport = ui.global::<ViewportModel>();
        return ctx.expect(
            false,
            "cutting-rows-ready",
            format!(
                "{why}; expected {steps} tiers/steps, found {}/{}, owner {}, solving {}, status {:?}",
                editor.get_tiers().row_count(),
                editor.get_cutting_rows().row_count(),
                viewport.get_view_owner(),
                editor.get_solve_running(),
                editor.get_status_text(),
            ),
        );
    }
    // Wide enough for the step panel beside the list.
    ctx.app.set_size(1800, 900);
    let rows = editor.get_cutting_rows();
    let mut tier_indices: Vec<_> = rows
        .iter()
        .filter_map(|row| usize::try_from(row.table_row).ok())
        .collect();
    tier_indices.sort_unstable();
    if !ctx.expect(
        steps > 0 && tier_indices.iter().copied().eq(0..steps),
        "each-tier-has-one-cutting-step",
        format!("the {steps} editor tiers are mapped by these step indices: {tier_indices:?}"),
    ) {
        return false;
    }
    for (at, row) in rows.iter().enumerate() {
        select_top_tab(ctx, 1);
        pump(250);
        if !ctx.expect(
            activate_step(ctx, at + 1) && press_open_in_design(ctx),
            "step-button",
            format!("step {} has no card or no button", at + 1),
        ) {
            return false;
        }
        let index = editor.get_selected_tier_index();
        let selected = usize::try_from(index)
            .ok()
            .and_then(|at| editor.get_tiers().row_data(at))
            .map(|tier| tier.code);
        ctx.expect(
            ui.get_active_tab() == 0 && index == row.table_row && selected.as_ref() == Some(&row.code),
            "tier-of-the-step",
            format!(
                "step {} targets editor index {}, selected {index} ({selected:?})",
                row.code, row.table_row,
            ),
        );
    }
    true
}

/// "Open in Design" on each step of the round brilliant, then of a design with concave tiers.
pub(super) fn open_in_design_selects_the_steps_own_tier(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let steps = ui.global::<EditorModel>().get_tiers().row_count();
    if !every_step_opens_its_own_tier(ctx, &ui, steps) {
        return;
    }
    // Keep all five flat tiers and both real concave tiers. Extra placements of the same
    // tool do not change tier navigation, but each adds work to the native solve's readouts.
    let mut concave = Design::concave_fixture();
    for tier in &mut concave.concave_tiers {
        tier.indices.truncate(1);
    }
    let path = ctx.scratch_file("concave_steps.psdd");
    if !write_design(ctx, &concave, &path) || !open_design(ctx, &ui, &path) {
        return;
    }
    every_step_opens_its_own_tier(ctx, &ui, concave.tiers.len() + concave.concave_tiers.len());
    ctx.check_health("open a step's tier");
}

/// Writes `design` as a design file at `path`.
fn write_design(ctx: &mut Ctx<'_>, design: &Design, path: &Path) -> bool {
    let written = design_to_string(design, None, &DesignExtras::default())
        .map_err(|error| error.to_string())
        .and_then(|text| fs::write(path, text).map_err(|error| error.to_string()));
    ctx.expect(
        written.is_ok(),
        "fixture-file",
        format!("the design file was not written: {written:?}"),
    )
}

/// Presses "Open in Design" on the first step of the listed library design, answers the
/// unsaved-changes question with Discard and waits for that design in the Design place.
fn open_the_listed_design(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32, title: &str) -> bool {
    let (library, editor) = (ui.global::<LibraryModel>(), ui.global::<EditorModel>());
    if ui.get_active_tab() == 1 && !select_top_tab(ctx, 0) {
        return false;
    }
    let commands = ui.global::<CommandModel>();
    let ready = || {
        library.get_selected_entry_id() == id && library.get_current_detail().id == id
            && library.get_current_angles().row_count() > 0
            && ui.get_open_dialog().is_empty()
            && commands.invoke_can("view.tab_cutting".into())
    };
    if !crate::support::app::wait_until(OPEN_BOUND, ready) {
        return ctx.expect(false, "saved-cutting-tab-ready", format!(
            "wanted row {id}, selected {}, detail {}, steps {}, dialog {:?}, question open {}, unsaved {:?}, command {:?}",
            library.get_selected_entry_id(), library.get_current_detail().id,
            library.get_current_angles().row_count(), ui.get_open_dialog(), ui.get_question_open(),
            editor.get_unsaved_dialog_message(), commands.invoke_why_not("view.tab_cutting".into()),
        ));
    }
    if !select_top_tab(ctx, 1) {
        return false;
    }
    let source = ctx.app.main_view().by_label("Saved library design");
    if !ctx.expect(
        !source.is_empty(),
        "saved-cutting-table",
        "Cutting Instructions did not show the saved library source",
    ) {
        return false;
    }
    let dirty = editor.get_is_dirty();
    if !ctx.expect(
        activate_step(ctx, 1) && press_open_in_design(ctx),
        "step-button",
        "the listed design has no card or no button",
    ) {
        return false;
    }
    if dirty {
        if !ctx.wait_for("the explicit load asks about unsaved changes", OPEN_BOUND, || {
            editor.get_unsaved_dialog_open()
        }) {
            return false;
        }
        if !answer_unsaved(ctx, ui, "Discard") {
            return false;
        }
    } else if !ctx.expect(
        !editor.get_unsaved_dialog_open(),
        "clean-step-needs-no-discard",
        "opening a saved step with no design asked to discard changes",
    ) {
        return false;
    }
    ctx.wait_for("the listed design is open in Design with its cutting rows", OPEN_BOUND, || {
        ui.get_active_tab() == 0
            && editor.get_has_design()
            && !editor.get_is_dirty()
            && !editor.get_solve_running()
            && editor.get_cutting_rows().row_count() > 0
            && editor.get_design_title().as_str() == title
            && harness_support::editor_source_entry_id() == Some(i64::from(id))
    }) && ctx.expect(
        !editor.get_unsaved_dialog_open() && editor.get_selected_tier_index() == -1,
        "saved-step-lands-without-an-assumed-tier",
        format!("tier {}, unsaved dialog {}", editor.get_selected_tier_index(), editor.get_unsaved_dialog_open()),
    )
}

fn answer_unsaved(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str) -> bool {
    let control = Control::named(label).inside_component("ConfirmActionDialog");
    let credit = match driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "cutting-unsaved-dialog", why),
    };
    let closed = ctx.wait_for("the specific unsaved question closes", OPEN_BOUND, || {
        !ui.global::<EditorModel>().get_unsaved_dialog_open() && !ui.get_question_open()
    });
    credit.judge(closed);
    closed
}

fn read_anchor_explainer(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the unanchored design shows its anchor explainer", OPEN_BOUND, || {
        !editor.get_solve_running() && editor.get_cutting_rows().row_count() == 0
            && editor.get_anchor_explainer_open() && ui.get_question_open()
    }) {
        return false;
    }
    let before = harness_support::editor_design_dump();
    let control = Control::named("Got It").inside_component("AnchorExplainer");
    let credit = match driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "unsolvable-anchor-explainer", why),
    };
    let closed = ctx.wait_for("the anchor explainer closes without editing the design", OPEN_BOUND, || {
        !ui.get_question_open() && !editor.get_anchor_explainer_open() && before.is_some()
            && harness_support::editor_design_dump() == before && editor.get_cutting_rows().row_count() == 0
    });
    credit.judge(closed);
    closed
}

/// "Open in Design" on a saved row opens that library design: with no design open, and over an
/// open design that does not solve and has unsaved changes.
pub(super) fn a_saved_step_opens_the_listed_design(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (library, editor) = (ui.global::<LibraryModel>(), ui.global::<EditorModel>());
    let (Some(first), Some(second)) = (
        library.get_diagram_list().row_data(0),
        library.get_diagram_list().row_data(1),
    ) else {
        ctx.expect(
            false,
            "library-rows",
            "the library lists fewer than two designs",
        );
        return;
    };
    // Wide enough for the step panel beside the list.
    ctx.app.set_size(1800, 900);
    if !leave_the_first_selection_view_only(ctx, &ui, first.id)
        || !open_the_listed_design(ctx, &ui, first.id, &first.title)
    {
        return;
    }

    let Some(mut unsolvable) = harness_support::editor_design() else {
        ctx.expect(false, "fixture", "no design is open");
        return;
    };
    for tier in &mut unsolvable.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let path = ctx.scratch_file("unsolvable_steps.psdd");
    if !write_design(ctx, &unsolvable, &path) || !open_design(ctx, &ui, &path)
        || !read_anchor_explainer(ctx, &ui)
    {
        return;
    }
    if !ctx.expect(
        nudge_first_tier(&ui),
        "edit-design",
        "nudging tier 0 changed nothing",
    ) {
        return;
    }
    library.invoke_select_diagram(second.id);
    if !ctx.wait_for("the second row is listed over the dirty unsolvable design", OPEN_BOUND, || {
        library.get_selected_entry_id() == second.id
            && editor.get_is_dirty()
            && !editor.get_solve_running()
            && editor.get_cutting_rows().row_count() == 0
    }) {
        return;
    }
    if !ctx.wait_for("the selected saved design remains view-only over the unsolved edit", OPEN_BOUND, || {
        ui.global::<ViewportModel>().get_view_only_reason() == 1
            && !ui.get_question_open() && editor.get_is_dirty()
    }) {
        return;
    }
    editor.set_selected_tier_index(-1);
    if !open_the_listed_design(ctx, &ui, second.id, &second.title) {
        return;
    }
    ctx.expect(
        editor.get_selected_tier_index() == -1,
        "no-tier-guessed",
        format!("tier {} is selected", editor.get_selected_tier_index()),
    );
    ctx.check_health("open a saved design from its step");
}

/// Lets the library select and show the row, while its automatic edit load refuses once.
fn leave_the_first_selection_view_only(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    const REFUSED: &str = "The design could not be opened: the worker thread could not be created (refused by the UI harness).";
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let fault = harness_support::refuse_next_thread("load-selected-read");
    library.invoke_select_diagram(id);
    if !ctx.wait_for("the library's automatic edit load answers the refusal", OPEN_BOUND, || {
        fault.reached() && library.get_selected_entry_id() == id && viewport.get_view_only_reason() == 3
    }) {
        return false;
    }
    drop(fault);
    ctx.expect(
        !editor.get_has_design() && harness_support::editor_source_entry_id().is_none()
            && viewport.get_view_only_text() == REFUSED,
        "automatic-load-refused-before-the-step-press",
        format!("design open {}, source {:?}, reason {:?}", editor.get_has_design(),
            harness_support::editor_source_entry_id(), viewport.get_view_only_text()),
    )
}

/// Down and Enter on saved rows whose printed numbers have a gap: the cursor, the copied text
/// and the message all mean the third row.
pub(super) fn a_step_is_shown_and_copied_by_its_place_in_the_list(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let (library, editor) = (ui.global::<LibraryModel>(), ui.global::<EditorModel>());
    ctx.app.set_size(1800, 900);
    select_top_tab(ctx, 1);
    let rows = [(0, "P1"), (1, "P2"), (3, "C1"), (4, "T")].map(|(order_idx, code)| AngleItem {
        order_idx,
        code: code.into(),
        facet: code.into(),
        angle: "0.00".into(),
        ..Default::default()
    });
    editor.set_has_design(false);
    library.set_current_angles(ModelRc::new(VecModel::from(Vec::from(rows))));
    pump(300);
    // The path holds component types, not element ids: inside the page, only the list's own
    // focus scope is not part of a `KitPress`.
    let in_list = || {
        let path = harness_support::focus_path(ui.window());
        path.iter().any(|name| name == "CuttingTableView")
            && !path.iter().any(|name| name == "KitPress")
    };
    for _ in 0..40 {
        if in_list() {
            break;
        }
        driving::stroke(ui.window(), Key::Tab);
    }
    if !ctx.expect(in_list(), "list-reached", "Tab did not reach the list") {
        return;
    }
    for _ in 0..3 {
        driving::stroke(ui.window(), Key::DownArrow);
    }
    pump(250);
    let _ = harness_support::take_clipboard_writes();
    driving::stroke(ui.window(), Key::Return);
    if !ctx.wait_for("the step is copied", OPEN_BOUND, || {
        ui.get_toast_message() == "Copied step 4."
    }) {
        return;
    }
    let copied = harness_support::take_clipboard_writes();
    ctx.expect(
        copied.len() == 1 && copied[0].contains("Facet: C1"),
        "third-row-copied",
        format!("the clipboard got {copied:?}"),
    );
}

/// From the last cell of a step to its tier: Tab into the list, down to the second step, Tab to
/// its button and Space, in a window where the table has no side panel.
pub(super) fn the_two_ways_in_the_window(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !wait_cutting_rows(ctx) {
        return;
    }
    ctx.app.set_size(1366, 900);
    select_top_tab(ctx, 1);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let Some(second) = editor.get_cutting_rows().row_data(1) else {
        ctx.expect(false, "second-step", "the design has one step only");
        return;
    };
    // The path holds component types, not element ids: inside the page, only the list's own
    // focus scope is not part of a `KitPress`.
    let in_list = || {
        let path = harness_support::focus_path(ui.window());
        path.iter().any(|name| name == "CuttingTableView")
            && !path.iter().any(|name| name == "KitPress")
    };
    for _ in 0..40 {
        if in_list() {
            break;
        }
        driving::stroke(ui.window(), Key::Tab);
    }
    if !ctx.expect(in_list(), "list-reached", "Tab did not reach the list") {
        return;
    }
    driving::stroke(ui.window(), Key::DownArrow);
    driving::stroke(ui.window(), Key::DownArrow);
    driving::stroke(ui.window(), Key::Tab);
    driving::stroke(ui.window(), Key::Space);
    pump(300);
    let selected = usize::try_from(editor.get_selected_tier_index())
        .ok()
        .and_then(|at| editor.get_tiers().row_data(at));
    ctx.expect(
        // Not "Cutting Instructions": the tab of the place carries that name everywhere.
        ctx.app.main_view().by_label("Cutting Instruction Steps").is_empty(),
        "design-place-shows",
        "the list of steps still shows",
    );
    ctx.expect(
        selected.as_ref().is_some_and(|tier| tier.code == second.code),
        "tier-of-the-second-step",
        format!("selected {:?}, the step is {}", selected.map(|tier| tier.code), second.code),
    );
}
