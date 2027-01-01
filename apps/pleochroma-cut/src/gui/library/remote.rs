//! Wiring for switching the browsed library source (`switch_library_source`) and for the
//! pull-mirror sync (`start_mirror_sync`/`cancel_mirror_sync`).
//!
//! The decisions about local or remote and about mirroring live in `bridge::library`. This
//! module is the Slint-callback glue: blocking calls run on a named worker thread, and
//! results return through `Weak::upgrade_in_event_loop`. A running sync's handle is kept on the
//! UI thread so a later "Cancel" click can reach it.

mod open_design;

pub(in crate::gui) use open_design::{ShownVersion, read_remote_entry};

#[cfg(test)]
pub(in crate::gui) use open_design::fake_remote;

use crate::{
    LibraryModel, MainWindow, RemoteWorkerModel,
    bridge::{
        export_thread::RemoteUnavailable,
        library::{
            client::{self as library_client, LibraryClientError, LibrarySession},
            mirror::{
                self as library_mirror, MirrorEnd, MirrorHandle, MirrorOutcome, MirrorProgress,
            },
            source::LibrarySource,
        },
    },
    gui::{
        background::{Lost, run_in_background},
        library::{
            diagram_list::choices::{self, FilterChoices, Filters, with_all},
            search::{self, SearchRequest, bump_search_seq},
            status::{self, ListState},
        },
        messages::MessageKind,
        model_sync::set_options,
        show_toast,
        thread_start::{refusal_sentence, start_thread},
    },
    settings::{SettingsPersister, WorkerSettings},
};
use pleochroma_library_mirror::{
    Failure, LibraryTransport, MirrorCounts,
    browse::{self, BrowseError, RemoteFilterOptions},
};
use pleochroma_net::library::AttributeRangesWire;
use pleochroma_vault::{db::sqlite::Database, model::filter::AttributeRanges};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::RefCell,
    fmt::Display,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// Said when the coordinator answers and serves no library.
const NO_SHARED_LIBRARY: &str = "The coordinator answered, but it shares no design library. The \
                                 library shown stays as it was.";

/// The start-up line of a remote library: what works with the local library only.
const REMOTE_START_LINE: &str = "My Designs Only and the filter for just imported designs work \
                                 with the local library only.";

/// Wires the pills "Local" and "Remote" of the row "Library" in the Remote Coordinator
/// dialog (see `remote_worker_dialog.slint`).
///
/// Switching to a worker first probes it on a background thread (handshake only). The
/// source becomes [`LibrarySource::Remote`], and the badge and the worker's filters and list
/// load, only when the probe succeeds and the worker advertises library capacity
/// (`ConnectionInfo::services`). Otherwise a toast explains why and the viewer stays on its
/// current library, never in a half-switched state. A pick of the library that is shown ends a
/// running probe and changes nothing else.
///
/// Also wires `LibraryModel.reload`, which reads the shown library again.
pub fn setup_library_source_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let db_switch = Arc::clone(db);
    let source_switch = Arc::clone(source);
    let settings_switch = settings_store.clone();
    let ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>().on_switch_library_source(move |idx: i32| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };

        let model = ui.global::<LibraryModel>();
        let probe_request = model.get_source_probe_request().wrapping_add(1);
        model.set_source_probe_request(probe_request);
        model.set_source_probe_busy(false);

        // Any non-negative index is the one remote endpoint (only one can be configured).
        let (endpoint_revision, endpoint) = settings_switch.remote_snapshot();
        let wanted = if idx < 0 {
            LibrarySource::Local
        } else if let Some(endpoint) = endpoint {
            LibrarySource::Remote(endpoint.connection)
        } else {
            show_toast(
                &ui,
                &RemoteUnavailable::NoWorkerConfigured.message(),
                MessageKind::Error,
            );
            return;
        };
        if is_shown(&source_switch, &wanted) {
            return;
        }
        match wanted {
            LibrarySource::Local => browse_local(&ui, &db_switch, &source_switch),
            LibrarySource::Remote(worker) => probe_remote(
                &ui,
                &source_switch,
                &settings_switch,
                worker,
                (probe_request, endpoint_revision),
            ),
        }
    });
    setup_reload_callback(ui, db, source);
}

