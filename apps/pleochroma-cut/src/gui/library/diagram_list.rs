//! Diagram-list loading, range-filter bounds, search/filter callbacks, and
//! diagram-selection/URL-open/file-export callbacks.
//!
//! Kept apart from the rest of the `gui` module to keep that module smaller.

use crate::gui::messages::MessageKind;
use crate::{
    LibraryModel, MainWindow, PerformanceFilterRow, ViewportModel,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        library::{
            detail::{export_diagram_file_via_source, load_diagram_detail_via_source},
            read_access::with_read_db,
            search::{
                SearchRequest, bump_search_seq, cancel_window_searches, refresh_diagram_list,
                refresh_diagram_list_via_source, slint_count,
            },
            status::{self, ListState, StatusOwner},
            tutorial_state::{PanelState, filter_event, search_event},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
        thread_start::{refusal_sentence, start_thread},
        tutorial_events::raise,
        vault_desk,
    },
};
use pleochroma_editor::guide::viewing_events as events;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
use tracing::warn;

pub(in crate::gui::library) mod choices;
mod filtered_set;
mod links;
pub(in crate::gui::library) mod ranges;

use choices::{FilterChoices, Filters};
pub(in crate::gui) use filtered_set::setup_regenerate_filtered_set_callbacks;

/// What an export says when no design is selected.
pub(in crate::gui::library) const NO_SELECTION: &str = "Select a design in the library first.";

/// Resets the search box, shape and gear dropdowns, tag chip and restriction to certain
/// designs to their defaults. Every entry point that starts browsing a library calls this, so the
/// controls on screen match the `""`/`"All Shapes"`/`"All Gears"` values the query uses.
pub(in crate::gui) fn reset_search_and_filter_ui_inputs(ui: &MainWindow) {
    let model = ui.global::<LibraryModel>();
    model.set_search_text(SharedString::new());
    model.set_selected_shape_index(0);
    model.set_selected_gear_index(0);
    model.set_active_tag_filter_name(SharedString::new());
    clear_recent_import_filter(ui);
}

/// Everything the library's first paint reads from the database, gathered by
/// [`read_initial_library_data`] on a worker.
struct InitialLibraryData {
    choices: FilterChoices,
    /// A failed `get_total_count` is kept as a failure rather than swallowed into a
    /// plain `0`, which would read back as "the library is empty" rather than "the
    /// count query failed" -- indistinguishable from a genuinely empty database.
    total_count: Result<usize, String>,
}

/// The queries the library's first paint needs, in one pass over `db`.
fn read_initial_library_data(db: &Database) -> InitialLibraryData {
    InitialLibraryData {
        choices: FilterChoices::read(db),
        total_count: db.get_total_count().map_err(|e| e.to_string()),
    }
}

/// Loads the shape and gear dropdown options and the initial diagram list.
///
/// The queries run on a worker over a read-only connection, and the result is applied on the
/// event loop, so the window can paint first with "Loading library..." in the status line. A
/// newer search or library switch that lands first makes the result stale, and it is dropped.
/// `false` when no worker could be started; the status line and a toast say so then.
pub(in crate::gui) fn load_filter_options_and_initial_list(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
) -> bool {
    // Also runs when switching back to the local library, whose controls may still hold
    // the remote session's values.
    reset_search_and_filter_ui_inputs(ui);
    // A debounced search still pending from before would bump the sequence after this load
    // captured it and drop the start-up list as stale.
    cancel_window_searches(ui);
    let seq = bump_search_seq(ui);
    status::set(ui, StatusOwner::Bootstrap, "Loading library...");
    status::expect_list(ui);
    let db = Arc::clone(db);
    let ui_weak = ui.as_weak();
    #[cfg(feature = "ui-harness")]
    let id = crate::harness_support::open_library_load();
    // Taken here: a worker sees no window state.
    let vault = vault_desk::vault();
    let started = start_thread("library-load", move || {
        // The rows and the identity of their library belong together.
        if let Some(vault) = vault {
            vault.identify_again();
        }
        let data = with_read_db(&db, read_initial_library_data);
        // The queued closure holds the vault weakly: a strong clone parked in the event
        // queue would keep the database file open for a window that is already gone.
        let db_weak = Arc::downgrade(&db);
        drop(db);
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            // The epoch and the search number are asked when the answer lands.
            let land = move |ui: &MainWindow| -> bool {
                let Some(db) = db_weak.upgrade() else {
                    return false;
                };
                let search = land_loaded(ui, &seq, &data);
                if search {
                    refresh_diagram_list(ui, &db);
                }
                search
            };
            #[cfg(feature = "ui-harness")]
            crate::harness_support::LIBRARY_LOADS.deliver(id, &ui, land);
            #[cfg(not(feature = "ui-harness"))]
            land(&ui);
        });
    });
    if let Err(error) = started {
        let sentence = refusal_sentence("The library could not be loaded", &error);
        status::set(ui, StatusOwner::Bootstrap, &sentence);
        status::set_list(
            ui,
            &ListState::Shown {
                ignored_filters: 0,
                marks_lost: false,
            },
        );
        crate::gui::show_toast(ui, &sentence, MessageKind::Error);
        return false;
    }
    true
}

