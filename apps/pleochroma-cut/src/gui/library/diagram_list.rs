//! Diagram-list loading, range-filter bounds, search/filter callbacks, and
//! diagram-selection/URL-open/file-export callbacks.
//!
//! Kept apart from the rest of the `gui` module to keep that module smaller.

use crate::{
    LibraryModel, MainWindow, PerformanceFilterRow, SolidPreviewModel, ViewportModel,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        external_links::open_external_url,
        library::{
            detail::{
                export_diagram_file_via_source, load_diagram_detail_via_source, shows_solid_layer,
            },
            read_access::with_read_db,
            search::{
                bump_search_seq, cancel_pending_searches, is_current_search, refresh_diagram_list,
                refresh_diagram_list_via_source, refresh_diagram_list_via_source_debounced,
            },
            tutorial_state::{NarrowingMemory, library_is_narrowed, search_event},
        },
        render::camera_lighting::resubmit_at_current_pose,
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
        tutorial_events::raise,
    },
};
use pleochroma_editor::guide::viewing_events as events;
use pleochroma_vault::{db::sqlite::Database, model::filter::AttributeRanges};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
use tracing::warn;

mod filtered_set;

pub(in crate::gui) use filtered_set::setup_regenerate_filtered_set_callbacks;

/// Resets the search box, shape and gear dropdowns, tag chip and just-imported restriction
/// to their defaults. Every entry point that starts browsing a library calls this, so the
/// controls on screen match the `""`/`"All Shapes"`/`"All Gears"` values the query uses.
pub(in crate::gui) fn reset_search_and_filter_ui_inputs(ui: &MainWindow) {
    let model = ui.global::<LibraryModel>();
    model.set_search_text(SharedString::new());
    model.set_selected_shape_index(0);
    model.set_selected_gear_index(0);
    model.set_active_tag_filter_name(SharedString::new());
    model.set_recent_import_filter(ModelRc::new(VecModel::from(Vec::<i32>::new())));
    model.set_id_filter_label(SharedString::new());
}

/// Everything the library's first paint reads from the database, gathered by
/// [`read_initial_library_data`] on a worker.
struct InitialLibraryData {
    shape_opts: Vec<String>,
    gear_opts: Vec<String>,
    ranges: Option<AttributeRanges>,
    tag_names: Vec<String>,
    /// A failed `get_total_count` is kept as a failure rather than swallowed into a
    /// plain `0`, which would read back as "the library is empty" rather than "the
    /// count query failed" -- indistinguishable from a genuinely empty database.
    total_count: Result<usize, String>,
}

/// The queries the library's first paint needs, in one pass over `db`.
fn read_initial_library_data(db: &Database) -> InitialLibraryData {
    let mut shape_opts = vec!["All Shapes".to_string()];
    if let Ok(shapes) = db.get_unique_shapes() {
        shape_opts.extend(shapes);
    }
    let mut gear_opts = vec!["All Gears".to_string()];
    if let Ok(gears) = db.get_unique_gears() {
        gear_opts.extend(gears);
    }
    InitialLibraryData {
        shape_opts,
        gear_opts,
        ranges: db.get_attribute_ranges().ok(),
        tag_names: db
            .list_tags()
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.name)
            .collect(),
        total_count: db.get_total_count().map_err(|e| e.to_string()),
    }
}

/// Loads the shape and gear dropdown options and the initial diagram list.
///
/// The queries run on a worker over a read-only connection, and the result is applied on the
/// event loop, so the window can paint first with "Loading library..." in the status line. A
/// newer search or library switch that lands first makes the result stale, and it is dropped.
pub(in crate::gui) fn load_filter_options_and_initial_list(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
) {
    // Also runs when switching back to the local library, whose controls may still hold
    // the remote session's values.
    reset_search_and_filter_ui_inputs(ui);
    // A debounced search still pending from before would bump the sequence after this load
    // captured it and drop the start-up list as stale.
    cancel_pending_searches();
    let seq = bump_search_seq();
    ui.global::<LibraryModel>()
        .set_status_message("Loading library...".into());
    let db = Arc::clone(db);
    let ui_weak = ui.as_weak();
    std::thread::spawn(move || {
        let data = with_read_db(&db, read_initial_library_data);
        // The queued closure holds the vault weakly: a strong clone parked in the event
        // queue would keep the database file open for a window that is already gone.
        let db_weak = Arc::downgrade(&db);
        drop(db);
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            if let Some(db) = db_weak.upgrade() {
                apply_initial_library_data(&ui, &db, data, is_current_search(seq));
            }
        });
    });
}

