//! The browser design library's screen (`ui/library/*.slint`, state in `LibraryModel`).
//!
//! The store is `crate::storage::library` (`IndexedDB`); what the screen shows and what its
//! buttons do is `pleochroma_web_core::library_view`, tested natively. This module is the glue:
//!
//! - [`open_library`] / [`reload`] / [`rebuild`]: read the entries, run the query, push the
//!   combos, the rows and the detail pane. The rows are the first [`PAGE_SIZE`] matches.
//! - Thumbnails are cached PNGs ([`thumbs`]); a row without a decoded one asks for the batch it
//!   is missing once, and draws "No Preview" until it arrives.
//! - [`detail`]: the selected design (edit, open, export, delete).
//! - [`import`]: Import Designs and Save to Library -- parse, measure, store, thumbnail.
//! - [`show_ids`], [`toggle_planner_excluded`], [`listing`], [`current_query`] and
//!   [`ensure_loaded`]: the Rough Planner's library glue -- showing its result ids in the
//!   library and toggling a design's exclusion from planning.
//!
//! Nothing here touches the autosave; a failed library call is a notice and the open design is
//! never affected.

pub mod detail;
pub mod generation;
mod import;
pub mod thumbs;

pub use import::add_open_design;

use crate::{
    AppWindow, LibraryModel, LibraryRow,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    platform,
    storage::{LocalFuture, library},
};
use pleochroma_editor::{
    guide::viewing_events as events,
    rough_planner::exclusions::{self, Change},
};
use pleochroma_vault::local::search::SearchRecord;
use pleochroma_web_core::{
    library_record::{LibraryEntry, StorageEstimate},
    library_view::{
        FilterOptions, LibraryQuery, LibrarySort, PAGE_SIZE, QueryResult, combo_index, combo_items,
        combo_value, filter_options, row_text, run_query_in, search_records, selected_row, storage_line,
    },
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
};

/// What the screen knows between calls.
#[derive(Default)]
struct State {
    /// Every readable entry, as last read from the store.
    entries: Vec<LibraryEntry>,
    /// What the search reads of each entry, in the same order; made again by [`rebuild`] when
    /// the entries change, so a keystroke does not map every entry again.
    records: Vec<SearchRecord>,
    /// Stored records this build could not read (shown in the storage line).
    unreadable: usize,
    /// What the filter combos offer.
    options: FilterOptions,
    /// The entries the query matched.
    result: QueryResult,
    /// How many of `result.indexes` the list draws.
    shown: usize,
    /// The selected design's id.
    selected: Option<String>,
    /// What the browser said about its storage.
    estimate: Option<StorageEstimate>,
    /// Why the browser cannot keep a library, if it cannot.
    problem: Option<String>,
    /// Thumbnails being fetched right now.
    fetching: HashSet<String>,
    /// The query the list was last run with (what a tutorial's events compare against).
    last_query: LibraryQuery,
    /// Whether the store has been read into `entries` and `records`.
    loaded: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    /// Decoded thumbnails by design id; `None` is "looked, there is none".
    static THUMBS: RefCell<HashMap<String, Option<Image>>> = RefCell::new(HashMap::new());
}

/// Runs `f` on the screen's state (never across an `.await`).
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

/// Forgets the cached picture of `design_id` (its design was replaced or deleted).
fn forget_thumb(design_id: &str) {
    THUMBS.with_borrow_mut(|cache| {
        cache.remove(design_id);
    });
}

/// The first entry of the shape filter list: it names the list.
const SHAPE_ALL_LABEL: &str = "All Shapes";
/// The first entry of the gear filter list: it names the list.
const GEAR_ALL_LABEL: &str = "All Gears";
/// The first entry of the tag filter list: it names the list.
const TAG_ALL_LABEL: &str = "All Tags";

/// A model of strings for a combo.
fn string_model(items: Vec<String>) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = items.into_iter().map(SharedString::from).collect();
    Rc::new(VecModel::from(items)).into()
}

/// A combo index from a position, `0` (no filter) if it does not fit.
fn index_of(position: usize) -> i32 {
    i32::try_from(position).unwrap_or(0)
}

/// Waits one browser task, so a status line set before it is painted before long work starts.
fn next_turn() -> LocalFuture<'static, ()> {
    let turn = platform::delay(0);
    Box::pin(async move {
        // A timer that fails only shortens the pause.
        let _ = turn.await;
    })
}

/// Shows (`Some`) or clears (`None`) the busy line under the title.
fn set_busy(ctx: &Ctx, text: Option<&str>) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<LibraryModel>();
    generation::busy_changed();
    model.set_busy(text.is_some());
    model.set_busy_text(text.unwrap_or_default().into());
}