/// Shows a finished start-up load. `true` when the list has to be searched now.
///
/// A load of a library that is no longer on screen writes nothing.
fn land_loaded(ui: &MainWindow, seq: &SearchRequest, data: &InitialLibraryData) -> bool {
    if !seq.same_source(ui) {
        return false;
    }
    let current = seq.is_current(ui);
    // A filter that was taken back needs a search of its own.
    let taken_back = show_loaded(ui, data, current);
    current || taken_back
}

/// The UI half of [`load_filter_options_and_initial_list`]: the filter choices and the
/// start-up line. It starts no work.
///
/// The load has ended whichever search is current, so its line always says so. Only the list
/// depends on `is_current`: a newer search owns it, and the range filters the cutter may have
/// narrowed meanwhile are kept. `true` when a chosen filter was gone and was taken back.
fn show_loaded(ui: &MainWindow, data: &InitialLibraryData, is_current: bool) -> bool {
    let filters = if is_current {
        Filters::Reset
    } else {
        Filters::Kept
    };
    let taken_back = choices::show(ui, &data.choices, filters);
    if let Err(e) = &data.total_count {
        warn!("get_total_count failed during initial load: {e}");
    }
    show_library_size(ui, &data.total_count);
    taken_back
}

/// Says in the start-up line how many designs the library holds, or that they could not be
/// counted.
pub(in crate::gui::library) fn show_library_size(
    ui: &MainWindow,
    designs: &Result<usize, String>,
) {
    status::set(ui, StatusOwner::Bootstrap, loaded_line(designs));
    // A failed count says nothing new.
    if let Ok(count) = designs {
        ui.global::<LibraryModel>()
            .set_total_count(slint_count(*count));
    }
}

/// The start-up line of a loaded library with `count` designs, or with a count that failed.
fn loaded_line(count: &Result<usize, String>) -> String {
    count.as_ref().map_or_else(
        |_| "Library loaded, but its designs could not be counted.".to_owned(),
        |count| format!("Library loaded: {}.", crate::gui::batch::designs_text(*count)),
    )
}

/// Ends the restriction of the list to certain designs (`LibraryModel.recent_import_filter`),
/// which an import of several files or the Rough Planner sets. Without one it changes nothing.
fn clear_recent_import_filter(ui: &MainWindow) {
    let model = ui.global::<LibraryModel>();
    if model.get_recent_import_filter().row_count() == 0 && model.get_id_filter_label().is_empty() {
        return;
    }
    model.set_recent_import_filter(ModelRc::new(VecModel::from(Vec::<i32>::new())));
    model.set_id_filter_label("".into());
}

