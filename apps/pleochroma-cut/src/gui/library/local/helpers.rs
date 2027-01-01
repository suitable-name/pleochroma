//! The refresh every write to the local library ends with: the filter choices and the list,
//! read on a worker.
//!
//! Import, rename, delete, marks, tags, a metadata save and the end of a mirror sync call it,
//! Save and the Rough Planner too. An export writes nothing to the library and does not.

use crate::{
    MainWindow,
    bridge::library::source::LibrarySource,
    gui::{
        background::{Lost, run_in_background},
        library::{
            diagram_list::choices::{self, FilterChoices, Filters},
            search::{
                FetchedDiagramList, FilterSnapshot, NOT_REFRESHED, SearchRequest, bump_search_seq,
                cancel_window_searches, fetch_list_and_choices, ignored_performance_filters,
                land_list, read_sort_order, refresh_diagram_list,
            },
            status::{self, ListState},
        },
        messages::MessageKind,
    },
};
use pleochroma_vault::db::sqlite::{Database, SortOrder};
use std::sync::{Arc, Mutex};

/// Re-runs the catalogue query with the search and filters currently on screen. This is the
/// shared refresh after an import, rename, delete or shape change.
///
/// Those writes touch only the local database, so the choices of the filter controls are read
/// again only while the local library is active. A remote view refreshes through
/// [`crate::gui::library::search::refresh_diagram_list_via_source`] and keeps showing remote
/// results.
///
/// The local path reads the choices of the filter controls and the list on a worker over a
/// read-only connection, then applies them on the UI thread. The reads follow a write, so the
/// extra thread hop is not noticeable. A synchronous read on a large catalogue would freeze the
/// window.
pub fn refresh_after_library_change(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    // Before the source is looked at: an import writes to the local library also while a
    // remote one is shown.
    crate::gui::material_reference::designs_changed();
    let current = source
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match current {
        LibrarySource::Local => {
            // This refresh follows a write, so the cutter's filters and sort order must survive
            // it. They are read here, since the worker has no `MainWindow`. The sequence is
            // bumped before the fetch starts and checked before the answer touches the UI.
            // A pause that began before the write would start a second search; the refresh
            // reads the panel after the cancel, so it searches for what was typed.
            cancel_window_searches(ui);
            let seq = bump_search_seq(ui);
            let filters = FilterSnapshot::capture(ui);
            let ignored_filters = ignored_performance_filters(ui);
            let order = read_sort_order(ui);
            start_local_refresh(ui, db, seq, ignored_filters, filters, order);
        }
        LibrarySource::Remote(_) => {
            crate::gui::library::search::refresh_diagram_list_via_source(ui, db, source);
        }
    }
}

/// Shows what a refresh read. `true` when a chosen filter was taken back: the list that was read
/// belongs to the old choice, so the caller searches again.
///
/// The choices describe the library and apply as long as it is on screen; the list describes a
/// search and applies only while no newer one was started.
fn land_refresh(
    ui: &MainWindow,
    seq: &SearchRequest,
    ignored_filters: usize,
    answer: Result<(FilterChoices, anyhow::Result<FetchedDiagramList>), Lost>,
) -> bool {
    if !seq.same_source(ui) {
        return false;
    }
    let (offered, list) = match answer {
        Ok(read) => read,
        Err(lost) => {
            let sentence = lost.sentence(NOT_REFRESHED);
            // Otherwise the list's line belongs to the newer search.
            if seq.is_current(ui) {
                status::set_list(ui, &ListState::Failed(sentence.clone()));
            }
            crate::gui::show_toast(ui, &sentence, MessageKind::Error);
            return false;
        }
    };
    if choices::show(ui, &offered, Filters::Kept) {
        return true;
    }
    // A newer search brings its own list: `land_list` drops this one then.
    land_list(ui, seq, ignored_filters, list.map_err(|e| e.to_string()));
    false
}