/// The query the search bar and filters hold now; `id_filter` is the Rough Planner's id
/// restriction, which the controls do not edit.
fn read_query(
    model: &LibraryModel<'_>,
    options: &FilterOptions,
    id_filter: Option<&[i64]>,
) -> LibraryQuery {
    LibraryQuery {
        text: model.get_search_text().to_string(),
        shape: combo_value(&options.shapes, model.get_shape_index()),
        gear: combo_value(&options.gears, model.get_gear_index()),
        tag: combo_value(&options.tags, model.get_tag_index()),
        concave_only: model.get_concave_only(),
        show_ignored: model.get_show_ignored(),
        sort: LibrarySort::from_index(model.get_sort_index()),
        id_filter: id_filter.map(<[i64]>::to_vec),
    }
}

/// Whether the search box, a filter or the Rough Planner's id filter narrows the list now:
/// what the tutorial's "Put everything back" step waits for through the guide's
/// `library_narrowed` fact.
#[must_use]
pub fn is_narrowed() -> bool {
    with_state(|state| pleochroma_web_core::guide_events::library_is_narrowed(&state.last_query))
}

/// The entries and their search records as the library screen holds them, for the Rough
/// Planner's candidate resolution (`pleochroma_web_core::planner_library::candidate_ids`).
#[must_use]
pub fn listing() -> (Vec<LibraryEntry>, Vec<SearchRecord>) {
    with_state(|state| (state.entries.clone(), state.records.clone()))
}

/// The query the library list was last run with: the search box, the filters and the id
/// filter. The Rough Planner's "Current Filter" plans these designs.
#[must_use]
pub fn current_query() -> LibraryQuery {
    with_state(|state| state.last_query.clone())
}

/// Whether the library holds the entry `entry_id` (the Rough Planner's result rows draw a
/// design the library no longer holds as deleted).
#[must_use]
pub fn has_entry(entry_id: i64) -> bool {
    with_state(|state| state.entries.iter().any(|entry| entry.item.id == entry_id))
}

/// Reads the library store when the screen has not read it yet, then calls `done`; a listing
/// already read is answered at once. The Rough Planner shows "Loading the library..." until
/// it answers.
pub fn ensure_loaded(ctx: &Ctx, done: impl FnOnce() + 'static) {
    if with_state(|state| state.loaded) {
        done();
        return;
    }
    let ctx = ctx.clone();
    platform::spawn_local(async move {
        if reload(&ctx).await {
            done();
        } else {
            generation::wait(Box::new(done));
        }
    });
}

/// Takes `list`, read from the store as `read`, as the library's entries and redraws: the
/// Rough Planner reads the store itself and then draws from the same entries. A list that a
/// change or a newer one overtook is dropped.
pub fn adopt(ctx: &Ctx, read: generation::Read, list: library::EntryList) {
    if !generation::may_publish(read) || generation::outdated_by_change(read) {
        return;
    }
    with_state(|state| {
        state.entries = list.entries;
        state.unreadable = list.unreadable;
        state.problem = None;
        state.loaded = true;
    });
    rebuild(ctx);
    settle(ctx, read);
}

/// The screen shows the answer of `read`: clears the loading line it answers and lets those
/// waiting for a listing go on.
fn settle(ctx: &Ctx, read: generation::Read) {
    if generation::shown(read) {
        set_busy(ctx, None);
    }
    for done in generation::take_waiting() {
        done();
    }
}

/// A read of another screen failed or was dropped. A load of the library that it overtook
/// may have left its own failure to it, so the library reads once more.
pub fn read_failed(ctx: &Ctx) {
    if generation::is_loading() {
        let ctx = ctx.clone();
        platform::spawn_local(async move {
            reload(&ctx).await;
        });
    }
}

/// The store took an edit of one entry: it replaces the held one and the screen is redrawn.
pub fn entry_stored(ctx: &Ctx, updated: LibraryEntry) {
    generation::committed();
    with_state(|state| {
        if let Some(slot) = state
            .entries
            .iter_mut()
            .find(|entry| entry.design_id == updated.design_id)
        {
            *slot = updated;
        }
    });
    rebuild(ctx);
}