/// Wires `LibraryModel.reload`: the shown library is read again, search and filters stay.
fn setup_reload_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let db = Arc::clone(db);
    let source = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<LibraryModel>().on_reload(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let current = source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match current {
            LibrarySource::Local => {
                crate::gui::library::local::refresh_after_library_change(&ui, &db, &source);
            }
            LibrarySource::Remote(worker) => {
                load_filter_options_and_initial_list_remote(&ui, worker, true);
            }
        }
    });
}

/// Whether `wanted` is the library that is shown.
fn is_shown(source: &Mutex<LibrarySource>, wanted: &LibrarySource) -> bool {
    *source.lock().unwrap_or_else(PoisonError::into_inner) == *wanted
}

/// Makes the local library the one browsed.
fn browse_local(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    retire_source(ui);
    *source.lock().unwrap_or_else(PoisonError::into_inner) = LibrarySource::Local;
    apply_source_badge(ui, &LibrarySource::Local);
    ui.global::<RemoteWorkerModel>()
        .set_library_source_worker_index(-1);
    // A refused load keeps its own toast: success must not paint over it.
    if crate::gui::library::diagram_list::load_filter_options_and_initial_list(ui, db) {
        show_toast(ui, "Switched to the local library.", MessageKind::Info);
    }
}

/// Probes `worker` and browses its library when it serves one. `requests` are the number of this
/// probe and the revision of the endpoint settings it was made from.
fn probe_remote(
    ui: &MainWindow,
    source: &Arc<Mutex<LibrarySource>>,
    settings: &Arc<SettingsPersister>,
    worker: WorkerSettings,
    requests: (i32, u64),
) {
    let (probe_request, endpoint_revision) = requests;
    let model = ui.global::<LibraryModel>();
    model.set_source_probe_busy(true);
    let source_probe = Arc::clone(source);
    let ui_weak_result = ui.as_weak();
    let settings_probe = Arc::clone(settings);
    let started = start_thread("library-probe", move || {
        let result = library_client::probe(&worker);
        let _ = ui_weak_result.upgrade_in_event_loop(move |ui| {
            let model = ui.global::<LibraryModel>();
            if model.get_source_probe_request() != probe_request {
                return;
            }
            model.set_source_probe_busy(false);
            if settings_probe.remote_revision() != endpoint_revision {
                return;
            }
            // The probe refuses a coordinator that serves no library.
            match result {
                Ok(_) => {
                    let label = LibrarySource::Remote(worker.clone()).label();
                    browse_remote(&ui, &source_probe, worker);
                    show_toast(&ui, &format!("Now browsing: {label}"), MessageKind::Success);
                }
                Err(error) => show_toast(&ui, &probe_refusal(&error), MessageKind::Error),
            }
        });
    });
    if let Err(error) = started {
        model.set_source_probe_busy(false);
        show_toast(
            ui,
            &refusal_sentence("Could not switch library", &error),
            MessageKind::Error,
        );
    }
}

/// Why a probe did not lead to a remote library, as a sentence for the cutter.
fn probe_refusal(error: &LibraryClientError) -> String {
    match error {
        LibraryClientError::NoLibraryCapacity => NO_SHARED_LIBRARY.to_owned(),
        _ => format!("Could not switch library: {error}"),
    }
}

/// Makes `worker`'s library the one browsed: retires the current source, sets the badge and
/// loads the worker's filter choices and list.
pub(in crate::gui) fn browse_remote(
    ui: &MainWindow,
    source: &Arc<Mutex<LibrarySource>>,
    worker: WorkerSettings,
) {
    retire_source(ui);
    let new_source = LibrarySource::Remote(worker.clone());
    *source.lock().unwrap_or_else(PoisonError::into_inner) = new_source.clone();
    apply_source_badge(ui, &new_source);
    ui.global::<RemoteWorkerModel>()
        .set_library_source_worker_index(0);
    load_filter_options_and_initial_list_remote(ui, worker, false);
    // The sort order and the ranges go with the remote search. A remote library sends no tags,
    // so the tag filter is always empty there. "My Designs Only" and the just-imported
    // restriction name local entry ids and are greyed out here.
    status::set(ui, status::StatusOwner::Bootstrap, REMOTE_START_LINE);
}

