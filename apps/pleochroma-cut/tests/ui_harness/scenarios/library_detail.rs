//! Scenarios: what a click on a library row does to the picture, and saving copies of the
//! files of a design.

use std::{cell::Cell, fs, path::Path, rc::Rc, time::Duration};

use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ParametersModel, SolidPreviewModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_vault::{
    db::sqlite::Database,
    local::LOCAL_SOURCE_ID,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile},
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

use super::{
    Scenario,
    dialogs::{close_preview_offer, nudge_first_tier},
    editor::show_edit_tab,
    existing_install,
    main_window::select_top_tab,
};
use crate::support::{Ctx, app::pump, driving, library_designs, settle_solid_view};

/// How long the list and the picture of a row may take.
const LANDS: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_click_on_a_row_does_not_store_the_view_mode",
            seed: existing_install,
            run: a_click_on_a_row_does_not_store_the_view_mode,
        },
        Scenario {
            name: "back_to_the_open_design_declines_the_row_only_with_a_design",
            seed: existing_install,
            run: back_to_the_open_design_declines_the_row_only_with_a_design,
        },
        Scenario {
            name: "the_design_place_survives_a_click_on_a_library_row",
            seed: existing_install,
            run: the_design_place_survives_a_click_on_a_library_row,
        },
        Scenario {
            name: "each_of_two_files_with_one_name_is_saved",
            seed: existing_install,
            run: each_of_two_files_with_one_name_is_saved,
        },
        Scenario {
            name: "an_approved_export_finishes_after_the_selection_moved",
            seed: existing_install,
            run: an_approved_export_finishes_after_the_selection_moved,
        },
        Scenario {
            name: "a_failed_export_is_told_after_the_selection_moved",
            seed: existing_install,
            run: a_failed_export_is_told_after_the_selection_moved,
        },
    ]
}

/// Stores a design with two files called "diagram.gem".
fn seed_two_files() -> Result<(), String> {
    let path = harness_support::database_path();
    let db = Database::new(Some(&path.to_string_lossy())).map_err(|e| format!("{e:#}"))?;
    let entry = FacetingDiagramEntry {
        title: "Two Files".to_owned(),
        url: "local://two.gem".to_owned(),
        design_id: String::new(),
    };
    let file = |content: &[u8]| AttachedFile {
        name: "diagram.gem".to_owned(),
        url: String::new(),
        content: content.to_vec(),
    };
    let detail = FacetingDiagramDetail {
        attached_files: vec![file(b"one"), file(b"two")],
        ..FacetingDiagramDetail::default()
    };
    db.save_design(&entry, &detail, LOCAL_SOURCE_ID)
        .map_err(|e| format!("{e:#}"))?;
    Ok(())
}

/// Selects the row at `at` of the library list and waits for its files.
fn show_row(ctx: &mut Ctx<'_>, ui: &MainWindow, at: usize, files: usize) -> bool {
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the library is listed", LANDS, || {
        library.get_diagram_list().row_count() > at
    }) {
        return false;
    }
    let Some(row) = library.get_diagram_list().row_data(at) else {
        return ctx.expect(false, "listed-row", "the library lists no such row");
    };
    library.invoke_select_diagram(row.id);
    ctx.wait_for("the row and its files are shown", LANDS, || {
        library.get_selected_entry_id() == row.id
            && library.get_current_files().row_count() >= files
    })
}

fn each_of_two_files_with_one_name_is_saved(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("two files of one name", |_| seed_two_files()) {
        return;
    }
    // The start-up offer for preview images covers the window: no click would reach the header.
    let closed = close_preview_offer(ctx.app);
    if !ctx.expect(closed.is_ok(), "preview-offer", format!("{closed:?}")) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !show_row(ctx, &ui, 0, 2) {
        return;
    }
    select_top_tab(ctx, 2);
    pump(250);
    let targets = [ctx.scratch_file("first.gem"), ctx.scratch_file("second.gem")];
    for (at, target) in targets.iter().enumerate() {
        harness_support::clear_picker_answers();
        harness_support::queue_picker_path(target.clone());
        let mark = harness_support::message_mark();
        let button = ctx
            .app
            .main_view()
            .by_label("Save a Copy...")
            .into_iter()
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .nth(at);
        let Some(button) = button else {
            ctx.expect(false, "card-button", format!("card {at} has no button"));
            return;
        };
        button.invoke_accessible_default_action();
        // The next export is refused until this one has told how it ended; the file is there
        // before that.
        if !wait_for_message(ctx, mark, "success", |text| text.starts_with("Saved '")) {
            return;
        }
    }
    let saved = targets.map(|target| fs::read(target).unwrap_or_default());
    ctx.expect(
        saved == [b"one".to_vec(), b"two".to_vec()],
        "two-files-saved",
        format!("the copies hold {saved:?}"),
    );
}