/// The UI half of [`load_filter_options_and_initial_list`]: dropdown options, range
/// bounds and tag vocabulary first (the list query reads the range filter off `ui`),
/// then the first list query and the status line.
///
/// The options, range bounds and tag vocabulary always land (idempotent, last writer
/// wins). Only the list query and the status line depend on `is_current`: a newer search
/// already owns the list then, and a stale result must not replace it. When not current,
/// the range filters the cutter may already have narrowed are preserved, not reset.
fn apply_initial_library_data(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    data: InitialLibraryData,
    is_current: bool,
) {
    let to_model = |names: Vec<String>| -> ModelRc<SharedString> {
        let names: Vec<SharedString> = names.into_iter().map(Into::into).collect();
        ModelRc::new(VecModel::from(names))
    };
    let library = ui.global::<LibraryModel>();
    library.set_shape_options(to_model(data.shape_opts));
    library.set_gear_options(to_model(data.gear_opts));
    library.set_all_tags(to_model(data.tag_names));
    if let Some(ranges) = &data.ranges {
        if is_current {
            apply_attribute_ranges_to_ui(ui, ranges);
        } else {
            apply_attribute_range_bounds_preserving_filters(ui, ranges);
        }
    }
    if !is_current {
        if library.get_status_message() == "Loading library..." {
            library.set_status_message(SharedString::new());
        }
        return;
    }
    refresh_diagram_list(ui, db, "", "All Shapes", "All Gears");

    match data.total_count {
        Ok(total_count) => {
            library.set_status_message(
                format!("Database loaded: {total_count} diagrams available.").into(),
            );
        }
        Err(e) => {
            warn!("get_total_count failed during initial load: {e}");
            library.set_status_message(
                "Database loaded, but the diagram count is unavailable.".into(),
            );
        }
    }
}

/// Pushes the tag names, alphabetical, into `LibraryModel.all_tags`. The chip filter and
/// the "Add tag..." picker both read it. Call this at startup and after any write that may
/// have created or emptied a tag.
///
/// Plain names, not `{id, name}` pairs: every tag operation takes the name and resolves it
/// in the database, so the Slint side needs only one more `[string]` property.
pub(in crate::gui) fn sync_tag_vocabulary_to_ui(ui: &MainWindow, db: &Arc<Mutex<Database>>) {
    // Own read-only connection: no wait behind a worker that holds the shared lock.
    let tags = with_read_db(db, |db| db.list_tags().unwrap_or_default());
    let names: Vec<SharedString> = tags.into_iter().map(|t| t.name.into()).collect();
    ui.global::<LibraryModel>()
        .set_all_tags(ModelRc::new(VecModel::from(names)));
}

/// Pushes the catalogue's min and max (RI, L/W, volume, facet count) into the range-filter sliders.
///
/// Both the scale (`*_bounds_*`) and the position (`*_filter_*`) are set to the full range, so
/// nothing is filtered yet.
///
/// Called at startup before the first list query, so that query already has correctly
/// scaled, inert range filters. Call it again after anything that may widen the real min
/// and max. A query failure leaves the sliders at their placeholder bounds.
///
/// **`pub`, not `pub(crate)`, on purpose.** A binary that reuses this crate as a library
/// must call this after a bulk change that widens a range. Otherwise its sliders go stale.
///
/// A poisoned `db` lock is recovered, not turned into a panic.
pub fn sync_range_bounds_to_ui(ui: &MainWindow, db: &Arc<Mutex<Database>>) {
    let Some(ranges) = fetch_attribute_ranges(db) else {
        return;
    };
    apply_attribute_ranges_to_ui(ui, &ranges);
}