pub(in crate::gui::library) fn retire_source(ui: &MainWindow) {
    use crate::gui::library::{detail, diagram_list};

    // Both prompts are stored while the library that owns the design is still the source; the
    // title is settled by clearing the detail below.
    ui.global::<LibraryModel>().invoke_finish_tag();
    search::cancel_window_searches(ui);
    let _ = search::bump_search_seq(ui);
    search::end_options_request();
    detail::clear_current_detail_display(ui);
    let model = ui.global::<LibraryModel>();
    model.set_source_epoch(model.get_source_epoch().wrapping_add(1));
    let shown = model.get_diagram_list();
    search::show_rows(&shown, Vec::new(), |new| model.set_diagram_list(new));
    // The ids of another library mean other designs.
    model.set_cursor_id(-1);
    model.set_total_count(-1);
    model.set_matched_count(0);
    model.set_performance_excluded_count(0);
    model.set_all_tags(ModelRc::new(VecModel::from(Vec::new())));
    crate::gui::library::status::clear_all(ui);
    diagram_list::reset_search_and_filter_ui_inputs(ui);
    apply_shape_gear_options(ui, &[], &[]);
}

/// Sets the header badge's label and remote flag to reflect `source`.
///
/// `library_source_worker_index` is set separately at each call site, since `LibrarySource`
/// holds only the resolved `WorkerSettings`, not a list index.
fn apply_source_badge(ui: &MainWindow, source: &LibrarySource) {
    ui.global::<RemoteWorkerModel>()
        .set_library_source_label(source.label().into());
    ui.global::<RemoteWorkerModel>()
        .set_library_is_remote(source.is_remote());
    crate::gui::rough_plan::refresh_links_enabled();
    crate::gui::material_reference::library_source_changed(ui);
}

/// Loads `worker`'s filter options (shapes, gears, attribute ranges) and its initial diagram
/// list. This is the remote counterpart of
/// `gui::library::diagram_list::load_filter_options_and_initial_list`. `keep_filters` is for a
/// second load of the library that is shown: the panel stays as the cutter set it.
fn load_filter_options_and_initial_list_remote(
    ui: &MainWindow,
    worker: WorkerSettings,
    keep_filters: bool,
) {
    let model = ui.global::<LibraryModel>();
    let request = model.get_filter_options_request().wrapping_add(1);
    let list_at_start = bump_search_seq(ui);
    model.set_filter_options_request(request);
    status::set_list(ui, &ListState::Searching);
    let worker_for_search = worker.clone();
    ask_remote(
        ui,
        worker,
        search::options_request(),
        browse::filter_options,
        move |ui, answer| {
            if land_filter_options(ui, &list_at_start, request, keep_filters, answer) {
                search::refresh_diagram_list_remote(ui, worker_for_search);
            }
        },
    );
}

/// Shows what the request `options_request` for the filter options found. `request` is the
/// request of the list made with it. `true` when the list has to be asked for: the first one of
/// the library, or one that a chosen filter was taken out of. An answer of another library, or
/// of an older request for options, changes nothing.
fn land_filter_options(
    ui: &MainWindow,
    request: &SearchRequest,
    options_request: i32,
    keep_filters: bool,
    answer: Result<Result<RemoteFilterOptions, String>, Lost>,
) -> bool {
    const NOT_LOADED: &str = "The filter options of the remote library could not be loaded";
    let model = ui.global::<LibraryModel>();
    if !request.same_source(ui) || model.get_filter_options_request() != options_request {
        return false;
    }
    let first_list = request.is_current(ui);
    let why = match answer {
        Ok(Ok(options)) => {
            // A search typed meanwhile may have narrowed the range filters: keep them.
            let taken_back = show_remote_options(
                ui,
                options.shapes,
                options.gears,
                &options.ranges,
                &options.left_out,
                remote_filters(first_list, keep_filters),
            );
            return first_list || taken_back;
        }
        Ok(Err(why)) => why,
        Err(lost) => lost.sentence(NOT_LOADED),
    };
    show_toast(ui, &why, MessageKind::Error);
    first_list
}