/// Saves the first file of the first row to `target`, which exists, holds the library while the
/// approved export runs, selects the second row, runs `between` and releases the library.
/// Returns the messages raised from the approval on.
fn export_past_the_selection(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    target: &Path,
    between: impl FnOnce() -> std::io::Result<()>,
) -> Option<usize> {
    let (library, editor) = (ui.global::<LibraryModel>(), ui.global::<EditorModel>());
    let file = library.get_current_files().row_data(0)?;
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.to_path_buf());
    library.invoke_export_file(file.id);
    if !ctx.wait_for("the overwrite question opens", LANDS, || {
        editor.get_write_confirm_open()
    }) {
        return None;
    }
    let Some(hold) = harness_support::hold_design_library(Duration::from_secs(20)) else {
        ctx.expect(false, "library-hold", "the library could not be held");
        return None;
    };
    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    pump(300);
    let second = library.get_diagram_list().row_data(1)?;
    library.invoke_select_diagram(second.id);
    pump(100);
    let changed = between();
    drop(hold);
    if !ctx.expect(changed.is_ok(), "fixture", format!("{changed:?}")) {
        return None;
    }
    Some(mark)
}

/// The first message of `kind` since `mark` whose text `wanted` accepts.
fn wait_for_message(
    ctx: &mut Ctx<'_>,
    mark: usize,
    kind: &str,
    wanted: impl Fn(&str) -> bool,
) -> bool {
    ctx.wait_for("the export says how it ended", LANDS, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.kind == kind && wanted(&message.text))
    })
}

fn an_approved_export_finishes_after_the_selection_moved(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !show_row(ctx, &ui, 0, 1) {
        return;
    }
    let library = ui.global::<LibraryModel>();
    let Some(file) = library.get_current_files().row_data(0) else {
        return;
    };
    // A first copy to a new file shows the bytes of the attachment.
    let target = ctx.scratch_file("past-the-selection.asc");
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    let first = harness_support::message_mark();
    library.invoke_export_file(file.id);
    // The next export is refused until this one has told how it ended.
    if !wait_for_message(ctx, first, "success", |text| text.starts_with("Saved '")) {
        return;
    }
    let attached = fs::read(&target).unwrap_or_default();
    if !ctx.expect(
        fs::write(&target, b"an existing file").is_ok(),
        "fixture",
        "the destination could not be prepared",
    ) {
        return;
    }
    let Some(mark) = export_past_the_selection(ctx, &ui, &target, || Ok(())) else {
        return;
    };
    if !wait_for_message(ctx, mark, "success", |text| text.starts_with("Saved '")) {
        return;
    }
    ctx.expect(
        !attached.is_empty() && fs::read(&target).unwrap_or_default() == attached,
        "export-written",
        "the destination does not hold the attachment",
    );
    ctx.expect(
        !library.get_detail_status().starts_with("Saved '"),
        "status-of-the-new-design",
        format!("the new design's line says {:?}", library.get_detail_status()),
    );
}

fn a_failed_export_is_told_after_the_selection_moved(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !show_row(ctx, &ui, 0, 1) {
        return;
    }
    let target = ctx.scratch_file("gone-folder/out.asc");
    let Some(folder) = target.parent().map(Path::to_path_buf) else {
        return;
    };
    let prepared =
        fs::create_dir_all(&folder).and_then(|()| fs::write(&target, b"an existing file"));
    if !ctx.expect(prepared.is_ok(), "fixture", format!("{prepared:?}")) {
        return;
    }
    let swap = || fs::remove_dir_all(&folder).and_then(|()| fs::write(&folder, b"not a folder"));
    let Some(mark) = export_past_the_selection(ctx, &ui, &target, swap) else {
        return;
    };
    let named = folder.display().to_string();
    if !wait_for_message(ctx, mark, "error", |text| text.contains(&named)) {
        return;
    }
    let said = harness_support::messages_since(mark)
        .into_iter()
        .find(|message| message.kind == "error" && message.text.contains(&named));
    if let Some(said) = said {
        ctx.expect_message(mark, "error", &said.text);
    }
}