/// Reads the choices of the filter controls and the list on a worker and lands them in one hop.
fn start_local_refresh(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    seq: SearchRequest,
    ignored_filters: usize,
    filters: FilterSnapshot,
    order: SortOrder,
) {
    let reader = Arc::clone(db);
    // Held weakly: a strong handle waiting in the event queue would keep the database file open
    // for a window that is already gone.
    let library = Arc::downgrade(db);
    #[cfg(feature = "ui-harness")]
    let id = crate::harness_support::open_library_refresh();
    run_in_background(
        "library-refresh",
        ui,
        move || fetch_list_and_choices(&reader, &filters, order),
        move |ui: &MainWindow, answer| {
            let land = move |ui: &MainWindow| -> bool {
                let current = seq.is_current(ui);
                let again = land_refresh(ui, &seq, ignored_filters, answer);
                if again && let Some(db) = library.upgrade() {
                    refresh_diagram_list(ui, &db);
                }
                current && !again
            };
            #[cfg(feature = "ui-harness")]
            crate::harness_support::LIBRARY_REFRESHES.deliver(id, ui, land);
            #[cfg(not(feature = "ui-harness"))]
            land(ui);
        },
    );
}

#[cfg(test)]
pub(super) mod test_support {
    use pleochroma_vault::db::sqlite::Database;
    use std::{
        ops::Deref,
        path::{Path, PathBuf},
        sync::{Arc, Mutex},
    };

    pub(in crate::gui::library::local) const VALID_ASC: &str = "GemCad 5.0\n\
g 96 0.0\n\
y 6 y\n\
I 1.72\n\
H Round Trichecker-12\n\
a -41.000000 0.64991234 92 n 1 84 76 68 60\n\
a 41.000000 0.5 92 n T\n";

    /// A folder for one test; it is deleted when the value goes, also when the test fails.
    pub(in crate::gui::library::local) struct TestFolder(Option<tempfile::TempDir>);

    impl Deref for TestFolder {
        type Target = Path;

        fn deref(&self) -> &Path {
            self.0.as_ref().expect("live test folder").path()
        }
    }

    impl AsRef<Path> for TestFolder {
        fn as_ref(&self) -> &Path {
            self
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            if let Some(folder) = self.0.take() {
                let path = folder.path().to_path_buf();
                if let Err(error) = folder.close() {
                    eprintln!("could not remove test folder {}: {error}", path.display());
                }
            }
        }
    }

    /// The path and scratch folder of a library before it is opened.
    pub(in crate::gui::library::local) struct TestLibrary {
        path: PathBuf,
        _folder: TestFolder,
    }

    impl Deref for TestLibrary {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl AsRef<Path> for TestLibrary {
        fn as_ref(&self) -> &Path {
            self
        }
    }

    fn scratch_folder(label: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(label)
            .tempdir()
            .expect("create temp test dir")
    }

    /// A fresh, empty scratch folder.
    pub(in crate::gui::library::local) fn temp_dir_for_test(label: &str) -> TestFolder {
        TestFolder(Some(scratch_folder(label)))
    }

    /// A fresh path for a throwaway `SQLite` file, never the real `facet_diagrams.sqlite`.
    /// Each test builds its own database with [`Database::new`].
    pub(in crate::gui::library::local) fn temp_db_path_for_test(label: &str) -> TestLibrary {
        let folder = temp_dir_for_test(label);
        TestLibrary {
            path: folder.join("library.sqlite"),
            _folder: folder,
        }
    }

    /// A database connection whose scratch folder stays alive until after it closes.
    pub(in crate::gui::library::local) struct OpenTestLibrary {
        db: Arc<Mutex<Database>>,
        library: Arc<TestLibrary>,
    }

    impl Deref for OpenTestLibrary {
        type Target = Arc<Mutex<Database>>;

        fn deref(&self) -> &Self::Target {
            &self.db
        }
    }

    impl OpenTestLibrary {
        pub(in crate::gui::library::local) fn path(&self) -> &Path {
            &self.library.path
        }

        /// Opens an independent connection that also owns the folder.
        pub(in crate::gui::library::local) fn open_another(&self) -> Self {
            Self::open(Arc::clone(&self.library))
        }

