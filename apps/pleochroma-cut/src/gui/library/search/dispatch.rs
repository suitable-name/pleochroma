//! The local search path.
//!
//! It holds what the library list of a window has under way: the question every request asks
//! (local and remote), the pause that every search or filter change restarts, and the one worker
//! that runs the local queries. [`refresh_diagram_list`] runs a local list query at once. A
//! newer request stops the one before it.

use crate::gui::messages::MessageKind;
use super::{
    fetch::{FetchedDiagramList, apply_diagram_list_to_ui, fetch_diagram_list_from_db},
    filters::{FilterSnapshot, ignored_performance_filters, read_sort_order},
};
use crate::{
    LibraryModel, MainWindow,
    bridge::library::mirror::MirrorHandle,
    gui::{
        background::{Asked, Question},
        latest_worker::{LatestWorker, Turn},
        library::{
            read_access::with_read_db,
            status::{self, ListState},
        },
        thread_start::refusal_sentence,
    },
};
use pleochroma_vault::db::sqlite::{Database, QueryStop, SortOrder};
use slint::ComponentHandle;
use std::{
    mem,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tracing::error;

/// How long the input must rest after a change of the search box or a filter before the search
/// runs.
///
/// Typing, or a burst of range-slider ticks, runs one search, for what the panel shows at the end.
pub(super) const SEARCH_PAUSE: Duration = Duration::from_millis(120);

/// How the list's status line says that a query's worker was refused.
const NOT_SEARCHED: &str = "Could not search the library";
/// How it says that a query or a refresh's read failed.
const FAILED: &str = "The library could not be searched";
/// How the list's status line says that a refresh after a write was lost.
pub(in crate::gui::library) const NOT_REFRESHED: &str = "The library list could not be refreshed";

/// One request of the library list: the library it asks and whether it is still wanted.
#[derive(Clone)]
pub(in crate::gui::library) struct SearchRequest {
    epoch: i32,
    asked: Asked,
}

impl SearchRequest {
    /// The same library is on screen as when the request was made.
    pub(in crate::gui::library) fn same_source(&self, ui: &MainWindow) -> bool {
        ui.global::<LibraryModel>().get_source_epoch() == self.epoch
    }

    /// The same library, and no newer request of the list was made.
    pub(in crate::gui::library) fn is_current(&self, ui: &MainWindow) -> bool {
        self.asked.still_wanted() && self.same_source(ui)
    }
}

#[cfg(test)]
thread_local! {
    /// The panel's filters of each search this thread started, for the tests of the pause.
    pub(super) static STARTED: std::cell::RefCell<Vec<FilterSnapshot>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The query that runs now and how to stop it.
#[derive(Clone, Default)]
struct Running(Arc<Mutex<Option<QueryStop>>>);

impl Running {
    fn slot(&self) -> MutexGuard<'_, Option<QueryStop>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds `stop` until the guard is dropped, also by a panic.
    #[must_use]
    fn during(&self, stop: QueryStop) -> RunningQuery<'_> {
        *self.slot() = Some(stop);
        RunningQuery(self)
    }

    /// Stops the query that runs, under the slot's lock; nothing when none does.
    fn stop(&self) {
        if let Some(stop) = self.slot().as_ref() {
            stop.stop();
        }
    }
}

/// The slot of [`Running`] is filled while this lives.
struct RunningQuery<'a>(&'a Running);

impl Drop for RunningQuery<'_> {
    fn drop(&mut self) {
        *self.0.slot() = None;
    }
}

/// What the library list of this window has under way.
#[derive(Default)]
struct ListDesk {
    /// Asked by every request of the list, local and remote.
    question: Question,
    /// The pause before a search. It is only held: dropping it stops the pause.
    timer: Option<slint::Timer>,
    /// The local queries, one at a time.
    worker: Option<LatestWorker<ListJob>>,
    running: Running,
    /// The handle of the remote request that is under way.
    remote: MirrorHandle,
    /// Ends the request for the filter options of a remote library. A newer request of the
    /// list leaves it alone.
    options: MirrorHandle,
}

impl Drop for ListDesk {
    fn drop(&mut self) {
        // No request outlives its window.
        self.remote.cancel();
        self.options.cancel();
    }
}

crate::gui::window_local::window_local! {
    static DESK: ListDesk, holds: |_| false;
}

/// Keeps `timer` as the window's pause; a timer that nothing holds never fires.
pub(super) fn save_timer(timer: slint::Timer) {
    DESK.with_mut(|desk| desk.timer = Some(timer));
}

