//! Direct-invoke rows of the library, with the fixture designs and the first row selected.
//!
//! Callbacks on the allow list (`coverage_allow.rs`) have no row. Default arguments are the empty
//! value of each parameter type, except where a row gives its own value.

use super::{
    common::library_view,
    rows_color::{legacy_library_sapphire, zoned_library_sapphire},
    rows_startup::reference_window,
    table::{Invoke, Row, Setup},
};
use crate::support::{
    self,
    app::{pump, wait_until},
    reach,
    waits::WORKER,
};
use pleochroma_cut::{
    harness_effects::judges::{
        captures::Captures,
        rows::{click_problem, design_problem},
    },
    *,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;

/// Library setup, Main window, shared state.
const LIBRARY_MAIN_SHARED: &[Row] = rows!(MainWindow, Main, Library, false;
    LibraryModel.invoke_filter_gear_changed();
    LibraryModel.invoke_filter_shape_changed();
    LibraryModel.invoke_get_preview_thumbnails(1, 0);
    LibraryModel.invoke_panel_collapsed_changed(Default::default());
    LibraryModel.invoke_performance_filter_add(PerformanceFilterRow::default());
    LibraryModel.invoke_search_changed("tri".into());
);

/// Library setup, Main window, fresh state per row.
const LIBRARY_MAIN_FRESH: &[Row] = rows!(MainWindow, Main, Library, true;
    BuildDesignModel.invoke_start(1);
    LibraryModel.invoke_add_tag_to_entry(1, "harness".into());
    LibraryModel.invoke_cancel_import();
    LibraryModel.invoke_compute_tilt_curves_for_entry(1);
    LibraryModel.invoke_copy_text("harness text".into()) => Captures::Copies;
    LibraryModel.invoke_export_asc();
    LibraryModel.invoke_export_gcs();
    LibraryModel.invoke_generate_previews_for_entry(1);
    LibraryModel.invoke_performance_filter_remove(Default::default());
    LibraryModel.invoke_performance_filters_clear();
    LibraryModel.invoke_pick_asc_file();
    LibraryModel.invoke_pick_asc_folder(Default::default());
    LibraryModel.invoke_reload();
    LibraryModel.invoke_regenerate_all_previews();
    LibraryModel.invoke_regenerate_all_previews_and_tilt_curves();
    LibraryModel.invoke_regenerate_all_tilt_curves();
    LibraryModel.invoke_regenerate_previews_for_filtered_set();
    LibraryModel.invoke_regenerate_tilt_curves_for_filtered_set();
    LibraryModel.invoke_remove_tag_from_entry(1, "harness".into());
    LibraryModel.invoke_move_cursor(1);
    LibraryModel.invoke_rename_diagram(1, "Harness Renamed".into());
    LibraryModel.invoke_select_diagram(1);
    LibraryModel.invoke_set_shape(slint::SharedString::default());
    RoughPlanModel.invoke_open();
);

const LIBRARY_CHECKED: &[Row] = checked_rows!(Library, true;
    LibraryModel.delete_diagram => delete_keeps_the_title_bound;
    LibraryModel.delete_entry => a_card_is_deleted_after_its_question;
    MaterialReferenceModel.design_clicked => a_design_that_works_here_is_selected;
    LibraryModel.export_file => attachment_picker_cannot_publish_after_selection_changes;
    LibraryModel.filters_changed => list_and_detail_invalidate_only_their_own_window_requests;
    LibraryModel.metadata_problem => metadata_problem_answers;
    LibraryModel.open_diagram_url => open_diagram_url_captures_the_current_detail;
    LibraryModel.open_file_link => open_file_link_opens_the_files_own_link;
    LibraryModel.open_metadata_editor => open_metadata_for_current_record;
    LibraryModel.save_metadata => saves_only_the_draft_target;
    ViewportModel.library_material_chosen => colors_stay_in_the_library_view;
    ViewportModel.render_color_refresh => the_legacy_row_of_a_library_view;
);

/// The first listed design that is not the selected one.
fn another_design(model: &LibraryModel<'_>) -> Result<DiagramItem, String> {
    let selected = model.get_selected_entry_id();
    model
        .get_diagram_list()
        .iter()
        .find(|row| row.id != selected)
        .ok_or_else(|| "no other design is listed".to_owned())
}

/// The context menu's Delete asks about the listed card it names, and only the answer removes
/// that design. The selection stays.
fn a_card_is_deleted_after_its_question(ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let card = another_design(&model)?;
    let selected = model.get_selected_entry_id();
    let listed = |id: i32| model.get_diagram_list().iter().any(|row| row.id == id);
    let others: Vec<i32> = model
        .get_diagram_list()
        .iter()
        .map(|row| row.id)
        .filter(|id| *id != card.id)
        .collect();

    model.invoke_delete_entry(card.id, "Harness Design".into());
    support::stays(
        "no question for a card that is not listed",
        Duration::from_millis(300),
        || !editor.get_write_confirm_open(),
    )?;

    model.invoke_delete_entry(card.id, card.title.clone());
    reach("the delete question is asked", WORKER, || {
        editor.get_write_confirm_open()
    })?;
    let heading = editor.get_write_confirm_heading();
    if heading != "Delete Design?" {
        return Err(format!("the question is headed {heading:?}"));
    }
    let message = editor.get_write_confirm_message();
    if !message.contains(card.title.as_str()) {
        return Err(format!(
            "the question does not name {:?}: {message:?}",
            card.title
        ));
    }
    if !listed(card.id) || !others.iter().all(|&id| listed(id)) {
        return Err("a design left the list before the question was answered".to_owned());
    }

    editor.invoke_write_confirm_accept();
    reach("the deleted design leaves the list", WORKER, || {
        !listed(card.id)
    })?;
    if !others.iter().all(|&id| listed(id)) {
        return Err("the delete took another design with it".to_owned());
    }
    if model.get_selected_entry_id() != selected {
        return Err(format!(
            "deleting another design moved the selection from {selected} to {}",
            model.get_selected_entry_id()
        ));
    }
    Ok(())
}

/// A click on a row of "Designs that work here" selects that design in the main window's library.
/// The window stays open.
fn a_design_that_works_here_is_selected(ui: &MainWindow) -> Result<(), String> {
    let window = reference_window(ui)?;
    let model = ui.global::<LibraryModel>();
    let id = another_design(&model)?.id;
    window
        .global::<MaterialReferenceModel>()
        .invoke_design_clicked(id);
    if let Some(why) = click_problem(id, model.get_requested_entry_id()) {
        return Err(why);
    }
    reach("the clicked design is selected", WORKER, || {
        model.get_selected_entry_id() == id && model.get_current_detail().id == id
    })?;
    harness_support::material_reference_window()
        .map(drop)
        .ok_or_else(|| "the click closed the Material Reference window".to_owned())
}

/// A color pick and a typical zoning on a held library row change the view, not the open design.
fn colors_stay_in_the_library_view(ui: &MainWindow) -> Result<(), String> {
    library_view(ui)?;
    let before = harness_support::editor_design_dump();
    zoned_library_sapphire(ui)?;
    let zoning = ui.global::<Zoning>();
    let hint = zoning.get_stone_pattern_hint();
    if hint
        != "Preview only. Open the design for editing before editing zones to save them with \
            the design."
    {
        return Err(format!("the hint of a library view reads {hint:?}"));
    }
    zoning.invoke_reset_stone_pattern();
    reach("the library view lost its zoning", WORKER, || {
        zoning.invoke_refresh_stone_pattern();
        !zoning.get_stone_pattern_overridden()
    })?;
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_render_color_refresh();
    pump(200);
    if viewport.get_render_color_targets_design() {
        return Err("the color picks of a library view go into the open design".to_owned());
    }
    let position = viewport
        .get_render_color_row_indexes()
        .row_data(1)
        .ok_or("the popup lists no color variant of a sapphire after Material Default")?;
    viewport.invoke_render_color_chosen(position);
    reach("the chosen color is the one shown", WORKER, || {
        viewport.get_render_color_index() == position
    })?;
    let after = harness_support::editor_design_dump();
    design_problem(
        "the color picks of the library view",
        before.as_deref(),
        after.as_deref(),
    )
    .map_or(Ok(()), Err)
}

/// A single color picked on a diamond stays on a sapphire, is listed in the popup and can be
/// chosen again after Material Default.
fn the_legacy_row_of_a_library_view(ui: &MainWindow) -> Result<(), String> {
    let viewport = ui.global::<ViewportModel>();
    legacy_library_sapphire(ui)?;
    viewport.invoke_render_color_chosen(0);
    reach("Material Default replaces the old color", WORKER, || {
        viewport.get_render_color_index() == 0 && viewport.get_render_color_legacy_index() == -1
    })?;
    legacy_library_sapphire(ui)?;
    let place = viewport.get_render_color_legacy_index();
    viewport.invoke_render_color_chosen(place);
    reach(
        "the old color is chosen again, with its note",
        WORKER,
        || {
            viewport.get_render_color_index() == place
                && !viewport.get_render_color_legacy_note().is_empty()
        },
    )
}

/// The metadata editor's check of one field: a blank title gets its sentence, an untouched one
/// none.
fn metadata_problem_answers(ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<LibraryModel>();
    let blank = model.invoke_metadata_problem(MetadataField::Title, "".into(), "Stone".into());
    let kept = model.invoke_metadata_problem(MetadataField::Title, "Stone".into(), "Stone".into());
    if blank.as_str() == "Enter a title." && kept.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "blank answered {blank:?}, untouched answered {kept:?}"
        ))
    }
}