/// The pixels of the Solid picture.
fn pixels(ui: &MainWindow) -> Option<Vec<u8>> {
    let image = ui.global::<SolidPreviewModel>().get_image();
    image.to_rgba8().map(|buffer| buffer.as_bytes().to_vec())
}

/// Opens the row `id` in the editor and changes its first tier, so the next click is held back.
fn open_and_edit(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    let (viewport, editor) = (ui.global::<ViewportModel>(), ui.global::<EditorModel>());
    ui.global::<LibraryModel>().invoke_select_diagram(id);
    ctx.wait_for("the first row opens", LANDS, || {
        viewport.get_view_owner() == 1
            && editor.get_tiers().row_count() > 0
            && !editor.get_solve_running()
    }) && ctx.expect(
        nudge_first_tier(ui),
        "edit-design",
        "nudging a tier did not change the design",
    )
}

/// "Back to <name>" turns down a row from its click on, and only while a design is open.
fn back_to_the_open_design_declines_the_row_only_with_a_design(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for("three rows are listed", LANDS, || {
        library.get_diagram_list().row_count() > 2
    }) {
        return;
    }
    let ids: Vec<i32> = library
        .get_diagram_list()
        .iter()
        .take(3)
        .map(|row| row.id)
        .collect();
    let &[opened, second, third] = ids.as_slice() else {
        return;
    };

    // Without a design nothing is noted.
    let before = library.get_declined_detail_request();
    library.invoke_select_diagram(opened);
    ui.invoke_edit_view_entered();
    ctx.expect(
        library.get_declined_detail_request() == before,
        "no-design-declines-nothing",
        format!("declined {}", library.get_declined_detail_request()),
    );
    if !open_and_edit(ctx, &ui, opened) {
        return;
    }

    library.invoke_select_diagram(second);
    if !ctx.wait_for("the row is held back", LANDS, || {
        viewport.get_view_only_reason() == 1
    }) {
        return;
    }
    ui.invoke_edit_view_entered();
    ctx.expect(
        library.get_declined_detail_request() == library.get_detail_request(),
        "held-row-declined",
        "Back to the design did not turn down the held row's load",
    );
    if !ctx.wait_for("the editor's design keeps the picture", LANDS, || {
        library.get_detail_geometry_ready() && viewport.get_view_owner() == 1
    }) {
        return;
    }

    // The same row, clicked again, is wanted again.
    library.invoke_select_diagram(second);
    if !ctx.wait_for("the clicked row's stone takes the picture", LANDS, || {
        library.get_detail_geometry_ready() && viewport.get_view_owner() == 2
    }) {
        return;
    }

    // Turned down before the pane has the row's data.
    library.invoke_select_diagram(third);
    ctx.expect(
        library.get_selected_entry_id() == -1,
        "row-not-committed",
        "the row's data landed within the click",
    );
    ui.invoke_edit_view_entered();
    if !ctx.wait_for("the other row's stone is built", LANDS, || {
        library.get_detail_geometry_ready() && viewport.get_view_owner() == 1
    }) {
        return;
    }
    pump(500);
    ctx.expect(
        viewport.get_view_owner() == 1,
        "declined-row-stays-off",
        format!("view_owner {}", viewport.get_view_owner()),
    );
}

/// The last heading of the Lighting tab.
const LAST_HEADING: &str = "Lighting This Design Opens With";

const fn last_heading() -> Control<'static> {
    Control::named(LAST_HEADING)
        .role(AccessibleRole::Text)
        .inside_component("DesignLightingSection")
}

/// The side panel's Lighting cell, a control that is on screen at every scroll position.
const fn lighting_cell() -> Control<'static> {
    Control::named("Lighting")
        .role(AccessibleRole::RadioButton)
        .inside_component("DesignPanel")
}