/// Wires the search-text, shape-filter and gear-filter callbacks that re-run the list query.
///
/// The handlers call [`refresh_diagram_list_via_source`], which dispatches on the active
/// library source.
///
/// Each handler first ends the restriction to certain designs, which an import of several
/// files or the Rough Planner sets (see `clear_recent_import_filter`), so that view ends with
/// the refresh that follows it.
pub(in crate::gui) fn setup_search_and_filter_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    // What the filter panel showed after its last change. The range sliders, the sort order
    // and the other filters all come through `filters_changed`, so comparing against this
    // tells which of them changed.
    let panel = Rc::new(RefCell::new(PanelState::capture(ui)));
    super::list_cursor::setup_move_cursor_callback(ui);
    let db_search = Arc::clone(db);
    let source_search = Arc::clone(source);
    let ui_weak_search = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_search_changed(move |text: SharedString| {
            if let Some(ui) = ui_weak_search.upgrade() {
                clear_recent_import_filter(&ui);
                refresh_diagram_list_via_source(&ui, &db_search, &source_search);
                // A tutorial step may wait for the search box to hold text, or to be empty.
                raise(&ui, search_event(&text));
            }
        });

    let db_shape = Arc::clone(db);
    let source_shape = Arc::clone(source);
    let ui_weak_shape = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_filter_shape_changed(move || {
            if let Some(ui) = ui_weak_shape.upgrade() {
                clear_recent_import_filter(&ui);
                refresh_diagram_list_via_source(&ui, &db_shape, &source_shape);
                // A tutorial step may wait for the Shape or Gear drop-down to change.
                raise(&ui, events::LIBRARY_SHAPE_OR_GEAR_CHOSEN);
            }
        });

    let db_gear = Arc::clone(db);
    let source_gear = Arc::clone(source);
    let ui_weak_gear = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_filter_gear_changed(move || {
            if let Some(ui) = ui_weak_gear.upgrade() {
                clear_recent_import_filter(&ui);
                refresh_diagram_list_via_source(&ui, &db_gear, &source_gear);
                raise(&ui, events::LIBRARY_SHAPE_OR_GEAR_CHOSEN);
            }
        });

    // Fired by every move of a range slider, by the panel's toggles and Reset button, and by
    // the Sort drop-down. The search reads the panel once these changes pause.
    let db_range = Arc::clone(db);
    let source_range = Arc::clone(source);
    let ui_weak_range = ui.as_weak();
    let panel_range = Rc::clone(&panel);
    ui.global::<LibraryModel>().on_filters_changed(move || {
        if let Some(ui) = ui_weak_range.upgrade() {
            clear_recent_import_filter(&ui);
            refresh_diagram_list_via_source(&ui, &db_range, &source_range);
            // A tutorial step may wait for a sort, a range or another filter to change.
            let now = PanelState::capture(&ui);
            let event = filter_event(&panel_range.borrow(), &now);
            *panel_range.borrow_mut() = now;
            raise(&ui, event);
        }
    });
}

/// Wires the tilt-performance filter panel's add, remove and clear-all callbacks.
///
/// The UI owns `performance_filters`, so the property itself is the state. Each callback reads
/// the current list, edits a copy and writes the whole list back. Search filters are
/// session-only and are not persisted.
///
/// The handlers do not run the query. `filter_panel.slint` calls `changed()` after each add
/// or remove, so the re-query runs once per user action.
pub(in crate::gui) fn setup_performance_filter_callbacks(ui: &MainWindow) {
    let ui_weak_add = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_performance_filter_add(move |row: PerformanceFilterRow| {
            if let Some(ui) = ui_weak_add.upgrade() {
                let mut rows: Vec<PerformanceFilterRow> = ui
                    .global::<LibraryModel>()
                    .get_performance_filters()
                    .iter()
                    .collect();
                rows.push(row);
                ui.global::<LibraryModel>()
                    .set_performance_filters(ModelRc::new(VecModel::from(rows)));
            }
        });

    let ui_weak_remove = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_performance_filter_remove(move |idx: i32| {
            if let Some(ui) = ui_weak_remove.upgrade() {
                let mut rows: Vec<PerformanceFilterRow> = ui
                    .global::<LibraryModel>()
                    .get_performance_filters()
                    .iter()
                    .collect();
                if let Ok(idx) = usize::try_from(idx)
                    && idx < rows.len()
                {
                    rows.remove(idx);
                }
                ui.global::<LibraryModel>()
                    .set_performance_filters(ModelRc::new(VecModel::from(rows)));
            }
        });

    let ui_weak_clear = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_performance_filters_clear(move || {
            if let Some(ui) = ui_weak_clear.upgrade() {
                ui.global::<LibraryModel>()
                    .set_performance_filters(ModelRc::new(VecModel::from(Vec::<
                        PerformanceFilterRow,
                    >::new(
                    ))));
            }
        });
}

/// How long a selection must rest before the design opens for editing, so stepping through the
/// list with the arrow keys does not open every row.
const SELECTION_REST: Duration = Duration::from_millis(250);

/// Opens the design of library row `entry_id` for editing once the selection has rested.
///
/// A new selection restarts the rest. When the rest ends and the row is still the selected one, the
/// editor decides whether the design can be opened without losing anything
/// (`gui::editor::open_selection_if_safe`; the row the editor's design came from is never covered
/// or reloaded); an explicit load drops a pending rest ([`cancel_open_for_editing`]). The place and
/// the open tab never change. The sentence
/// about a design that could not be opened (`ViewportModel.view_only_reason` 3) belongs to the
/// row before this one, so it goes with the new selection.
pub(in crate::gui::library) fn schedule_open_for_editing(ui: &MainWindow, entry_id: i32) {
    let viewport = ui.global::<ViewportModel>();
    if viewport.get_view_only_reason() == VIEW_ONLY_CANNOT_OPEN {
        viewport.set_view_only_reason(0);
        viewport.set_view_only_text(SharedString::new());
    }
    rest_then(ui, entry_id, crate::gui::editor::open_selection_if_safe);
}