fn delete_keeps_the_title_bound(ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let prior = model.get_current_detail();
    let next = model
        .get_diagram_list()
        .iter()
        .find(|row| row.id != prior.id)
        .ok_or("Two catalogue fixtures are required")?;
    model.invoke_select_diagram(next.id);
    // The new request was enqueued but its UI callback has not run.
    model.invoke_delete_diagram();
    // The question is asked over the write queue, so it would open a little later.
    if wait_until(Duration::from_millis(500), || {
        editor.get_write_confirm_open()
    }) {
        return Err("Delete was armed while loading a different detail".to_owned());
    }
    if !wait_until(Duration::from_secs(5), || {
        model.get_selected_entry_id() == next.id
    }) {
        return Err("Next detail did not land".to_owned());
    }
    model.invoke_delete_diagram();
    if !wait_until(Duration::from_secs(5), || editor.get_write_confirm_open())
        || !editor
            .get_write_confirm_message()
            .contains(next.title.as_str())
    {
        return Err("The confirmation did not name the committed design".to_owned());
    }
    // A real source selection retires the confirmation even when it uses the same local vault.
    // The pick of the library that is shown changes nothing, so another one is entered first.
    if !harness_support::browse_remote_library(ui, "127.0.0.1:1") {
        return Err("No library source is registered".to_owned());
    }
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    editor.invoke_write_confirm_accept();
    if !wait_until(Duration::from_secs(30), || {
        let list = model.get_diagram_list();
        list.iter().any(|row| row.id == prior.id) && list.iter().any(|row| row.id == next.id)
    }) {
        let listed: Vec<i32> = model.get_diagram_list().iter().map(|row| row.id).collect();
        return Err(format!(
            "A stale confirmation removed a design (list {listed:?}, wanted {} and {}, epoch {}, selected {}, requested {}, toast {:?})",
            prior.id,
            next.id,
            model.get_source_epoch(),
            model.get_selected_entry_id(),
            model.get_requested_entry_id(),
            if ui.get_toast_visible() {
                ui.get_toast_message().to_string()
            } else {
                String::new()
            }
        ));
    }
    Ok(())
}