/// Takes the list over: every request before this one is unwanted, a running local query is
/// stopped and a remote request is ended.
pub(in crate::gui::library) fn bump_search_seq(ui: &MainWindow) -> SearchRequest {
    let asked = DESK.with_mut(|desk| {
        let asked = desk.question.ask();
        if let Some(worker) = &desk.worker {
            // The waiting job is older than this request, so it goes.
            drop(worker.cancel());
        }
        desk.running.stop();
        mem::take(&mut desk.remote).cancel();
        asked
    });
    let model = ui.global::<LibraryModel>();
    model.set_local_search_request(model.get_local_search_request().wrapping_add(1));
    SearchRequest {
        epoch: model.get_source_epoch(),
        asked,
    }
}

/// The handle for the remote request `request`: cancelled when a newer request was made.
pub(in crate::gui::library) fn list_request(request: &SearchRequest) -> MirrorHandle {
    if request.asked.still_wanted() {
        DESK.with(|desk| desk.remote.clone())
    } else {
        let handle = MirrorHandle::new();
        handle.cancel();
        handle
    }
}

/// Ends the request for the filter options of a remote library that is under way.
pub(in crate::gui::library) fn end_options_request() {
    DESK.with_mut(|desk| mem::take(&mut desk.options).cancel());
}

/// The handle of a new request for filter options; the one before it is ended.
pub(in crate::gui::library) fn options_request() -> MirrorHandle {
    end_options_request();
    DESK.with(|desk| desk.options.clone())
}

pub(in crate::gui::library) fn cancel_window_searches(_ui: &MainWindow) {
    cancel_pending_searches();
}

pub(in crate::gui) fn cancel_pending_searches() {
    DESK.with_mut(|desk| desk.timer = None);
}

/// One local query for the worker.
struct ListJob {
    request: SearchRequest,
    ignored_filters: usize,
    filters: FilterSnapshot,
    order: SortOrder,
    /// The library travels in the job: a worker sees no window state.
    db: Arc<Mutex<Database>>,
    window: slint::Weak<MainWindow>,
}

/// What the panel shows now, as the job of `request`.
fn job(ui: &MainWindow, db: &Arc<Mutex<Database>>, request: SearchRequest) -> ListJob {
    ListJob {
        request,
        ignored_filters: ignored_performance_filters(ui),
        filters: FilterSnapshot::capture(ui),
        order: read_sort_order(ui),
        db: Arc::clone(db),
        window: ui.as_weak(),
    }
}

/// Runs `job`; `None` when something newer took over.
fn handle(
    job: &ListJob,
    superseded: &dyn Fn() -> bool,
    running: &Running,
) -> Option<Result<FetchedDiagramList, String>> {
    with_read_db(&job.db, |db| {
        // Dropped before the closure ends: a stop must never hit a later statement.
        let _query = running.during(db.query_stop());
        if superseded() {
            return None;
        }
        let list = fetch_diagram_list_from_db(db, &job.filters, job.order);
        if superseded() {
            return None;
        }
        Some(list.map_err(|e| format!("{e:#}")))
    })
}

/// The worker of the local queries. It starts its thread with the first job.
fn list_worker(running: Running) -> LatestWorker<ListJob> {
    LatestWorker::new_for_view(
        "library-search",
        |job: &ListJob| (job.request.clone(), job.window.clone()),
        move |job: ListJob, turn: &Turn| {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::LIBRARY_SEARCHES.wait();
            if let Some(answer) = handle(&job, &|| turn.superseded(), &running) {
                let ListJob {
                    request,
                    ignored_filters,
                    window,
                    ..
                } = job;
                let _ = window.upgrade_in_event_loop(move |ui| {
                    land_list(&ui, &request, ignored_filters, answer);
                });
            }
        },
        |(request, window): (SearchRequest, slint::Weak<MainWindow>), text: &str| {
            let text = text.to_owned();
            let _ = window.upgrade_in_event_loop(move |ui| {
                land_list(&ui, &request, 0, Err(text));
            });
        },
    )
}

/// Drops the window's worker, so that a scenario can refuse the start of the next one.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn retire_list_worker() {
    DESK.with_mut(|desk| desk.worker = None);
}

