//! The one query at a time of the library list: the stop, the job and what a refusal says.

use super::*;
use crate::{
    MessageModel, PerformanceFilterRow,
    gui::window_local,
    harness_support::{refuse_next_thread, view_workers::ViewWorkers},
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_vault::{local::{LOCAL_SOURCE_ID, search::fold}, model::entry::FacetingDiagramEntry};
use rusqlite::functions::FunctionFlags;
use slint::{Model, ModelRc, SharedString, VecModel};
use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc::{self, Receiver, Sender},
};

/// An in-memory library with the designs `titles`, and their ids.
fn library(titles: &[&str]) -> (Database, Vec<i64>) {
    let db = Database::new(Some(":memory:")).expect("an in-memory library");
    let ids = titles
        .iter()
        .enumerate()
        .map(|(number, title)| {
            let entry = FacetingDiagramEntry {
                title: (*title).to_owned(),
                url: format!("local://{number}.asc"),
                design_id: String::new(),
            };
            db.save_diagram_entry(&entry, LOCAL_SOURCE_ID)
                .expect("an entry")
        })
        .collect();
    (db, ids)
}

fn job_for(db: &Arc<Mutex<Database>>, search: &str, tag: Option<&str>) -> ListJob {
    ListJob {
        request: SearchRequest {
            epoch: 0,
            asked: Asked::always(),
        },
        ignored_filters: 0,
        filters: FilterSnapshot {
            search: search.to_owned(),
            clean_shape: "All".into(),
            clean_gear: "All".into(),
            range: pleochroma_vault::model::filter::RangeFilter::default(),
            local_only: false,
            tag_filter_name: tag.map(str::to_owned),
            id_filter: None,
        },
        order: SortOrder::CatalogueOrder,
        db: Arc::clone(db),
        window: slint::Weak::default(),
    }
}

#[test]
fn a_newer_request_stops_the_running_query() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (db, _) = library(&[]);
        let running = Running::default();
        running.stop();
        DESK.with_mut(|desk| desk.running = running.clone());

        let query = running.during(db.query_stop());
        assert!(running.slot().is_some());
        let _ = bump_search_seq(&ui);
        assert!(running.slot().is_some(), "the guard empties the slot");
        drop(query);
        assert!(running.slot().is_none());
        window_local::release_all();
    });
}

#[test]
fn a_stop_after_the_end_hits_nobody() {
    let (db, ids) = library(&["One"]);
    let running = Running::default();

    drop(running.during(db.query_stop()));
    running.stop();
    db.add_tag_to_entry(ids[0], "x").expect("a write");
    assert!(running.slot().is_none());

    let broken = catch_unwind(AssertUnwindSafe(|| {
        let _query = running.during(db.query_stop());
        panic!("boom");
    }));
    assert!(broken.is_err());
    running.stop();
    db.add_tag_to_entry(ids[0], "y").expect("a write");
    assert!(running.slot().is_none());
}

#[test]
fn a_job_reads_the_panel_when_the_pause_ends() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibraryModel>();
        let db = Arc::new(Mutex::new(library(&[]).0));
        let before = model.get_local_search_request();
        let request = bump_search_seq(&ui);
        assert_eq!(model.get_local_search_request(), before + 1);

        model.set_search_text("B".into());
        let shapes: Vec<SharedString> = vec!["All Shapes".into(), "Oval".into()];
        model.set_shape_options(ModelRc::new(VecModel::from(shapes)));
        model.set_selected_shape_index(1);
        model.set_sort_order_index(1);
        model.set_performance_filters(ModelRc::new(VecModel::from(vec![PerformanceFilterRow {
            tilt_radius_deg: -1.0,
            ..PerformanceFilterRow::default()
        }])));
        let job = job(&ui, &db, request.clone());
        assert_eq!(job.filters.search, "B");
        assert_eq!(job.filters.clean_shape, "Oval");
        assert_eq!(job.order, SortOrder::Title);
        assert_eq!(job.ignored_filters, 1);
        assert_eq!(model.get_performance_filters().row_count(), 1);

        let second = bump_search_seq(&ui);
        assert_eq!(model.get_local_search_request(), before + 2);
        assert!(!request.is_current(&ui));
        assert!(second.is_current(&ui));
        assert!(request.same_source(&ui));
        model.set_source_epoch(model.get_source_epoch() + 1);
        assert!(!second.is_current(&ui));
        assert!(!second.same_source(&ui));
        window_local::release_all();
    });
}