fn list_and_detail_invalidate_only_their_own_window_requests(
    ui: &MainWindow,
) -> Result<(), String> {
    let second = MainWindow::new().map_err(|error| error.to_string())?;
    let independent = second.global::<LibraryModel>();
    independent.set_local_search_request(41);
    independent.set_source_epoch(7);
    let model = ui.global::<LibraryModel>();
    let selected = model.get_selected_entry_id();
    let before = model.get_local_search_request();
    model.invoke_search_changed("deferred query".into());
    let deferred = model.get_local_search_request();
    if deferred == before {
        return Err(
            "Starting the debounced query did not retire the previous list reply".to_owned(),
        );
    }
    model.invoke_filters_changed();
    let filtered = model.get_local_search_request();
    if filtered == deferred {
        return Err("The filter change did not retire the pending text search".to_owned());
    }
    let previous_detail = model.get_detail_request();
    let epoch_before_select = model.get_source_epoch();
    let before_probe = model.get_source_probe_request();
    model.invoke_select_diagram(selected);
    if model.get_local_search_request() != filtered || model.get_detail_request() == previous_detail
    {
        return Err("Selecting a detail invalidated an independent list request".to_owned());
    }
    // A detail selection owns neither the source epoch nor the remote probe.
    if model.get_source_epoch() != epoch_before_select
        || model.get_source_probe_request() != before_probe
    {
        return Err("Selecting a detail changed the source epoch or the remote probe".to_owned());
    }
    if !harness_support::browse_remote_library(ui, "127.0.0.1:1") {
        return Err("No library source is registered".to_owned());
    }
    let before_switch = model.get_source_epoch();
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    if model.get_source_epoch() == before_switch || model.get_requested_entry_id() >= 0 {
        return Err("The source selection did not retire its old list/detail work".to_owned());
    }
    if model.get_source_probe_request() == before_probe || model.get_source_probe_busy() {
        return Err(
            "The source selection did not retire the pending remote probe and search".to_owned(),
        );
    }
    // The source switch emptied the search and detail lines and the start-up load owns the
    // header; the composed message is exactly the first non-empty owned line.
    let lines = [
        model.get_list_status(),
        model.get_detail_status(),
        model.get_bootstrap_status(),
    ];
    let expected = lines
        .iter()
        .find(|line| !line.is_empty())
        .cloned()
        .unwrap_or_default();
    if !lines[0].is_empty()
        || !lines[1].is_empty()
        || lines[2] != "Loading library..."
        || model.get_status_message() != expected
    {
        return Err(format!(
            "The status lines after a source switch are {lines:?} and the header shows {:?}",
            model.get_status_message()
        ));
    }
    if independent.get_local_search_request() != 41 || independent.get_source_epoch() != 7 {
        return Err("The first window changed the second window's library generations".to_owned());
    }
    Ok(())
}