        fn open(library: Arc<TestLibrary>) -> Self {
            let path = library.path.to_str().expect("temp path is valid UTF-8");
            let db = Database::new(Some(path)).expect("open temp test db");
            Self {
                db: Arc::new(Mutex::new(db)),
                library,
            }
        }
    }

    pub(in crate::gui::library::local) fn open_temp_db(library: TestLibrary) -> OpenTestLibrary {
        OpenTestLibrary::open(Arc::new(library))
    }

    #[test]
    fn the_test_library_lives_as_long_as_its_database() {
        use pleochroma_vault::{
            local::LOCAL_SOURCE_ID,
            model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry},
        };

        let library = open_temp_db(temp_db_path_for_test("library_lifetime"));
        let folder = library.path().parent().expect("library folder").to_path_buf();
        let url = "local://owner.asc";
        let id = library
            .lock()
            .expect("lock library")
            .save_design(
                &FacetingDiagramEntry {
                    title: "Owner".to_owned(),
                    url: url.to_owned(),
                    design_id: String::new(),
                },
                &FacetingDiagramDetail::default(),
                LOCAL_SOURCE_ID,
            )
            .expect("write library row");

        let reader = library.open_another();
        assert_eq!(library.path(), reader.path());
        assert!(!Arc::ptr_eq(&library, &reader));
        drop(library);
        assert!(folder.is_dir(), "the second connection still owns the folder");
        assert_eq!(
            reader
                .lock()
                .expect("lock reader")
                .get_diagram_full(id)
                .expect("read library row")
                .expect("the row exists")
                .url,
            url
        );
        drop(reader);
        assert!(
            !folder.exists(),
            "test folder still exists: {}",
            folder.display()
        );
    }

    #[test]
    fn a_test_folder_is_gone_after_a_panic() {
        let seen: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
        for panics in [true, false] {
            let outcome = std::panic::catch_unwind(|| {
                let folder = temp_dir_for_test("panic");
                let db = open_temp_db(temp_db_path_for_test("panic"));
                std::fs::write(folder.join("file.txt"), "x").expect("write");
                seen.lock()
                    .expect("lock")
                    .extend([folder.to_path_buf(), db.path().to_path_buf()]);
                assert!(!panics, "wanted");
            });
            assert_eq!(outcome.is_err(), panics);
        }
        let seen = seen.into_inner().expect("the paths");
        assert_eq!(seen.len(), 4);
        for path in &seen {
            assert!(!path.exists(), "{}", path.display());
        }

        let first = temp_dir_for_test("twice");
        let second = temp_dir_for_test("twice");
        assert_ne!(first.to_path_buf(), second.to_path_buf());
    }
}

#[cfg(test)]
mod tests {
    use super::{land_refresh, refresh_after_library_change};
    use crate::gui::library::status::{self, ListState};
    use crate::{
        LibraryModel, MainWindow, MessageModel,
        bridge::library::source::LibrarySource,
        gui::{
            background::Lost,
            library::{
                diagram_list::choices::{self, FilterChoices, Filters},
                search::{
                    FetchedDiagramList, bump_search_seq, refresh_diagram_list_via_source,
                },
            },
        },
        harness_support::refuse_next_thread,
        settings::WorkerSettings,
    };
    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use pleochroma_vault::{db::sqlite::Database, model::filter::AttributeRanges};
    use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
    use std::sync::{Arc, Mutex};

    fn list(total: usize) -> FetchedDiagramList {
        FetchedDiagramList {
            rows: Vec::new(),
            matched_count: total,
            excluded_for_missing_curves: 0,
            marks_lost: false,
        }
    }

    fn gears(gears: &[&str]) -> FilterChoices {
        FilterChoices {
            gears: Some(gears.iter().map(|&gear| gear.to_owned()).collect()),
            ..FilterChoices::default()
        }
    }

    /// What a refresh read, with choices that cannot be read and a list of `total` designs.
    fn read(total: usize) -> (FilterChoices, anyhow::Result<FetchedDiagramList>) {
        (FilterChoices::default(), Ok(list(total)))
    }

    #[test]
    fn a_refresh_shows_its_list_or_asks_for_a_new_one() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();