/// Calls `open` once the selection has rested on row `entry_id`: see
/// [`schedule_open_for_editing`].
fn rest_then(ui: &MainWindow, entry_id: i32, open: impl FnOnce(&MainWindow) + 'static) {
    let ui_weak = ui.as_weak();
    // The rest is numbered in the window's own `LibraryModel`: this selection takes a new
    // number, which makes every earlier rest stale, and a cancel does the same.
    let request = next_selection_rest(ui);
    slint::Timer::single_shot(SELECTION_REST, move || {
        if let Some(ui) = ui_weak.upgrade()
            && rest_still_wanted(
                request,
                ui.global::<LibraryModel>().get_selection_rest_request(),
                ui.global::<LibraryModel>().get_selected_entry_id(),
                entry_id,
            )
        {
            open(&ui);
        }
    });
}

/// Takes the next selection-rest number of the window and returns it.
fn next_selection_rest(ui: &MainWindow) -> i32 {
    let model = ui.global::<LibraryModel>();
    let next = model.get_selection_rest_request().wrapping_add(1);
    model.set_selection_rest_request(next);
    next
}

/// Whether a rest that began as number `started` and ends while the window is at number
/// `current` opens row `entry_id`: no later selection or cancel came, and the row is still the
/// selected one.
const fn rest_still_wanted(
    started: i32,
    current: i32,
    selected_entry_id: i32,
    entry_id: i32,
) -> bool {
    started == current && selected_entry_id == entry_id
}

/// Drops a selection that has not rested yet: nothing opens for it ([`schedule_open_for_editing`]).
///
/// The editor calls it when an explicit load starts (Load Selected, the Rough Planner's "Open in
/// Editor") and when a design the cutter asked for lands (New Design, Open, the restore prompt:
/// `editor::landing::design_landed`), so the row selected just before is not judged against the
/// design that load brings. A selection made afterwards schedules its own rest again.
pub(in crate::gui) fn cancel_open_for_editing(ui: &MainWindow) {
    let _ = next_selection_rest(ui);
}

/// `ViewportModel.view_only_reason` for a design the loader could not open.
const VIEW_ONLY_CANNOT_OPEN: i32 = 3;

/// Wires the diagram-selection, open-URL and file-export callbacks.
///
/// Selection and export dispatch on `source`, so a design picked from a remote library is
/// looked up in that library, never the local database. A remote entry id and a local row id
/// are independent. Opening a link needs no dispatch: it acts on what the committed detail
/// holds.
pub(in crate::gui) fn setup_diagram_selection_and_export_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
) {
    let db_select = Arc::clone(db);
    let source_select = Arc::clone(source);
    let render_ctx_select = render_ctx.clone();
    let preview_state_select = Arc::clone(preview_state);
    let ui_weak_select = ui.as_weak();
    // The window's detail-load state: made here with the window's id, owned by the selection
    // callback below, released with it.
    let detail_loader = super::detail::new_detail_loader(ui);
    ui.global::<LibraryModel>()
        .on_select_diagram(move |id: i32| {
            if id < 0 {
                return;
            }
            if let Some(ui) = ui_weak_select.upgrade() {
                load_diagram_detail_via_source(
                    &ui,
                    &detail_loader,
                    &db_select,
                    &source_select,
                    &render_ctx_select,
                    i64::from(id),
                    &preview_state_select,
                );
            }
        });

    links::setup_link_callbacks(ui);

    let db_export = Arc::clone(db);
    let source_export = Arc::clone(source);
    let ui_weak_export = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_export_file(move |id: SharedString| {
            if let Some(ui) = ui_weak_export.upgrade() {
                let entry_id = ui.global::<LibraryModel>().get_selected_entry_id();
                if entry_id >= 0 {
                    export_diagram_file_via_source(
                        &ui,
                        &db_export,
                        &source_export,
                        i64::from(entry_id),
                        &id,
                    );
                } else {
                    show_toast(&ui, NO_SELECTION, MessageKind::Error);
                }
            }
        });
}

#[cfg(test)]
mod tests;