#[test]
fn the_worker_ends_a_job_that_nobody_wants() {
    let db = Arc::new(Mutex::new(library(&["Round A", "Round B", "Oval"]).0));
    let running = Running::default();
    let round = job_for(&db, "round", None);

    let found = handle(&round, &|| false, &running)
        .expect("wanted")
        .expect("a list");
    assert_eq!(found.rows.len(), 2);
    assert!(running.slot().is_none());

    assert!(handle(&round, &|| true, &running).is_none());
    assert!(running.slot().is_none());

    let tagged = job_for(&db, "round", Some("gone"));
    let error = handle(&tagged, &|| false, &running)
        .expect("wanted")
        .err()
        .expect("the tag is gone");
    assert!(error.contains("The tag \"gone\" no longer exists"), "{error}");
    assert!(running.slot().is_none());

    let asked = Cell::new(0);
    let later = || asked.replace(asked.get() + 1) > 0;
    assert!(handle(&round, &later, &running).is_none());
    assert_eq!(asked.get(), 2, "the query ran");
    assert!(running.slot().is_none());
}

#[test]
fn a_failed_or_refused_search_says_so() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibraryModel>();
        let db = Arc::new(Mutex::new(library(&[]).0));

        let fault = refuse_next_thread("library-search");
        refresh_diagram_list(&ui, &db);
        assert!(fault.reached());
        let refused = model.get_list_status().to_string();
        assert!(refused.starts_with("Could not search the library"), "{refused}");
        assert_eq!(ui.get_toast_message().as_str(), refused);
        assert_eq!(ui.global::<MessageModel>().get_kind(), "error");

        let request = bump_search_seq(&ui);
        land_list(&ui, &request, 0, Err("boom".to_owned()));
        assert_eq!(
            model.get_list_status().as_str(),
            "The library could not be searched: boom"
        );

        refresh_diagram_list(&ui, &db);
        assert_ne!(model.get_list_status().as_str(), refused);
        window_local::release_all();
    });
}

const SEARCH_WAIT: Duration = Duration::from_secs(10);

/// Stops the first actual SQL predicate at the connection's ordinary fold function.
fn hold_local_query(db: &Database) -> (Receiver<()>, Sender<()>) {
    let (entered, observe) = mpsc::channel();
    let (resume, gate) = mpsc::channel();
    let first = Cell::new(true);
    db.in_read_snapshot_with(|_, conn| {
        conn.create_scalar_function(
            "fold",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            move |args| {
                if first.replace(false) {
                    entered.send(()).expect("the owner observes the SQL predicate");
                    gate.recv_timeout(SEARCH_WAIT).expect("the owner releases the query");
                }
                Ok(args.get_raw(0).as_str_or_null()?.map(fold))
            },
        )
    })
    .expect("the connection is open")
    .expect("the private fixture can wrap fold");
    (observe, resume)
}

#[test]
fn closing_the_window_joins_its_held_library_search_without_landing_it() {
    on_ui_thread(|| {
        window_local::release_all();
        let owner = ViewWorkers::begin();
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibraryModel>();
        model.set_search_text("Round".into());
        model.set_matched_count(73);
        let (db, _) = library(&["Round A", "Round B", "Oval"]);
        let (entered, resume) = hold_local_query(&db);
        let db = Arc::new(Mutex::new(db));

        refresh_diagram_list(&ui, &db);
        entered.recv_timeout(SEARCH_WAIT).expect("the window's search has started its query");
        assert!(DESK.peek(|desk| desk.running.slot().is_some()));
        assert_eq!(owner.pending(), ["library-search"]);

        window_local::release_all();
        assert!(DESK.peek(|desk| desk.worker.is_none()));
        owner.end();
        assert_eq!(owner.pending(), ["library-search"], "close did not finish the held search");
        let next = ViewWorkers::begin();
        resume.send(()).expect("the search is still held");
        assert!(owner.drained_within(SEARCH_WAIT), "the old search joined on its own window");
        assert_eq!(owner.take_panicked(), [] as [&str; 0]);
        assert_eq!(next.started(), [] as [&str; 0]);
        pump(0);
        assert_eq!(model.get_matched_count(), 73, "the cancelled query did not replace the list");
        assert_eq!(model.get_diagram_list().row_count(), 0);
        next.end();
    });
}

#[test]
fn a_newer_request_ends_the_remote_one() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let first = bump_search_seq(&ui);
        let a = list_request(&first);
        let again = list_request(&first);
        assert!(!a.is_cancelled() && !again.is_cancelled());

        let second = bump_search_seq(&ui);
        let b = list_request(&second);
        let late = list_request(&first);
        assert!(a.is_cancelled() && again.is_cancelled());
        assert!(!b.is_cancelled());
        assert!(late.is_cancelled());

        cancel_window_searches(&ui);
        assert!(!b.is_cancelled());
        window_local::release_all();
        assert!(b.is_cancelled());
    });
}