/// The rows to draw and the ids whose thumbnails were never looked up.
fn build_rows() -> (Vec<LibraryRow>, Vec<String>) {
    STATE.with_borrow(|state| {
        THUMBS.with_borrow(|cache| {
            let mut missing = Vec::new();
            let rows = state
                .result
                .indexes
                .iter()
                .take(state.shown)
                .filter_map(|&at| state.entries.get(at))
                .map(|entry| {
                    let text = row_text(entry);
                    let cached = cache.get(&entry.design_id);
                    if cached.is_none() {
                        missing.push(entry.design_id.clone());
                    }
                    let thumb = cached.cloned().flatten();
                    LibraryRow {
                        id: entry.design_id.as_str().into(),
                        title: text.title.into(),
                        subtitle: text.subtitle.into(),
                        tags: text.tags.into(),
                        has_thumb: thumb.is_some(),
                        thumb: thumb.unwrap_or_default(),
                        ignored: entry.item.ignored,
                        selected: state.selected.as_deref() == Some(entry.design_id.as_str()),
                    }
                })
                .collect::<Vec<_>>();
            (rows, missing)
        })
    })
}

/// Draws the list from the state; asks for the thumbnails it lacks.
fn push_rows(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (rows, missing) = build_rows();
    let shown: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    let at = STATE.with_borrow(|state| selected_row(&shown, state.selected.as_deref()));
    let model = ui.global::<LibraryModel>();
    model.set_rows(ModelRc::new(VecModel::from(rows)));
    model.set_selected_row(at);
    if !missing.is_empty() {
        fetch_thumbs(ctx, missing);
    }
}

/// Reads the cached pictures of `ids` once and redraws.
fn fetch_thumbs(ctx: &Ctx, ids: Vec<String>) {
    let ids: Vec<String> = with_state(|state| {
        ids.into_iter()
            .filter(|id| state.fetching.insert(id.clone()))
            .collect()
    });
    if ids.is_empty() {
        return;
    }
    let ctx = ctx.clone();
    platform::spawn_local(async move {
        let found = library::get_thumbnails(&ids).await.unwrap_or_default();
        THUMBS.with_borrow_mut(|cache| {
            for id in &ids {
                cache.insert(id.clone(), None);
            }
            for (id, thumbnail) in found {
                if let Some(image) = thumbs::decode_png(&thumbnail.png) {
                    cache.insert(id, Some(image));
                }
            }
        });
        with_state(|state| {
            for id in &ids {
                state.fetching.remove(id);
            }
        });
        push_rows(&ctx);
        detail::push_thumb(&ctx);
    });
}

/// The storage line, the list line and the "Show More" / empty-list flags.
fn push_status(ui: &AppWindow) {
    let (storage, list, more, is_empty) = STATE.with_borrow(|state| {
        let total = state.result.total;
        let list = if state.entries.is_empty() {
            String::new()
        } else if state.shown < total {
            format!("Showing {} of {total} matching designs", state.shown)
        } else if total == 1 {
            "1 matching design".to_owned()
        } else {
            format!("{total} matching designs")
        };
        (
            storage_line(state.entries.len(), state.unreadable, state.estimate),
            list,
            state.shown < state.result.indexes.len(),
            state.entries.is_empty(),
        )
    });
    let model = ui.global::<LibraryModel>();
    model.set_storage_text(storage.into());
    model.set_list_text(list.into());
    model.set_more(more);
    model.set_is_empty(is_empty);
}

/// Pushes why the library is unavailable, or that it is available.
fn push_availability(ui: &AppWindow) {
    let problem = with_state(|state| state.problem.clone());
    let model = ui.global::<LibraryModel>();
    model.set_available(problem.is_none());
    model.set_unavailable_text(problem.unwrap_or_default().into());
}

/// Redraws everything from the entries held: combos (keeping the values chosen), the query,
/// the status, the rows and the detail pane.
fn rebuild(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<LibraryModel>();
    let previous = with_state(|state| {
        read_query(
            &model,
            &state.options,
            state.last_query.id_filter.as_deref(),
        )
    });
    let options = with_state(|state| {
        state.options = filter_options(&state.entries);
        let selected_gone = state
            .selected
            .as_ref()
            .is_some_and(|id| !state.entries.iter().any(|e| &e.design_id == id));
        if selected_gone {
            state.selected = None;
        }
        state.records = search_records(&state.entries);
        state.result = run_query_in(&state.records, &previous);
        state.shown = state.result.indexes.len().min(PAGE_SIZE);
        state.last_query = previous.clone();
        state.options.clone()
    });
    model.set_shape_options(string_model(combo_items(&options.shapes, SHAPE_ALL_LABEL)));
    model.set_shape_index(index_of(combo_index(&options.shapes, &previous.shape)));
    model.set_gear_options(string_model(combo_items(&options.gears, GEAR_ALL_LABEL)));
    model.set_gear_index(index_of(combo_index(&options.gears, &previous.gear)));
    model.set_tag_options(string_model(combo_items(&options.tags, TAG_ALL_LABEL)));
    model.set_tag_index(index_of(combo_index(&options.tags, &previous.tag)));
    push_availability(&ui);
    push_status(&ui);
    push_rows(ctx);
    detail::push_selection(ctx);
    // An unreadable store clears the list; the planner keeps what it knew.
    let held = with_state(|state| state.loaded.then(|| state.entries.clone()));
    if let Some(entries) = held {
        crate::planner::library_changed(ctx, &entries);
    }
}