/// The database read half of [`sync_range_bounds_to_ui`], with no `ui` dependency.
///
/// A caller can run it on a background thread and send only [`apply_attribute_ranges_to_ui`] back
/// to the UI thread, since the query is slow on a large library.
pub fn fetch_attribute_ranges(db: &Arc<Mutex<Database>>) -> Option<AttributeRanges> {
    // Own read-only connection: no wait behind a worker that holds the shared lock.
    with_read_db(db, |db| db.get_attribute_ranges().ok())
}

/// A catalogue range bound (stored as `f64`) as the `f32` a Slint slider property takes.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Slint slider properties are f32; catalog bounds are small values in the normal float range"
)]
const fn to_f32(value: f64) -> f32 {
    value as f32
}

/// The `ui.set_*` half of [`sync_range_bounds_to_ui`]. Sets both the bounds and the filter
/// positions (reset to the full range) from an already-fetched [`AttributeRanges`].
///
/// Used only where a full reset is wanted: the initial load and the range panel's Reset
/// button. Other refreshes use [`apply_attribute_range_bounds_preserving_filters`], which
/// keeps the cutter's narrowed filters.
pub fn apply_attribute_ranges_to_ui(ui: &MainWindow, ranges: &AttributeRanges) {
    ui.global::<LibraryModel>()
        .set_ri_bounds_min(to_f32(ranges.ri.0));
    ui.global::<LibraryModel>()
        .set_ri_bounds_max(to_f32(ranges.ri.1));
    ui.global::<LibraryModel>()
        .set_ri_filter_min(to_f32(ranges.ri.0));
    ui.global::<LibraryModel>()
        .set_ri_filter_max(to_f32(ranges.ri.1));

    ui.global::<LibraryModel>()
        .set_lw_bounds_min(to_f32(ranges.lw_ratio.0));
    ui.global::<LibraryModel>()
        .set_lw_bounds_max(to_f32(ranges.lw_ratio.1));
    ui.global::<LibraryModel>()
        .set_lw_filter_min(to_f32(ranges.lw_ratio.0));
    ui.global::<LibraryModel>()
        .set_lw_filter_max(to_f32(ranges.lw_ratio.1));

    ui.global::<LibraryModel>()
        .set_volume_bounds_min(to_f32(ranges.volume.0));
    ui.global::<LibraryModel>()
        .set_volume_bounds_max(to_f32(ranges.volume.1));
    ui.global::<LibraryModel>()
        .set_volume_filter_min(to_f32(ranges.volume.0));
    ui.global::<LibraryModel>()
        .set_volume_filter_max(to_f32(ranges.volume.1));

    ui.global::<LibraryModel>()
        .set_facets_bounds_min(ranges.facets.0 as f32);
    ui.global::<LibraryModel>()
        .set_facets_bounds_max(ranges.facets.1 as f32);
    ui.global::<LibraryModel>()
        .set_facets_filter_min(ranges.facets.0 as f32);
    ui.global::<LibraryModel>()
        .set_facets_filter_max(ranges.facets.1 as f32);
}

/// Clamps a filter's `current` `(min, max)` into the attribute's new `bounds`. When the
/// bounds widen, an in-range filter value is unchanged. Only a narrowing moves a value, and
/// then only as far as needed to stay valid.
fn clamp_filter_range(current: (f32, f32), bounds: (f32, f32)) -> (f32, f32) {
    let (bounds_min, bounds_max) = bounds;
    let min = current.0.clamp(bounds_min, bounds_max);
    let max = current.1.clamp(bounds_min, bounds_max);
    // Clamping each side independently can invert the pair when the bounds moved past one
    // side of the filter, so collapse it to a single point.
    if min > max { (max, max) } else { (min, max) }
}