            assert!(!land_refresh(&ui, &bump_search_seq(&ui), 0, Ok(read(7))));
            assert_eq!(library.get_matched_count(), 7);

            let _ = choices::show(&ui, &gears(&["96"]), Filters::Reset);
            library.set_selected_gear_index(1);
            let gone = Ok((gears(&[]), Ok(list(9))));
            assert!(land_refresh(&ui, &bump_search_seq(&ui), 0, gone));
            assert_eq!(library.get_matched_count(), 7);
            assert_eq!(library.get_selected_gear_index(), 0);
            assert_eq!(
                ui.get_toast_message(),
                "No design has the gear 96 any more. The Gear filter is off again."
            );
            assert_eq!(ui.global::<MessageModel>().get_kind(), "info");

            let failed = Ok((FilterChoices::default(), Err(anyhow::anyhow!("locked"))));
            assert!(!land_refresh(&ui, &bump_search_seq(&ui), 0, failed));
            assert_eq!(
                library.get_list_status(),
                "The library could not be searched: locked"
            );

            assert!(!land_refresh(&ui, &bump_search_seq(&ui), 0, Ok(read(8))));
            assert_eq!(library.get_matched_count(), 8);
            assert_eq!(library.get_list_status(), "");

            for (lost, sentence) in [
                (
                    Lost::Panicked,
                    "The library list could not be refreshed: the work stopped because of an \
                     internal error.",
                ),
                (
                    Lost::NotStarted("refused".into()),
                    "The library list could not be refreshed: the worker thread could not be \
                     created (refused).",
                ),
            ] {
                assert!(!land_refresh(&ui, &bump_search_seq(&ui), 0, Err(lost)));
                assert_eq!(library.get_list_status(), sentence);
                assert_eq!(ui.get_toast_message(), sentence);
                assert_eq!(ui.global::<MessageModel>().get_kind(), "error");
            }

            assert!(!land_refresh(&ui, &bump_search_seq(&ui), 0, Ok(read(10))));
            assert_eq!(library.get_matched_count(), 10);
            assert_eq!(library.get_list_status(), "");