fn apply_shape_gear_options(ui: &MainWindow, shapes: &[String], gears: &[String]) {
    let library = ui.global::<LibraryModel>();
    set_options(
        &library.get_shape_options(),
        &with_all("All Shapes", shapes),
        |model| library.set_shape_options(model),
    );
    set_options(
        &library.get_gear_options(),
        &with_all("All Gears", gears),
        |model| library.set_gear_options(model),
    );
    library.set_selected_shape_index(0);
    library.set_selected_gear_index(0);
}

/// What a remote library offers. It sends no tags and no size.
const fn remote_choices(
    shapes: Vec<String>,
    gears: Vec<String>,
    ranges: &AttributeRangesWire,
) -> FilterChoices {
    FilterChoices {
        shapes: Some(shapes),
        gears: Some(gears),
        tags: None,
        ranges: Some(AttributeRanges {
            ri: ranges.ri,
            lw_ratio: ranges.lw_ratio,
            volume: ranges.volume,
            facets: ranges.facets,
            // The worker names what it left out in the reply itself.
            left_out: Vec::new(),
        }),
        designs: None,
    }
}

/// A library that was just entered starts unfiltered; a reload and a search typed meanwhile
/// keep the range filters.
const fn remote_filters(first_list: bool, keep_filters: bool) -> Filters {
    if first_list && !keep_filters {
        Filters::Reset
    } else {
        Filters::Kept
    }
}

/// Shows what a remote library offers. A pair that is no range leaves the scale of its slider
/// and is named in the notice about the ranges. `true` when a chosen filter was taken back.
fn show_remote_options(
    ui: &MainWindow,
    shapes: Vec<String>,
    gears: Vec<String>,
    ranges: &AttributeRangesWire,
    left_out: &[String],
    filters: Filters,
) -> bool {
    let taken_back = choices::show(ui, &remote_choices(shapes, gears, ranges), filters);
    // After `show`, which writes the notice anew.
    status::show_left_out(ui, left_out);
    taken_back
}

/// Wires "Mirror to local" / "Cancel" (see `remote_worker_dialog.slint`).
///
/// One sync runs at a time: this function refuses a second one while `mirror_in_progress` is
/// set, so the handle of the running sync is never replaced.
pub fn setup_mirror_sync_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let handle: Rc<RefCell<Option<MirrorHandle>>> = Rc::new(RefCell::new(None));

    let db_start = Arc::clone(db);
    let source_start = Arc::clone(source);
    let settings_start = settings_store.clone();
    let handle_start = handle.clone();
    let ui_weak_start = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_start_mirror_sync(move || {
            let Some(ui) = ui_weak_start.upgrade() else {
                return;
            };
            if !may_start_sync(&ui) {
                return;
            }
            let Some(worker) = settings_start.snapshot().settings.remote_worker() else {
                show_toast(
                    &ui,
                    &RemoteUnavailable::NoWorkerConfigured.message(),
                    MessageKind::Error,
                );
                return;
            };

            ui.global::<RemoteWorkerModel>()
                .set_mirror_in_progress(true);
            ui.global::<RemoteWorkerModel>()
                .set_mirror_progress_fraction(0.0);
            ui.global::<RemoteWorkerModel>().set_mirror_has_error(false);
            ui.global::<RemoteWorkerModel>()
                .set_mirror_status_text("Listing the remote library...".into());

            let db_done = Arc::clone(&db_start);
            let source_done = Arc::clone(&source_start);
            let new_handle = library_mirror::spawn_mirror_sync(
                &ui,
                Arc::clone(&db_start),
                worker,
                library_mirror::MirrorOptions::default(),
                |ui, progress| on_mirror_progress(ui, &progress),
                move |ui, end| on_mirror_done(ui, &db_done, &source_done, &end),
            );
            *handle_start.borrow_mut() = Some(new_handle);
        });

    let handle_cancel = handle;
    let ui_weak_cancel = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_cancel_mirror_sync(move || {
            let Some(ui) = ui_weak_cancel.upgrade() else {
                return;
            };
            cancel_mirror(&ui, handle_cancel.borrow().as_ref());
        });
}