/// The counterpart of [`apply_attribute_ranges_to_ui`] for refreshes after a library write.
///
/// It updates the bounds, then clamps each existing `*_filter_*` value into them instead of
/// resetting it, so the cutter's narrowed filters survive an import, rename, delete or metadata
/// save.
pub fn apply_attribute_range_bounds_preserving_filters(ui: &MainWindow, ranges: &AttributeRanges) {
    let model = ui.global::<LibraryModel>();

    let ri_bounds = (to_f32(ranges.ri.0), to_f32(ranges.ri.1));
    model.set_ri_bounds_min(ri_bounds.0);
    model.set_ri_bounds_max(ri_bounds.1);
    let (ri_min, ri_max) = clamp_filter_range(
        (model.get_ri_filter_min(), model.get_ri_filter_max()),
        ri_bounds,
    );
    model.set_ri_filter_min(ri_min);
    model.set_ri_filter_max(ri_max);

    let lw_bounds = (to_f32(ranges.lw_ratio.0), to_f32(ranges.lw_ratio.1));
    model.set_lw_bounds_min(lw_bounds.0);
    model.set_lw_bounds_max(lw_bounds.1);
    let (lw_min, lw_max) = clamp_filter_range(
        (model.get_lw_filter_min(), model.get_lw_filter_max()),
        lw_bounds,
    );
    model.set_lw_filter_min(lw_min);
    model.set_lw_filter_max(lw_max);

    let volume_bounds = (to_f32(ranges.volume.0), to_f32(ranges.volume.1));
    model.set_volume_bounds_min(volume_bounds.0);
    model.set_volume_bounds_max(volume_bounds.1);
    let (volume_min, volume_max) = clamp_filter_range(
        (model.get_volume_filter_min(), model.get_volume_filter_max()),
        volume_bounds,
    );
    model.set_volume_filter_min(volume_min);
    model.set_volume_filter_max(volume_max);

    let facets_bounds = (ranges.facets.0 as f32, ranges.facets.1 as f32);
    model.set_facets_bounds_min(facets_bounds.0);
    model.set_facets_bounds_max(facets_bounds.1);
    let (facets_min, facets_max) = clamp_filter_range(
        (model.get_facets_filter_min(), model.get_facets_filter_max()),
        facets_bounds,
    );
    model.set_facets_filter_min(facets_min);
    model.set_facets_filter_max(facets_max);
}

/// Clears the batch-import restriction (the "just-imported designs" list) in
/// `LibraryModel.recent_import_filter`. Cheap when no restriction is set.
fn clear_recent_import_filter(ui: &MainWindow) {
    let model = ui.global::<LibraryModel>();
    model.set_recent_import_filter(ModelRc::new(VecModel::from(Vec::<i32>::new())));
    model.set_id_filter_label("".into());
}

/// The Shape drop-down's current choice, the way the list refresh takes it.
fn selected_shape(ui: &MainWindow) -> SharedString {
    let library = ui.global::<LibraryModel>();
    usize::try_from(library.get_selected_shape_index())
        .ok()
        .and_then(|index| library.get_shape_options().row_data(index))
        .unwrap_or_default()
}

/// The Gear drop-down's current choice, the way the list refresh takes it.
fn selected_gear(ui: &MainWindow) -> SharedString {
    let library = ui.global::<LibraryModel>();
    usize::try_from(library.get_selected_gear_index())
        .ok()
        .and_then(|index| library.get_gear_options().row_data(index))
        .unwrap_or_default()
}