            let seq = bump_search_seq(&ui);
            let _newer = bump_search_seq(&ui);
            let late = Ok((gears(&["80"]), Ok(list(11))));
            assert!(!land_refresh(&ui, &seq, 0, late));
            assert_eq!(library.get_matched_count(), 10);
            assert_eq!(offered_gears(&ui), ["All Gears", "80"]);
        });
    }

    fn offered_gears(ui: &MainWindow) -> Vec<String> {
        ui.global::<LibraryModel>()
            .get_gear_options()
            .iter()
            .map(|gear| gear.to_string())
            .collect()
    }

    /// What a refresh read with the gear 80 and facet counts up to `facets`.
    fn with_facets(facets: i64) -> FilterChoices {
        FilterChoices {
            ranges: Some(AttributeRanges {
                ri: (1.5, 1.8),
                lw_ratio: (1.0, 2.0),
                volume: (1.0, 5.0),
                facets: (1, facets),
                left_out: Vec::new(),
            }),
            ..gears(&["80"])
        }
    }

    fn facets_bound(ui: &MainWindow) -> f32 {
        ui.global::<LibraryModel>().get_facets_bounds_max()
    }

    #[test]
    fn the_choices_land_although_a_newer_search_owns_the_list() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let _ = choices::show(&ui, &with_facets(50), Filters::Reset);
            library.set_total_count(1);
            let seq = bump_search_seq(&ui);
            let _typed = bump_search_seq(&ui);

            let answer = Ok((with_facets(90), Ok(list(2))));
            assert!(!land_refresh(&ui, &seq, 0, answer));

            assert!((facets_bound(&ui) - 90.0).abs() < f32::EPSILON);
            assert_eq!(offered_gears(&ui), ["All Gears", "80"]);
            assert_eq!(library.get_total_count(), 1);
        });
    }

    #[test]
    fn a_refresh_for_another_library_changes_nothing() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let start = FilterChoices {
                gears: Some(vec!["96".to_owned()]),
                ..with_facets(50)
            };
            let _ = choices::show(&ui, &start, Filters::Reset);
            library.set_selected_gear_index(1);
            library.set_total_count(1);
            library.set_list_status("as before".into());
            let seq = bump_search_seq(&ui);
            library.set_source_epoch(library.get_source_epoch() + 1);
            ui.set_toast_visible(false);

            let answer = Ok((with_facets(90), Ok(list(2))));
            assert!(!land_refresh(&ui, &seq, 0, answer));
            assert!(!land_refresh(&ui, &seq, 0, Err(Lost::Panicked)));

            assert!(!ui.get_toast_visible());
            assert!((facets_bound(&ui) - 50.0).abs() < f32::EPSILON);
            assert_eq!(offered_gears(&ui), ["All Gears", "96"]);
            assert_eq!(library.get_selected_gear_index(), 1);
            assert_eq!(library.get_total_count(), 1);
            assert_eq!(library.get_list_status(), "as before");
        });
    }

    #[test]
    fn a_lost_refresh_leaves_the_line_of_a_newer_search_alone() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let seq = bump_search_seq(&ui);
            let _newer = bump_search_seq(&ui);
            library.set_list_status("Searching...".into());

            assert!(!land_refresh(&ui, &seq, 0, Err(Lost::Panicked)));

            assert_eq!(
                ui.get_toast_message(),
                "The library list could not be refreshed: the work stopped because of an \
                 internal error."
            );
            assert_eq!(ui.global::<MessageModel>().get_kind(), "error");
            assert_eq!(library.get_list_status(), "Searching...");
        });
    }

    #[test]
    fn a_refresh_and_a_loss_end_a_running_search() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();

            status::set_list(&ui, &ListState::Searching);
            let seq = bump_search_seq(&ui);
            assert!(!land_refresh(&ui, &seq, 0, Ok(read(2))));
            assert!(!library.get_searching());
            assert_eq!(library.get_list_status(), "");

            status::set_list(&ui, &ListState::Searching);
            assert!(!land_refresh(&ui, &seq, 0, Err(Lost::Panicked)));
            assert!(!library.get_searching());
            assert_eq!(
                library.get_list_status().as_str(),
                Lost::Panicked.sentence("The library list could not be refreshed")
            );
        });
    }

    /// The refresh returns while someone else holds the library: nothing is read in the call.
    #[test]
    fn a_refresh_reads_nothing_inside_the_call() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let db = Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("an in-memory library"),
            ));
            let source = Arc::new(Mutex::new(LibrarySource::Local));
            let tags = vec![SharedString::from("keep")];
            library.set_all_tags(ModelRc::new(VecModel::from(tags)));
            let request = library.get_local_search_request();
            let guard = db.lock().expect("the library");
            let fault = refuse_next_thread("library-refresh");

            refresh_after_library_change(&ui, &db, &source);

            assert!(fault.reached());
            let shown: Vec<SharedString> = library.get_all_tags().iter().collect();
            assert_eq!(shown, ["keep"]);
            assert_eq!(library.get_local_search_request(), request + 1);
            drop(guard);

            let remote = Arc::new(Mutex::new(LibrarySource::Remote(WorkerSettings::default())));
            let fault = refuse_next_thread("library-refresh");
            refresh_after_library_change(&ui, &db, &remote);
            assert!(fault.withdraw(), "the local library was refreshed");
        });
    }

    #[test]
    fn a_pause_from_before_the_write_starts_no_second_search() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let db = Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("an in-memory library"),
            ));
            let source = Arc::new(Mutex::new(LibrarySource::Local));
            refresh_diagram_list_via_source(&ui, &db, &source);
            let fault = refuse_next_thread("library-refresh");

            refresh_after_library_change(&ui, &db, &source);
            assert!(fault.reached());
            let asked = ui.global::<LibraryModel>().get_local_search_request();
            drop(fault);
            pump(500);

            assert_eq!(
                ui.global::<LibraryModel>().get_local_search_request(),
                asked,
                "no search started"
            );
        });
    }
}