/// Lands the answer of a local list request. A request that is no longer current changes
/// nothing. `ignored_filters` is the number of tilt filters the request could not use.
pub(in crate::gui::library) fn land_list(
    ui: &MainWindow,
    request: &SearchRequest,
    ignored_filters: usize,
    answer: Result<FetchedDiagramList, String>,
) {
    if !request.is_current(ui) {
        // A newer request owns the display.
        return;
    }
    match answer {
        Ok(fetched) => {
            let marks_lost = fetched.marks_lost;
            apply_diagram_list_to_ui(ui, fetched);
            status::set_list(
                ui,
                &ListState::Shown {
                    ignored_filters,
                    marks_lost,
                },
            );
        }
        Err(e) => {
            error!("Failed to search diagrams: {e}");
            status::set_list(ui, &ListState::Failed(format!("{FAILED}: {e}")));
        }
    }
}

/// Hands the query of `request` to the worker.
///
/// The UI never waits on SQL or the shared database lock. A query with a tilt filter is the slow
/// one: only then does the list's line say "Searching..." at once, since a flashing message per
/// slider tick would be noise. The answer lands with [`land_list`].
fn start_search(ui: &MainWindow, db: &Arc<Mutex<Database>>, request: SearchRequest) {
    let job = job(ui, db, request);
    if !job.filters.range.performance.is_empty() {
        status::set_list(ui, &ListState::Searching);
    }

    #[cfg(test)]
    STARTED.with_borrow_mut(|started| started.push(job.filters.clone()));

    let refused = DESK.with_mut(|desk| {
        let running = desk.running.clone();
        desk.worker
            .get_or_insert_with(|| list_worker(running))
            .submit(job)
            .err()
    });
    if let Some(refused) = refused {
        let sentence = refusal_sentence(NOT_SEARCHED, &refused.error);
        status::set_list(ui, &ListState::Failed(sentence.clone()));
        crate::gui::show_toast(ui, &sentence, MessageKind::Error);
    }
}

/// The local-database search entry point.
///
/// It searches with what the panel shows now; a change of the panel waits for the pause first
/// (see `super::refresh_diagram_list_via_source`, which also picks this over the remote path).
/// The query runs on the worker with its own read-only connection; the list updates when it lands
/// (see [`start_search`]).
pub(in crate::gui) fn refresh_diagram_list(ui: &MainWindow, db_mutex: &Arc<Mutex<Database>>) {
    cancel_window_searches(ui);
    let request = bump_search_seq(ui);
    // Every query goes through the worker, performance filter or not, so the UI thread never
    // waits on the database.
    start_search(ui, db_mutex, request);
}