/// Wires the search-text, shape-filter and gear-filter callbacks that re-run the list query.
///
/// The handlers call [`refresh_diagram_list_via_source`], which dispatches on the active
/// library source.
///
/// Each handler first clears the batch-import restriction (see
/// `clear_recent_import_filter`), so that view ends with the refresh that follows it.
pub(in crate::gui) fn setup_search_and_filter_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    // Whether a search or a filter narrowed the list after the last change, shared by the
    // four handlers: the tutorials wait for the moment the last one goes off.
    let memory = Rc::new(NarrowingMemory::default());

    let db_search = Arc::clone(db);
    let source_search = Arc::clone(source);
    let ui_weak_search = ui.as_weak();
    let memory_search = Rc::clone(&memory);
    ui.global::<LibraryModel>()
        .on_search_changed(move |text: SharedString| {
            if let Some(ui) = ui_weak_search.upgrade() {
                clear_recent_import_filter(&ui);
                let shape = selected_shape(&ui);
                let gear = selected_gear(&ui);

                refresh_diagram_list_via_source_debounced(
                    &ui,
                    &db_search,
                    &source_search,
                    &text,
                    &shape,
                    &gear,
                );
                // A tutorial step may wait for the search box to hold text, or to be empty.
                raise(&ui, search_event(&text));
                report_if_filters_went_off(&ui, &memory_search, &text, &shape, &gear);
            }
        });

    let db_shape = Arc::clone(db);
    let source_shape = Arc::clone(source);
    let ui_weak_shape = ui.as_weak();
    let memory_shape = Rc::clone(&memory);
    ui.global::<LibraryModel>()
        .on_filter_shape_changed(move |shape: SharedString| {
            if let Some(ui) = ui_weak_shape.upgrade() {
                clear_recent_import_filter(&ui);
                let search = ui.global::<LibraryModel>().get_search_text();
                let gear = selected_gear(&ui);

                refresh_diagram_list_via_source(
                    &ui,
                    &db_shape,
                    &source_shape,
                    &search,
                    &shape,
                    &gear,
                );
                // A tutorial step may wait for a filter to change.
                raise(&ui, events::LIBRARY_FILTERED);
                report_if_filters_went_off(&ui, &memory_shape, &search, &shape, &gear);
            }
        });

    let db_gear = Arc::clone(db);
    let source_gear = Arc::clone(source);
    let ui_weak_gear = ui.as_weak();
    let memory_gear = Rc::clone(&memory);
    ui.global::<LibraryModel>()
        .on_filter_gear_changed(move |gear: SharedString| {
            if let Some(ui) = ui_weak_gear.upgrade() {
                clear_recent_import_filter(&ui);
                let search = ui.global::<LibraryModel>().get_search_text();
                let shape = selected_shape(&ui);

                refresh_diagram_list_via_source(
                    &ui,
                    &db_gear,
                    &source_gear,
                    &search,
                    &shape,
                    &gear,
                );
                raise(&ui, events::LIBRARY_FILTERED);
                report_if_filters_went_off(&ui, &memory_gear, &search, &shape, &gear);
            }
        });

    // Fired on every range-slider drag tick and by the panel's Reset button. The list
    // query reads the range values from `ui` itself, so only the other filters are passed.
    let db_range = Arc::clone(db);
    let source_range = Arc::clone(source);
    let ui_weak_range = ui.as_weak();
    ui.global::<LibraryModel>().on_filters_changed(move || {
        if let Some(ui) = ui_weak_range.upgrade() {
            clear_recent_import_filter(&ui);
            let search = ui.global::<LibraryModel>().get_search_text();
            let shape = selected_shape(&ui);
            let gear = selected_gear(&ui);

            refresh_diagram_list_via_source(&ui, &db_range, &source_range, &search, &shape, &gear);
            // The range sliders, the Reset button and the Sort order all end here.
            raise(&ui, events::LIBRARY_FILTERED);
            report_if_filters_went_off(&ui, &memory, &search, &shape, &gear);
        }
    });
}

/// Reports `LIBRARY_FILTERS_RESET` to a running tutorial when this change removed the last
/// narrowing. Changing a filter or sorting the list is not a reset.
fn report_if_filters_went_off(
    ui: &MainWindow,
    memory: &NarrowingMemory,
    search: &str,
    shape: &str,
    gear: &str,
) {
    if memory.went_off(library_is_narrowed(ui, search, shape, gear)) {
        raise(ui, events::LIBRARY_FILTERS_RESET);
    }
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

thread_local! {
    /// The one timer of that rest: every selection restarts it.
    static SELECTION_REST_TIMER: Timer = Timer::default();
}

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
    let ui_weak = ui.as_weak();
    SELECTION_REST_TIMER.with(|timer| {
        timer.start(TimerMode::SingleShot, SELECTION_REST, move || {
            if let Some(ui) = ui_weak.upgrade()
                && ui.global::<LibraryModel>().get_selected_entry_id() == entry_id
            {
                crate::gui::editor::open_selection_if_safe(&ui);
            }
        });
    });
}