/// Whether no sync runs; a running one is told.
fn may_start_sync(ui: &MainWindow) -> bool {
    if !ui.global::<RemoteWorkerModel>().get_mirror_in_progress() {
        return true;
    }
    show_toast(
        ui,
        "The remote library is being copied already.",
        MessageKind::Info,
    );
    false
}

/// Stops the sync behind `handle` and says so at once: a running sync can take a moment to end.
fn cancel_mirror(ui: &MainWindow, handle: Option<&MirrorHandle>) {
    let Some(handle) = handle else {
        return;
    };
    handle.cancel();
    let model = ui.global::<RemoteWorkerModel>();
    if model.get_mirror_in_progress() {
        model.set_mirror_status_text("Stopping...".into());
    }
}

fn on_mirror_progress(ui: &MainWindow, progress: &MirrorProgress) {
    let total = progress.counts.total_found.max(1);
    let fraction = progress.processed as f32 / total as f32;
    ui.global::<RemoteWorkerModel>()
        .set_mirror_progress_fraction(fraction);
    ui.global::<RemoteWorkerModel>()
        .set_mirror_status_text(progress_text(progress).into());
}

/// The line during a sync.
fn progress_text(progress: &MirrorProgress) -> String {
    let counts = &progress.counts;
    let failed = if counts.failed == 0 {
        String::new()
    } else {
        format!(", {} failed", counts.failed)
    };
    format!(
        "{} of {}: {}. {} new, {} updated{failed}.",
        progress.processed,
        counts.total_found,
        progress.current_title,
        counts.new_count,
        counts.updated_count,
    )
}

/// The classes of the designs of a sync, which add up to the number found when it ran to its
/// end: new, updated and unchanged always, every other class only when it is not 0.
fn counts_text(c: &MirrorCounts) -> String {
    let mut parts = vec![
        format!("{} new", c.new_count),
        format!("{} updated", c.updated_count),
        format!("{} unchanged", c.skipped_unchanged),
    ];
    if c.skipped_deleted > 0 {
        let them = if c.skipped_deleted == 1 {
            "it"
        } else {
            "them"
        };
        parts.push(format!(
            "{} not copied because you deleted {them} here",
            c.skipped_deleted
        ));
    }
    if c.local_conflicts_skipped > 0 {
        let their = if c.local_conflicts_skipped == 1 {
            "its"
        } else {
            "their"
        };
        parts.push(format!(
            "{} not copied because your own library has another design in {their} place",
            c.local_conflicts_skipped
        ));
    }
    if c.designs_skipped_too_large > 0 {
        parts.push(format!("{} too large to copy", c.designs_skipped_too_large));
    }
    if c.failed > 0 {
        parts.push(format!("{} failed", c.failed));
    }
    format!("{} (of {} found)", parts.join(", "), c.total_found)
}

/// The ending of a mirror summary for the attached files left out for their size.
fn files_left_out(files: usize) -> String {
    match files {
        0 => String::new(),
        1 => " 1 attached file was too large and stayed on the remote.".to_owned(),
        n => format!(" {n} attached files were too large and stayed on the remote."),
    }
}

/// Whether the sync wrote a design, however it ended.
const fn wrote_designs(end: &MirrorEnd) -> bool {
    !end.written.is_empty()
}

/// Whether the list on screen is out of date: a local library that got designs. A remote list
/// needs nothing, since the switch back to the local library loads everything anew.
const fn refreshes_list(end: &MirrorEnd, shown: &LibrarySource) -> bool {
    wrote_designs(end) && !shown.is_remote()
}

/// Ends a sync: says how it ended and, when it wrote designs, brings what shows them up to
/// date.
pub(in crate::gui) fn on_mirror_done(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    end: &MirrorEnd,
) {
    ui.global::<RemoteWorkerModel>()
        .set_mirror_in_progress(false);
    let (text, is_error, toast_kind) = outcome_text(&end.outcome);
    ui.global::<RemoteWorkerModel>()
        .set_mirror_has_error(is_error);
    ui.global::<RemoteWorkerModel>()
        .set_mirror_status_text(text.clone().into());
    show_toast(ui, &text, toast_kind);
    if !wrote_designs(end) {
        return;
    }
    // Also while a remote library is shown, when no refresh runs.
    crate::gui::material_reference::designs_changed();
    crate::gui::rough_plan::exclusions_changed();
    crate::gui::batch::preview_cache::invalidate_all(ui, &end.written);
    // The lock is not held over the refresh, which locks the source itself.
    let shown = source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if refreshes_list(end, &shown) {
        crate::gui::library::local::refresh_after_library_change(ui, db, source);
    }
}