/// Search text, a combo or a chip changed: runs the query again.
fn query_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<LibraryModel>();
    let query = with_state(|state| {
        read_query(
            &model,
            &state.options,
            state.last_query.id_filter.as_deref(),
        )
    });
    let before = with_state(|state| {
        state.result = run_query_in(&state.records, &query);
        state.shown = state.result.indexes.len().min(PAGE_SIZE);
        std::mem::replace(&mut state.last_query, query.clone())
    });
    push_status(&ui);
    push_rows(ctx);
    // A tutorial step may wait for a search, a filter or a reset (state, not "something changed").
    for name in pleochroma_web_core::guide_events::library_events(&before, &query) {
        crate::editor::guide::raise(ctx, name);
    }
}

/// Shows only the designs `ids` in the library under the banner `label` (the Rough Planner's
/// "Show in Library" link): sets the query's id filter and the banner, opens the library and
/// runs the query. The library's own search and filters still apply on top of the ids.
pub fn show_ids(ctx: &Ctx, ids: Vec<i64>, label: String) {
    with_state(|state| {
        state.last_query.id_filter = Some(ids);
    });
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<LibraryModel>()
            .set_id_filter_label(label.into());
    }
    open_library(ctx);
    query_changed(ctx);
}

/// Selects the design of library entry `entry_id` in the library list and opens the library
/// (the Rough Planner's design-name link and its row menu's Show in Library).
pub fn select_entry(ctx: &Ctx, entry_id: i64) {
    let Some(design_id) = with_state(|state| {
        state
            .entries
            .iter()
            .find(|entry| entry.item.id == entry_id)
            .map(|entry| entry.design_id.clone())
    }) else {
        return;
    };
    select(ctx, &design_id);
    open_library(ctx);
}

/// Clears the Rough Planner's id filter and its banner, and shows the library again.
fn clear_id_filter(ctx: &Ctx) {
    with_state(|state| {
        state.last_query.id_filter = None;
    });
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<LibraryModel>().set_id_filter_label("".into());
    }
    query_changed(ctx);
}

/// Excludes the selected design from the Rough Planner's candidates, or restores it, then
/// redraws the row and says what changed in the shared planner wording.
fn toggle_planner_excluded(ctx: &Ctx) {
    let Some(entry) = with_state(|state| {
        let id = state.selected.as_ref()?;
        state
            .entries
            .iter()
            .find(|entry| &entry.design_id == id)
            .cloned()
    }) else {
        return;
    };
    let excluded = !entry.planner_excluded;
    let change = Change::One {
        id: entry.item.id,
        before: entry.item.title,
        excluded,
    };
    let ctx = ctx.clone();
    library::set_planner_excluded(entry.design_id, excluded, move |result| match result {
        Ok(Some(updated)) => {
            let listed = BTreeMap::from([(updated.item.id, updated.item.title.clone())]);
            entry_stored(&ctx, updated);
            notify(
                &ctx,
                MessageKind::Success,
                &exclusions::change_message(&change, &listed),
            );
        }
        Ok(None) => notify(
            &ctx,
            MessageKind::Error,
            "That design is no longer in the library.",
        ),
        Err(error) => notify(&ctx, MessageKind::Error, &error.user_text()),
    });
}

/// The list's "Show More".
fn show_more(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_state(|state| {
        state.shown = (state.shown + PAGE_SIZE).min(state.result.indexes.len());
    });
    push_status(&ui);
    push_rows(ctx);
}

/// Selects the design `id` (the empty id clears the selection).
fn select(ctx: &Ctx, id: &str) {
    with_state(|state| {
        state.selected = (!id.is_empty() && state.entries.iter().any(|e| e.design_id == id))
            .then(|| id.to_owned());
    });
    let chosen = with_state(|state| state.selected.is_some());
    detail::push_selection(ctx);
    push_rows(ctx);
    // A tutorial step may wait for a design to be selected (each click, as on the desktop).
    if chosen {
        crate::editor::guide::raise(ctx, events::LIBRARY_DESIGN_SELECTED);
    }
}