#[cfg(test)]
mod worker_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::{library::search::fetch::DiagramListRow, window_local},
        harness_support::refuse_next_thread,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::model::entry::DiagramListItem;
    use slint::{Model, ModelRc};

    fn found(ids: &[i64], matched: usize) -> FetchedDiagramList {
        let rows = ids
            .iter()
            .map(|&id| DiagramListRow {
                item: DiagramListItem {
                    id,
                    title: format!("Design {id}"),
                    url: format!("local://{id}"),
                    design_id: None,
                    shape: None,
                    index_gear: None,
                    facets_count: None,
                    designer_info: None,
                    lw_ratio: None,
                    refractive_index: None,
                    volume: None,
                    competition_diagram: None,
                    ignored: false,
                    updated_at: None,
                    concave_tiers: 0,
                },
                ignored: false,
                planner_excluded: false,
                tags: Vec::new(),
            })
            .collect();
        FetchedDiagramList {
            rows,
            matched_count: matched,
            excluded_for_missing_curves: 0,
            marks_lost: false,
        }
    }

    #[test]
    fn a_search_does_not_end_the_request_for_the_options() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let a = options_request();
            let _ = bump_search_seq(&ui);
            cancel_window_searches(&ui);
            assert!(!a.is_cancelled());

            let b = options_request();
            assert!(a.is_cancelled() && !b.is_cancelled());
            end_options_request();
            assert!(b.is_cancelled());

            let c = options_request();
            window_local::release_all();
            assert!(c.is_cancelled());
        });
    }

    #[test]
    fn a_list_without_its_marks_says_so() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();
            for (marks_lost, line) in [
                (
                    true,
                    "The tags and planner marks of the designs could not be read.",
                ),
                (false, ""),
            ] {
                let request = bump_search_seq(&ui);
                let list = FetchedDiagramList {
                    marks_lost,
                    ..found(&[1, 2], 2)
                };
                land_list(&ui, &request, 0, Ok(list));
                assert_eq!(listed(&ui), [1, 2]);
                assert_eq!(model.get_list_status().as_str(), line);
            }
            window_local::release_all();
        });
    }

    fn listed(ui: &MainWindow) -> Vec<i32> {
        let list = ui.global::<LibraryModel>().get_diagram_list();
        list.iter().map(|item| item.id).collect()
    }

    #[test]
    fn the_newest_answer_owns_list_and_line_and_an_old_one_changes_nothing() {
        const LOCKED: &str = "The library could not be searched: locked";
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();
            let old = bump_search_seq(&ui);
            let new = bump_search_seq(&ui);
            status::set_list(&ui, &ListState::Failed(LOCKED.to_owned()));
            model.set_searching(true);
            land_list(&ui, &new, 0, Ok(found(&[1], 1)));
            status::set_list(&ui, &ListState::Failed(LOCKED.to_owned()));
            model.set_searching(true);

            land_list(&ui, &old, 0, Ok(found(&[2], 1)));
            assert_eq!(listed(&ui), [1]);
            assert_eq!(model.get_list_status().as_str(), LOCKED);
            assert!(model.get_searching());

            land_list(&ui, &new, 0, Err("disk".to_owned()));
            assert_eq!(listed(&ui), [1]);
            assert_eq!(
                model.get_list_status().as_str(),
                "The library could not be searched: disk"
            );
            assert!(!model.get_searching());

            land_list(&ui, &new, 1, Ok(found(&[2], 1)));
            assert_eq!(listed(&ui), [2]);
            assert_eq!(
                model.get_list_status().as_str(),
                "1 tilt filter has a tilt radius that cannot be used and is ignored."
            );

            model.set_searching(true);
            land_list(&ui, &new, 0, Ok(found(&[2], 1)));
            assert_eq!(model.get_list_status().as_str(), "");
            assert!(!model.get_searching());

            model.set_source_epoch(model.get_source_epoch() + 1);
            land_list(&ui, &new, 0, Ok(found(&[3], 1)));
            assert_eq!(listed(&ui), [2]);
            window_local::release_all();
        });
    }

    #[test]
    fn an_old_answer_never_replaces_a_newer_list() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();
            for newer_lands_first in [true, false] {
                model.set_diagram_list(ModelRc::default());
                status::set_list(&ui, &ListState::Searching);
                let a = bump_search_seq(&ui);
                let b = bump_search_seq(&ui);
                let old = || land_list(&ui, &a, 0, Ok(found(&[1], 1)));
                let new = || land_list(&ui, &b, 0, Ok(found(&[2], 5)));
                if newer_lands_first {
                    new();
                    old();
                } else {
                    old();
                    new();
                }
                assert_eq!(listed(&ui), [2], "newer first: {newer_lands_first}");
                assert_eq!(model.get_list_status().as_str(), "");
                assert_eq!(model.get_matched_count(), 5);
            }

            // An error of the current request is told and leaves the list alone.
            let request = bump_search_seq(&ui);
            land_list(&ui, &request, 0, Err("disk".to_owned()));
            assert_eq!(listed(&ui), [2]);
            assert_eq!(
                model.get_list_status().as_str(),
                "The library could not be searched: disk"
            );

            // A request of the library before a switch changes nothing.
            model.set_source_epoch(model.get_source_epoch() + 1);
            land_list(&ui, &request, 0, Ok(found(&[3], 1)));
            assert_eq!(listed(&ui), [2]);
            assert_eq!(
                model.get_list_status().as_str(),
                "The library could not be searched: disk"
            );
            window_local::release_all();
        });
    }

    #[test]
    fn selecting_a_design_does_not_cancel_a_search() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();
            let request = bump_search_seq(&ui);
            model.set_requested_entry_id(7);
            model.set_selected_entry_id(7);
            model.set_detail_request(9);
            model.set_selection_rest_request(3);

            land_list(&ui, &request, 0, Ok(found(&[7, 8], 2)));

            assert_eq!(listed(&ui), [7, 8]);
            assert_eq!(model.get_requested_entry_id(), 7);
            window_local::release_all();
        });
    }

    #[test]
    fn the_answer_after_a_refused_search_ends_its_line() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let db = Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("an in-memory library"),
            ));
            let fault = refuse_next_thread("library-search");
            refresh_diagram_list(&ui, &db);
            assert!(fault.reached());

            let request = bump_search_seq(&ui);
            land_list(&ui, &request, 0, Ok(found(&[1], 1)));

            assert_eq!(
                ui.global::<LibraryModel>().get_list_status().as_str(),
                ""
            );
            window_local::release_all();
        });
    }
}