const ATTACHMENT_EXPORT_WAIT: Duration = Duration::from_secs(15);
const ATTACHMENT_SELECTION_CHANGED: &str =
    "The library selection changed. Choose the attachment again.";

fn export_fixture_attachment(
    model: &LibraryModel<'_>,
    file: slint::SharedString,
    path: &std::path::Path,
) -> Result<Vec<u8>, String> {
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(path);
    let mark = harness_support::message_mark();
    model.invoke_export_file(file);
    if !wait_until(ATTACHMENT_EXPORT_WAIT, || {
        path.is_file()
            && harness_support::messages_since(mark)
                .iter()
                .any(|message| message.kind == "success" && message.text.starts_with("Saved '"))
    }) {
        return Err("The attachment export worker did not report a saved file".into());
    }
    std::fs::read(path).map_err(|error| error.to_string())
}

fn wait_for_attachment_selection(
    model: &LibraryModel<'_>,
    entry: i32,
    prior_request: i32,
    source: i32,
    timeout: Duration,
) -> Result<(), String> {
    if wait_until(timeout, || {
        entry >= 0
            && model.get_source_epoch() == source
            && model.get_detail_request() != prior_request
            && model.get_requested_entry_id() == entry
            && model.get_selected_entry_id() == entry
            && model.get_current_detail().id == entry
            && !model.get_detail_revision().is_empty()
    }) {
        return Ok(());
    }
    Err(format!(
        "The selection of entry {entry} did not commit on a fresh detail request (request {prior_request} -> {}, selected {}, detail {})",
        model.get_detail_request(),
        model.get_selected_entry_id(),
        model.get_current_detail().id,
    ))
}

