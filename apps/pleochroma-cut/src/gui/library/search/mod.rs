//! Searching, filtering and sorting the design library.
//!
//! Covers reading the panel's own filter state ([`filters`]), fetching/applying a local result
//! ([`fetch`]), the background query of the local library ([`dispatch`]), and the remote
//! counterpart of the same search ([`remote_search`]). Every change of the search box or a
//! filter waits for one pause, for both kinds of library ([`refresh_diagram_list_via_source`]).

mod dispatch;
mod fetch;
mod filters;
mod remote_search;

pub(in crate::gui) use dispatch::{cancel_pending_searches, refresh_diagram_list};
pub(in crate::gui::library) use dispatch::{
    NOT_REFRESHED, SearchRequest, bump_search_seq, cancel_window_searches, end_options_request,
    land_list, options_request,
};
#[cfg(feature = "ui-harness")]
pub(in crate::gui) use dispatch::retire_list_worker;
pub(in crate::gui) use fetch::FetchedDiagramList;
#[cfg(test)]
pub(in crate::gui) use fetch::apply_diagram_list_to_ui;
pub(in crate::gui::library) use fetch::{fetch_list_and_choices, show_rows, slint_count};
pub(in crate::gui) use filters::{
    FilterSnapshot, ignored_performance_filters, library_is_narrowed, read_range_filter,
    read_sort_order, resolve_filtered_entry_ids,
};
pub(in crate::gui) use remote_search::refresh_diagram_list_remote;

use crate::{MainWindow, bridge::library::source::LibrarySource};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, PoisonError};

/// Searches the library on screen with what the panel shows, once the input has paused.
/// Every change of the search box or a filter comes here.
///
/// What was asked before the change is retired at once, so an older answer cannot land during
/// the pause. A further change restarts the pause.
pub(in crate::gui) fn refresh_diagram_list_via_source(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    cancel_window_searches(ui);
    let _ = bump_search_seq(ui);
    let ui_weak = ui.as_weak();
    let db = Arc::clone(db);
    let source = Arc::clone(source);
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::SingleShot,
        dispatch::SEARCH_PAUSE,
        move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let current = source
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            match current {
                LibrarySource::Local => refresh_diagram_list(&ui, &db),
                LibrarySource::Remote(worker) => refresh_diagram_list_remote(&ui, worker),
            }
        },
    );
    dispatch::save_timer(timer);
}

#[cfg(test)]
mod tests {
    //! Search replies belong to one window's active source and query.

    use super::{
        dispatch::{STARTED, bump_search_seq, cancel_window_searches},
        refresh_diagram_list_via_source,
    };
    use crate::{
        LibraryModel, MainWindow, PerformanceFilterRow,
        bridge::library::source::LibrarySource,
        gui::{
            library::status::{self, ListState},
            window_local,
        },
        harness_support::refuse_next_thread,
        settings::WorkerSettings,
    };
    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use pleochroma_vault::db::sqlite::Database;
    use slint::{ComponentHandle, ModelRc, VecModel};
    use std::sync::{Arc, Mutex, PoisonError};

    fn memory_library() -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory database opens"),
        ))
    }

    fn tilt_filter() -> ModelRc<PerformanceFilterRow> {
        ModelRc::new(VecModel::from(vec![PerformanceFilterRow {
            metric_index: 2,
            bound_index: 0,
            threshold_pct: 100.0,
            tilt_radius_deg: 20.0,
            aggregate_index: 0,
        }]))
    }

    /// Only the end of the pause starts a search, once, with the texts of that moment.
    #[test]
    fn one_pause_starts_one_search() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let db = memory_library();
            let source = Arc::new(Mutex::new(LibrarySource::Local));
            let model = ui.global::<LibraryModel>();
            let started = || {
                STARTED.with_borrow(|jobs| {
                    jobs.iter()
                        .map(|job| job.search.clone())
                        .collect::<Vec<_>>()
                })
            };
            let type_search = |text: &str| {
                model.set_search_text(text.into());
                refresh_diagram_list_via_source(&ui, &db, &source);
            };

            type_search("A");
            pump(100);
            type_search("B");
            pump(119);
            assert_eq!(started(), [] as [String; 0]);
            pump(1);
            assert_eq!(started(), ["B"]);
            pump(500);
            assert_eq!(started(), ["B"]);
            window_local::release_all();
        });
    }

    /// Five changes in a row make one search, one pause after the last one, for a local and
    /// for a remote library.
    #[test]
    fn every_change_waits_for_one_pause() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let db = memory_library();
            let source = Arc::new(Mutex::new(LibrarySource::Local));
            let model = ui.global::<LibraryModel>();
            let change = || refresh_diagram_list_via_source(&ui, &db, &source);

            let fault = refuse_next_thread("library-search");
            change();
            pump(100);
            change();
            pump(100);
            change();
            pump(119);
            assert!(!fault.reached());
            pump(2);
            assert!(fault.reached());
            assert_eq!(
                model.get_list_status().as_str(),
                "Could not search the library: the worker thread could not be created (refused \
                 by the UI harness)."
            );

            *source.lock().unwrap_or_else(PoisonError::into_inner) =
                LibrarySource::Remote(WorkerSettings {
                    address: "127.0.0.1:1".into(),
                    ..WorkerSettings::default()
                });
            let fault = refuse_next_thread("library-request");
            let asked = model.get_local_search_request();
            for _ in 0..5 {
                change();
            }
            pump(119);
            assert!(!fault.reached());
            pump(2);
            assert!(fault.reached());
            // Five changes and the search itself.
            assert_eq!(model.get_local_search_request(), asked + 6);
            pump(200);
            assert_eq!(model.get_local_search_request(), asked + 6);

            *source.lock().unwrap_or_else(PoisonError::into_inner) = LibrarySource::Local;
            let answered = ListState::Shown {
                ignored_filters: 0,
                marks_lost: false,
            };
            status::set_list(&ui, &answered);
            model.set_performance_filters(tilt_filter());
            change();
            pump(121);
            assert_eq!(model.get_list_status().as_str(), "Searching...");
            status::set_list(&ui, &answered);
            model.set_performance_filters(ModelRc::new(VecModel::from(Vec::new())));
            change();
            pump(121);
            assert_eq!(model.get_list_status().as_str(), "");

            // A window that is gone while its pause runs searches nothing.
            change();
            let weak = ui.as_weak();
            drop(ui);
            pump(200);
            assert!(weak.upgrade().is_none());
            window_local::release_all();
        });
    }

    /// Nothing that was asked before a change can land during its pause.
    #[test]
    fn a_change_makes_every_older_answer_old_at_once() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let db = memory_library();
            let source = Arc::new(Mutex::new(LibrarySource::Local));
            let model = ui.global::<LibraryModel>();
            let old = bump_search_seq(&ui);

            refresh_diagram_list_via_source(&ui, &db, &source);
            assert!(!old.is_current(&ui));

            cancel_window_searches(&ui);
            let asked = model.get_local_search_request();
            pump(500);
            assert_eq!(model.get_local_search_request(), asked, "no search started");
            window_local::release_all();
        });
    }

    #[test]
    fn the_two_questions_of_a_request() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();
            let request = bump_search_seq(&ui);
            let asked = || (request.same_source(&ui), request.is_current(&ui));

            assert_eq!(asked(), (true, true));
            let _ = bump_search_seq(&ui);
            assert_eq!(asked(), (true, false));
            model.set_source_epoch(model.get_source_epoch() + 1);
            assert_eq!(asked(), (false, false));
        });
    }
}