/// Drops a selection that has not rested yet: nothing opens for it ([`schedule_open_for_editing`]).
///
/// The editor calls it when an explicit load starts (Load Selected, the Rough Planner's "Open in
/// Editor") and when a design the cutter asked for lands (New Design, Open, the restore prompt:
/// `editor::landing::design_landed`), so the row selected just before is not judged against the
/// design that load brings. A selection made afterwards schedules its own rest again.
pub(in crate::gui) fn cancel_open_for_editing() {
    SELECTION_REST_TIMER.with(Timer::stop);
}

/// `ViewportModel.view_only_reason` for a design the loader could not open.
const VIEW_ONLY_CANNOT_OPEN: i32 = 3;

/// Wires the diagram-selection, open-URL and file-export callbacks.
///
/// Selection and export dispatch on `source`, so a design picked from a remote library is
/// looked up in that library, never the local database. A remote entry id and a local row id
/// are independent. Opening the URL needs no dispatch, since it acts only on the URL already
/// in `current_detail`.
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
    ui.global::<LibraryModel>()
        .on_select_diagram(move |id: i32| {
            if let Some(ui) = ui_weak_select.upgrade() {
                load_diagram_detail_via_source(
                    &ui,
                    &db_select,
                    &source_select,
                    &render_ctx_select,
                    i64::from(id),
                    &preview_state_select,
                );
                // A tutorial step may wait for a design to be selected.
                raise(&ui, events::LIBRARY_DESIGN_SELECTED);
                // The solid layer shown: redraw now, so the previous design does not stay on
                // screen. The planes resolve asynchronously and redraw again when they land.
                // Harmless if superseded: the solid preview keeps only the last request.
                if shows_solid_layer(ui.global::<SolidPreviewModel>().get_view_mode()) {
                    let ctx = render_ctx_select
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    resubmit_at_current_pose(&ui, &ctx, &preview_state_select);
                }
                // A remote row's selection lands with its reply, which schedules its own open
                // (see `schedule_open_for_editing`'s caller in `detail::remote_load`).
                let is_local = source_select
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .worker()
                    .is_none();
                if is_local {
                    schedule_open_for_editing(&ui, id);
                }
            }
        });

    // The link is catalogue data (a remote library can supply it), so it only ever
    // goes through `open_external_url`: http/https only, handed to the opener as a
    // single argument and never through a shell.
    let ui_weak_url = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_open_diagram_url(move |url: SharedString| {
            if let Err(message) = open_external_url(&url)
                && let Some(ui) = ui_weak_url.upgrade()
            {
                show_toast(&ui, &message, "error");
            }
        });

    let db_export = Arc::clone(db);
    let source_export = Arc::clone(source);
    let ui_weak_export = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_export_file(move |file_name: SharedString| {
            if let Some(ui) = ui_weak_export.upgrade() {
                let entry_id = ui.global::<LibraryModel>().get_selected_entry_id();
                if entry_id >= 0 {
                    export_diagram_file_via_source(
                        &ui,
                        &db_export,
                        &source_export,
                        i64::from(entry_id),
                        &file_name,
                    );
                } else {
                    show_toast(&ui, "No diagram selected for export.", "error");
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::clamp_filter_range;

    #[test]
    fn clamp_filter_range_leaves_an_already_inside_filter_untouched() {
        // The common case: an import widened the catalogue's own bounds,
        // but the cutter's existing filter is still inside them and must not move.
        assert_eq!(clamp_filter_range((1.5, 2.0), (1.3, 2.9)), (1.5, 2.0));
    }

    #[test]
    fn clamp_filter_range_pulls_an_out_of_range_bound_back_in() {
        assert_eq!(clamp_filter_range((1.0, 3.5), (1.3, 2.9)), (1.3, 2.9));
    }

    #[test]
    fn clamp_filter_range_never_produces_an_inverted_min_max() {
        // Both `min` and `max` sit above the new (narrowed) bounds -- clamping each
        // independently would otherwise leave `min == max == bounds_max`, which is
        // still valid, not inverted; this exercises the one case that COULD invert
        // (`min` clamped up past an already-clamped `max`).
        assert_eq!(clamp_filter_range((5.0, 6.0), (1.0, 2.0)), (2.0, 2.0));
    }
}