fn select_for_attachment(model: &LibraryModel<'_>, entry: i32) -> Result<(), String> {
    let source = model.get_source_epoch();
    let prior_request = model.get_detail_request();
    model.invoke_select_diagram(entry);
    wait_for_attachment_selection(model, entry, prior_request, source, Duration::from_secs(5))
}

pub(super) fn check_uncommitted_attachment_selection(ctx: &mut support::Ctx<'_>) {
    let model = ctx.app.ui().global::<LibraryModel>();
    let result = wait_for_attachment_selection(
        &model,
        i32::MAX,
        model.get_detail_request(),
        model.get_source_epoch(),
        Duration::from_millis(10),
    );
    ctx.expect(
        result
            .as_ref()
            .is_err_and(|why| why.contains("did not commit on a fresh detail request")),
        "attachment-selection-timeout",
        format!("a destination without a committed selection gave {result:?}"),
    );
}

fn attachment_picker_cannot_publish_after_selection_changes(ui: &MainWindow) -> Result<(), String> {
    const ORIGINAL_BYTES: &[u8] = b"existing file";
    let model = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let selected = model.get_selected_entry_id();
    let file = model
        .get_current_files()
        .row_data(0)
        .ok_or("The fixture has no attachment")?;
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let path = directory.path().join("exported-attachment.asc");
    let bytes = export_fixture_attachment(&model, file.id.clone(), &path)?;
    if bytes.is_empty() || bytes.as_slice() == ORIGINAL_BYTES {
        return Err(
            "The fixture attachment must contain different bytes from the overwrite sentinel"
                .into(),
        );
    }

    // Return a destination that requires a second, explicit decision.
    std::fs::write(&path, ORIGINAL_BYTES).map_err(|error| error.to_string())?;
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(&path);
    model.invoke_export_file(file.id.clone());
    if !wait_until(ATTACHMENT_EXPORT_WAIT, || editor.get_write_confirm_open()) {
        return Err("Replacing an attachment destination did not ask for confirmation".into());
    }
    let next = model
        .get_diagram_list()
        .iter()
        .find(|row| row.id != selected)
        .ok_or("Two catalogue fixtures are required")?;
    select_for_attachment(&model, next.id)?;
    if !editor.get_write_confirm_open() {
        return Err(
            "The overwrite confirmation vanished before the stale decision could be tested".into(),
        );
    }

    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    if !wait_until(Duration::from_secs(5), || {
        !editor.get_write_confirm_open()
            && harness_support::messages_since(mark).iter().any(|message| {
                message.kind == "error" && message.text == ATTACHMENT_SELECTION_CHANGED
            })
    }) {
        return Err(
            "Confirming the stale attachment did not report that the library selection changed"
                .into(),
        );
    }

    // The window runs one export at a time. A fresh export must finish before checking the
    // old destination, so an outstanding stale export cannot pass on an early file read.
    select_for_attachment(&model, selected)?;
    let fresh_path = directory.path().join("fresh-attachment.asc");
    let fresh_bytes = export_fixture_attachment(&model, file.id, &fresh_path)?;
    if fresh_bytes != bytes {
        return Err("The fresh export did not reproduce the fixture attachment".into());
    }
    let destination = std::fs::read(&path).map_err(|error| error.to_string())?;
    if destination.as_slice() != ORIGINAL_BYTES {
        return Err("The stale attachment decision overwrote the destination".into());
    }
    Ok(())
}

fn open_diagram_url_captures_the_current_detail(ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<LibraryModel>();
    let mut detail = model.get_current_detail();
    if detail.id < 0 || detail.id != model.get_selected_entry_id() {
        return Err(format!(
            "the library shows no committed detail to open a link from (detail id {}, selected {})",
            detail.id,
            model.get_selected_entry_id()
        ));
    }
    let url = "https://example.com/harness";
    detail.url = url.into();
    detail.is_local = false;
    model.set_current_detail(detail);
    model.invoke_open_diagram_url(url.into());
    if ui.get_toast_visible() && ui.get_toast_type().as_str() == "error" {
        return Err(format!(
            "opening the current detail's web link raised: {}",
            ui.get_toast_message()
        ));
    }
    Ok(())
}