/// How far the last heading stands below the top of the panel's body, and the body's height.
fn heading_offset(ctx: &Ctx<'_>) -> (Option<f32>, f32) {
    let view = ctx.app.main_view();
    let Some(panel) = Control::component("ParametersPanel")
        .find_all(&view)
        .into_iter()
        .next()
    else {
        return (None, 0.0);
    };
    let top = panel.absolute_position().y;
    let offset = last_heading()
        .find_all(&view)
        .first()
        .map(|heading| heading.absolute_position().y - top);
    (offset, panel.size().height)
}

/// The side panel keeps its scroll position while the next row's stone is on its way: the
/// placeholder only covers it.
fn the_design_place_survives_a_click_on_a_library_row(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    // The start-up offer for preview images covers the window: the wheel would not reach the panel.
    let closed = close_preview_offer(ctx.app);
    if !ctx.expect(closed.is_ok(), "preview-offer", format!("{closed:?}")) {
        return;
    }
    show_edit_tab(ctx.app);
    ctx.app.set_size(1366, 560);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for("three rows are listed", LANDS, || {
        library.get_diagram_list().row_count() > 2
    }) {
        return;
    }
    let ids: Vec<i32> = library
        .get_diagram_list()
        .iter()
        .take(3)
        .map(|row| row.id)
        .collect();
    let &[opened, second, third] = ids.as_slice() else {
        return;
    };
    if !open_and_edit(ctx, &ui, opened) {
        return;
    }
    library.invoke_select_diagram(second);
    if !ctx.wait_for("the row's stone takes the picture", LANDS, || {
        library.get_detail_geometry_ready() && viewport.get_view_owner() == 2
    }) {
        return;
    }

    // Lighting is the panel's segment 2.
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    let (unscrolled, height) = heading_offset(ctx);
    ctx.expect(
        unscrolled.is_none_or(|offset| offset > height),
        "panel-needs-scrolling",
        format!("the heading stands at {unscrolled:?} of {height}"),
    );
    let reached = driving::scroll_to(ctx.app, "ParametersPanel", last_heading());
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return;
    }
    pump(500);
    let (before, _) = heading_offset(ctx);

    // Read in the same turn as the click: a load lands only when the event loop turns.
    library.invoke_select_diagram(third);
    let view = ctx.app.main_view();
    let loading = !view.by_label("Loading design preview...").is_empty();
    let reachable = lighting_cell().find_all(&view).len() + last_heading().find_all(&view).len();
    ctx.expect(
        loading && reachable == 0,
        "placeholder-covers-the-place",
        format!("placeholder {loading}, {reachable} controls of the side panel"),
    );

    if !ctx.wait_for("the next row's stone is built", LANDS, || {
        library.get_detail_geometry_ready() && viewport.get_view_owner() == 2
    }) {
        return;
    }
    pump(500);
    let (after, _) = heading_offset(ctx);
    ctx.expect(
        before
            .zip(after)
            .is_some_and(|(before, after)| (before - after).abs() < 0.5),
        "scroll-position-kept",
        format!("the heading stood at {before:?} and stands at {after:?}"),
    );
}

/// The stone of a clicked row is drawn, and the handler that stores the view mode in the
/// settings is not called for it.
fn a_click_on_a_row_does_not_store_the_view_mode(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the library is listed", LANDS, || {
        library.get_diagram_list().row_count() > 0
    }) {
        return;
    }
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "listed-row", "the library lists no row");
        return;
    };
    let changes = Rc::new(Cell::new(0));
    let counted = Rc::clone(&changes);
    ui.global::<SolidPreviewModel>()
        .on_view_mode_changed(move |_| counted.set(counted.get() + 1));
    let before = pixels(&ui);

    library.invoke_select_diagram(row.id);
    if !ctx.wait_for("the stone of the row is built", LANDS, || {
        library.get_detail_geometry_ready()
    }) {
        return;
    }
    let settled = settle_solid_view(&ui);
    ctx.expect(settled.is_ok(), "stone-settles", format!("{settled:?}"));

    ctx.expect(
        changes.get() == 0,
        "view-mode-not-stored",
        format!("the view mode handler ran {} times", changes.get()),
    );
    ctx.expect(
        pixels(&ui) != before,
        "stone-redrawn",
        "the Solid picture did not change with the clicked row",
    );
}