/// What the window says about a sync that ended: the line, whether it is an error, and the
/// kind of the message.
fn outcome_text(outcome: &MirrorOutcome) -> (String, bool, MessageKind) {
    match outcome {
        MirrorOutcome::Completed(c) => (
            format!(
                "Mirror complete: {}.{}",
                counts_text(c),
                files_left_out(c.attachments_skipped_too_large),
            ),
            c.failed > 0,
            if c.failed > 0 {
                MessageKind::Error
            } else {
                MessageKind::Success
            },
        ),
        MirrorOutcome::Cancelled(c) => (
            format!(
                "Mirror cancelled: {}.{}",
                counts_text(c),
                files_left_out(c.attachments_skipped_too_large),
            ),
            false,
            MessageKind::Info,
        ),
        MirrorOutcome::Failed(msg) => {
            (format!("Mirror failed: {msg}"), true, MessageKind::Error)
        }
        MirrorOutcome::Interrupted {
            counts,
            not_reached,
            reason,
        } => {
            let left = if *not_reached == 1 {
                "1 design was not reached".to_owned()
            } else {
                format!("{not_reached} designs were not reached")
            };
            (
                format!(
                    "Mirror stopped: the connection to the coordinator was lost ({}). {} new \
                     and {} updated designs were saved. {left}; start it again to continue.",
                    reason.trim_end_matches('.'),
                    counts.new_count,
                    counts.updated_count,
                ),
                true,
                MessageKind::Error,
            )
        }
    }
}

/// Runs one browse request to the remote library off the window thread.
///
/// `done` gets the found value, the sentence of a refusal ([`remote_refusal`]), or the loss
/// of the thread. `cancel` ends the request, also while it waits for the answer.
pub(in crate::gui) fn ask_remote<T: Send + 'static>(
    ui: &MainWindow,
    worker: WorkerSettings,
    cancel: MirrorHandle,
    ask: impl FnOnce(&LibrarySession) -> Result<T, BrowseError<LibraryClientError>> + Send + 'static,
    done: impl FnOnce(&MainWindow, Result<Result<T, String>, Lost>) + 'static,
) {
    run_in_background(
        "library-request",
        ui,
        move || {
            ask(&LibrarySession::new(worker, cancel))
                .map_err(|error| remote_refusal(&error, client_refusal))
        },
        done,
    );
}

/// Why a request to the remote library gave nothing, as a sentence for the cutter.
fn remote_refusal<E: Display>(
    error: &BrowseError<E>,
    transport_refusal: impl FnOnce(&E) -> String,
) -> String {
    match error {
        BrowseError::Transport(e) => transport_refusal(e),
        BrowseError::Worker(message) => message.clone(),
        BrowseError::NotFound => "That design is no longer in the remote library.".to_owned(),
        BrowseError::NoDesignFile | BrowseError::Unexpected(_) => error.to_string(),
    }
}

/// The client can cancel a request without losing the connection. A refused worker launch
/// arrives separately, before there is any client error.
pub(in crate::gui) fn client_refusal(error: &LibraryClientError) -> String {
    match error {
        LibraryClientError::Cancelled => "The remote library request was cancelled.".to_owned(),
        _ => transport_refusal::<LibrarySession>(error),
    }
}

/// Only a lost or missing connection gets a connection message. A worker refusal uses its own
/// words because the library was reached.
fn transport_refusal<T: LibraryTransport>(error: &T::Error) -> String
where
    T::Error: Display,
{
    match T::failure(error) {
        Failure::Dropped | Failure::Unreachable => {
            format!("Could not reach the remote library: {error}")
        }
        Failure::Request => error.to_string(),
    }
}

#[cfg(test)]
mod tests;