/// Reads the store and redraws. A library the browser cannot keep is said so on the screen.
///
/// `false` when the read failed while a newer one was under way, which then answers.
fn reload(ctx: &Ctx) -> LocalFuture<'_, bool> {
    Box::pin(async move {
        let mut read = generation::begin_read();
        generation::owns_busy_line(read);
        loop {
            let asked = generation::begin_estimate();
            let listed = library::list_entries().await;
            let estimate = library::storage_estimate().await.ok();
            // The storage figure is its own reading: it does not depend on the list.
            if generation::is_newest_estimate(asked) {
                with_state(|state| state.estimate = estimate);
                if let Some(ui) = ctx.ui.upgrade() {
                    push_status(&ui);
                }
            }
            if !generation::may_publish(read) {
                return true;
            }
            if generation::outdated_by_change(read) {
                read = generation::begin_read();
                continue;
            }
            match listed {
                Ok(list) => with_state(|state| {
                    state.entries = list.entries;
                    state.unreadable = list.unreadable;
                    state.problem = None;
                    state.loaded = true;
                }),
                Err(_) if !generation::is_newest(read) => return false,
                Err(error) => with_state(|state| {
                    state.entries.clear();
                    state.unreadable = 0;
                    state.estimate = None;
                    state.problem = Some(error.user_text());
                    state.loaded = false;
                }),
            }
            rebuild(ctx);
            settle(ctx, read);
            return true;
        }
    })
}

/// Opens the screen and reads the library.
fn open_library(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    ui.global::<LibraryModel>().set_open(true);
    set_busy(ctx, Some("Loading the library..."));
    let ctx = ctx.clone();
    platform::spawn_local(async move {
        reload(&ctx).await;
    });
}

/// Closes the screen.
fn close(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<LibraryModel>().set_open(false);
    }
}

/// Redraws the screen from the store if it is open (a save or import finished elsewhere).
fn refresh_if_open(ctx: &Ctx) {
    let open = ctx
        .ui
        .upgrade()
        .is_some_and(|ui| ui.global::<LibraryModel>().get_open());
    if open {
        let ctx = ctx.clone();
        platform::spawn_local(async move {
            reload(&ctx).await;
        });
    }
}

/// A notice in the toast.
fn notify(ctx: &Ctx, kind: MessageKind, text: &str) {
    show_message(ctx, kind, text);
}

/// Registers the library's callbacks and tells the tutorials whether a library exists.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<LibraryModel>();
    model.set_sort_options(string_model(
        LibrarySort::ALL
            .iter()
            .map(|sort| sort.label().to_owned())
            .collect(),
    ));
    let c = ctx.clone();
    model.on_open_library(move || open_library(&c));
    let c = ctx.clone();
    model.on_close(move || close(&c));
    let c = ctx.clone();
    model.on_import_files(move || {
        let inner = c.clone();
        crate::io::picker::pick_design_files(&c, move |files| import::import_files(&inner, files));
    });
    let c = ctx.clone();
    model.on_save_current(move || {
        if crate::editor::settle_typed(&c) {
            crate::io::save::save_to_library(&c);
        }
    });
    let c = ctx.clone();
    model.on_query_changed(move || query_changed(&c));
    let c = ctx.clone();
    model.on_show_more(move || show_more(&c));
    let c = ctx.clone();
    model.on_select(move |id| select(&c, &id));
    let c = ctx.clone();
    model.on_open_selected(move || detail::open_selected(&c));
    let c = ctx.clone();
    model.on_export_selected(move || detail::export_selected(&c));
    let c = ctx.clone();
    model.on_delete_selected(move || detail::delete_selected(&c));
    let c = ctx.clone();
    model.on_apply_detail(move || detail::apply_detail(&c));
    let c = ctx.clone();
    model.on_revert_detail(move || detail::push_selection(&c));
    let c = ctx.clone();
    model.on_clear_id_filter(move || clear_id_filter(&c));
    let c = ctx.clone();
    model.on_toggle_planner_excluded(move || toggle_planner_excluded(&c));

    // Is this browser able to keep a library? The tutorials offer the library lessons only if so.
    let c = ctx.clone();
    platform::spawn_local(async move {
        match library::probe().await {
            Ok(()) => {
                crate::editor::guide::set_library_available(&c, true);
                crate::render::design_lighting::refresh(&c);
            }
            Err(error) => {
                with_state(|state| state.problem = Some(error.user_text()));
                if let Some(ui) = c.ui.upgrade() {
                    push_availability(&ui);
                }
            }
        }
    });
}