fn open_file_link_opens_the_files_own_link(ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<LibraryModel>();
    let detail = model.get_current_detail();
    if detail.id < 0 || detail.id != model.get_selected_entry_id() {
        return Err(format!(
            "the library shows no committed detail to open a link from (detail id {}, selected {})",
            detail.id,
            model.get_selected_entry_id()
        ));
    }
    let mut files: Vec<FileItem> = model.get_current_files().iter().collect();
    if files.is_empty() {
        files.push(FileItem {
            id: "0".into(),
            name: "harness.asc".into(),
            url: "".into(),
            size_str: "1 kB".into(),
        });
    }
    let Some(first) = files.first_mut() else {
        return Err("there is no file row".to_owned());
    };
    first.url = "https://example.com/harness-file.asc".into();
    let id = first.id.clone();
    model.set_current_files(ModelRc::new(VecModel::from(files)));
    model.invoke_open_file_link(id);
    if ui.get_toast_visible() && matches!(ui.get_toast_type().as_str(), "error" | "warning") {
        return Err(format!(
            "opening the link of an attached file raised: {}",
            ui.get_toast_message()
        ));
    }
    Ok(())
}

fn open_metadata_for_current_record(ui: &MainWindow) -> Result<(), String> {
    let model = ui.global::<LibraryModel>();
    model.invoke_open_metadata_editor();
    if !wait_until(Duration::from_secs(15), || model.get_metadata_editor_open())
        || model.get_metadata_editor_seed().id != model.get_selected_entry_id()
    {
        return Err("The dialog did not seed from the committed record".to_owned());
    }
    Ok(())
}

fn submit_title(model: &LibraryModel<'_>, title: &str, seed: DiagramDetailData) {
    model.invoke_save_metadata(MetadataDraft {
        title: title.into(),
        designer: seed.designer,
        shape: seed.shape,
        facets: seed.facets,
        lw_ratio: seed.lw_ratio,
        hw_ratio: seed.hw_ratio,
        cw_ratio: seed.cw_ratio,
        pw_ratio: seed.pw_ratio,
        volume: seed.volume,
    });
}

fn saves_only_the_draft_target(ui: &MainWindow) -> Result<(), String> {
    open_metadata_for_current_record(ui)?;
    let model = ui.global::<LibraryModel>();
    let seed = model.get_metadata_editor_seed();
    submit_title(&model, "", seed.clone());
    if !model.get_metadata_editor_open() || model.get_metadata_editor_busy() {
        return Err("Invalid metadata closed its draft or started a write".to_owned());
    }
    let title = "Checked Metadata Draft";
    submit_title(&model, title, seed.clone());
    if !wait_until(Duration::from_secs(30), || {
        !model.get_metadata_editor_open() && model.get_current_detail().title == title
    }) {
        return Err(format!(
            "A valid draft did not close on acknowledgement and reload the named row (open {}, busy {}, title {:?}, seed {}, selected {}, requested {}, toast {:?})",
            model.get_metadata_editor_open(),
            model.get_metadata_editor_busy(),
            model.get_current_detail().title,
            seed.id,
            model.get_selected_entry_id(),
            model.get_requested_entry_id(),
            if ui.get_toast_visible() {
                ui.get_toast_message().to_string()
            } else {
                String::new()
            }
        ));
    }
    open_metadata_for_current_record(ui)?;
    let next = model
        .get_diagram_list()
        .iter()
        .find(|row| row.id != seed.id)
        .ok_or("Two catalogue fixtures are required")?;
    model.invoke_select_diagram(next.id);
    submit_title(
        &model,
        "Stale draft title",
        model.get_metadata_editor_seed(),
    );
    if !model.get_metadata_editor_open() || model.get_metadata_editor_busy() {
        return Err("A stale draft closed or started writing to the next record".to_owned());
    }
    if !wait_until(Duration::from_secs(5), || {
        model.get_current_detail().title == next.title
    }) {
        return Err("The stale draft changed the next record".to_owned());
    }
    Ok(())
}

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    [LIBRARY_MAIN_SHARED, LIBRARY_MAIN_FRESH, LIBRARY_CHECKED]
        .into_iter()
        .flatten()
        .collect()
}
