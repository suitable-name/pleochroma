//! Background design counting for the rough planner dialog.

use super::{
    format::to_i32,
    host::{Host, on_owner},
    inputs::sorted_unique,
    session::REMOTE_MESSAGE,
};
use crate::{
    MainWindow, RoughPlanModel,
    bridge::library::source::LibrarySource,
    gui::{
        background::{Asked, Lost, run_in_background},
        library::search::{FilterSnapshot, resolve_filtered_entry_ids},
        messages::{self, MessageKind},
    },
};
use pleochroma_editor::rough_planner::texts::group_thousands;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
};
use tracing::warn;

/// Whether the active library is a remote one (which the planner cannot use).
pub fn is_remote(source: &Mutex<LibrarySource>) -> bool {
    source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_remote()
}

/// Told once when the counts could not be taken.
const COUNTS_LOST: &str = "The designs could not be counted, because the library could not be \
                           read. They are counted again with the next search of the library \
                           and when you plan.";

/// What the window knows about one design count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Count {
    /// The answer is outstanding.
    Counting,
    /// The list was read and holds this many designs.
    Known(usize),
    /// A list could not be read.
    Failed,
}

impl Count {
    /// The text the window shows: the number with thousands separators, or the state.
    #[must_use]
    fn text(self) -> String {
        match self {
            Self::Counting => "counting...".to_string(),
            Self::Known(count) => group_thousands(count),
            Self::Failed => "not counted".to_string(),
        }
    }

    /// The number of the model: -1 while counting, -2 for a count that failed.
    #[must_use]
    fn number(self) -> i32 {
        match self {
            Self::Counting => -1,
            Self::Known(count) => to_i32(count),
            Self::Failed => -2,
        }
    }
}

/// Shows the two design counts: the numbers and their grouped texts together, so the
/// window never pairs a number with the text of another.
fn show_counts(model: &RoughPlanModel<'_>, filter: Count, library: Count) {
    model.set_filter_count(filter.number());
    model.set_filter_count_text(filter.text().into());
    model.set_library_count(library.number());
    model.set_library_count_text(library.text().into());
}

/// How many of `ids` a plan would use: those that are not in `excluded`, the designs
/// excluded from the planner.
pub(super) fn plannable_count(ids: &[i64], excluded: &BTreeSet<i64>) -> usize {
    ids.iter().filter(|id| !excluded.contains(id)).count()
}

/// The count of `ids` a plan would use; [`Count::Failed`] when the ids or the excluded
/// designs could not be read.
fn count_of(ids: Option<&[i64]>, excluded: Option<&BTreeSet<i64>>) -> Count {
    match (ids, excluded) {
        (Some(ids), Some(excluded)) => Count::Known(plannable_count(ids, excluded)),
        _ => Count::Failed,
    }
}

/// The id lists the counts are taken from; a list that could not be read is `None`.
#[derive(Debug, Default, PartialEq, Eq)]
struct CountedIds {
    filter: Option<Vec<i64>>,
    library: Option<Vec<i64>>,
    excluded: Option<BTreeSet<i64>>,
}

/// Reads the lists through a connection of its own to `read_path` (one snapshot), so the
/// library-wide queries do not hold the shared lock.
fn read_counted_ids(
    read_path: Option<&str>,
    db: &Mutex<Database>,
    snapshot: &FilterSnapshot,
) -> CountedIds {
    let read = Database::with_read_connection_for(read_path, db, |library| {
        library.in_read_snapshot(|library| CountedIds {
            filter: resolve_filtered_entry_ids(library, snapshot)
                .map(sorted_unique)
                .inspect_err(|e| warn!("Rough planner: could not count the filtered designs: {e}"))
                .ok(),
            library: library
                .all_entry_ids()
                .inspect_err(|e| warn!("Rough planner: could not count the library: {e}"))
                .ok()
                .map(sorted_unique),
            excluded: library
                .planner_excluded_ids()
                .inspect_err(|e| warn!("Rough planner: could not read the excluded designs: {e}"))
                .ok(),
        })
    });
    read.inspect_err(|e| warn!("Rough planner: could not read the library for its counts: {e}"))
        .unwrap_or_default()
}

/// Which filter the shown counts were asked for, and whether they have to be asked for again.
#[derive(Default)]
pub(super) struct CountWatch {
    asked_for: Option<FilterSnapshot>,
    waiting: bool,
    failed: bool,
}

impl CountWatch {
    /// The counts were asked for `filter`; what failed before stays failed until an answer.
    pub(super) fn asked(&mut self, filter: FilterSnapshot) {
        self.asked_for = Some(filter);
        self.waiting = true;
    }

    /// Nothing is counted (a remote library).
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    /// The answer arrived; `true` for the first failure in a row.
    pub(super) const fn landed(&mut self, ok: bool) -> bool {
        let first_failure = !ok && !self.failed;
        self.waiting = false;
        self.failed = !ok;
        first_failure
    }

    /// Whether the counts have to be asked for `now`: another filter, or a failed count with
    /// no question outstanding.
    #[must_use]
    pub(super) fn due(&self, now: &FilterSnapshot) -> bool {
        self.asked_for.as_ref() != Some(now) || (self.failed && !self.waiting)
    }
}

/// The background half of the counts: reads the filter's ids, the whole library's and the
/// excluded designs off the UI thread; the answer lands in [`land_counts`]. The counts leave
/// out the designs excluded from the planner, so they say what Plan will use.
fn spawn_count_query(host: &Host, snapshot: FilterSnapshot, asked: Asked) {
    let db = Arc::clone(&host.db);
    let owner = Arc::clone(&host.owner);
    run_in_background(
        "rough-plan-count",
        &host.window,
        move || read_counted_ids(crate::gui::reader_path().as_deref(), &db, &snapshot),
        move |_window, answer| on_owner(&owner, |host| land_counts(host, &asked, answer)),
    );
}

/// Shows what a count query found, unless a newer one was asked. A lost worker knows no list.
fn land_counts(host: &Host, asked: &Asked, answer: Result<CountedIds, Lost>) {
    if !asked.still_wanted() {
        return;
    }
    let ids = answer
        .inspect_err(|lost| {
            warn!(
                "Rough planner: {}",
                lost.sentence("the designs could not be counted")
            );
        })
        .unwrap_or_default();
    let filter = count_of(ids.filter.as_deref(), ids.excluded.as_ref());
    let library = count_of(ids.library.as_deref(), ids.excluded.as_ref());
    show_counts(&host.window.global::<RoughPlanModel>(), filter, library);
    let ok = filter != Count::Failed && library != Count::Failed;
    if host.session.borrow_mut().count_watch.landed(ok) {
        messages::tell_in(&host.window, COUNTS_LOST, MessageKind::Warning);
    }
}

/// Makes the window's error line agree with the library source: a remote library shows
/// [`REMOTE_MESSAGE`] (replacing whatever was there), a local one clears it again when
/// that is what the line says and leaves any other message alone.
pub fn sync_remote_message(model: &RoughPlanModel<'_>, remote: bool) {
    if remote {
        model.set_error_text(REMOTE_MESSAGE.into());
    } else if model.get_error_text().as_str() == REMOTE_MESSAGE {
        model.set_error_text("".into());
    }
}

/// Starts the two design counts for the planner window. A remote library gets the red
/// "switch" line and zero counts; a local one has its counts filled in a moment later by
/// [`spawn_count_query`], so the UI thread never waits on the database. The library
/// filter is read off the main window and remembered, so a later change of it can be
/// noticed. A count that failed keeps reading so until the new answer is in.
///
/// The counts are a display hint: they leave out the designs excluded from the planner,
/// as the plan does. The candidate ids a plan uses are resolved again when Plan is
/// pressed, so a count that is out of date never changes what gets planned.
pub(super) fn refresh_counts(main: &MainWindow, host: &Host) {
    let model = host.window.global::<RoughPlanModel>();
    if is_remote(&host.source) {
        {
            let mut session = host.session.borrow_mut();
            session.count_question.withdraw();
            session.count_watch.forget();
        }
        show_counts(&model, Count::Known(0), Count::Known(0));
        sync_remote_message(&model, true);
        return;
    }
    sync_remote_message(&model, false);
    let snapshot = FilterSnapshot::capture(main);
    let (asked, failed) = {
        let mut session = host.session.borrow_mut();
        session.count_watch.asked(snapshot.clone());
        (session.count_question.ask(), session.count_watch.failed)
    };
    if !failed {
        // A reopened dialog never shows the previous counts.
        show_counts(&model, Count::Counting, Count::Counting);
    }
    spawn_count_query(host, snapshot, asked);
}

/// Asks for fresh counts when the main window's library filter differs from the one the
/// shown counts were asked for, or when they could not be taken. Does nothing for a remote
/// library or while a plan runs (the run has its candidate designs already). Cheap when
/// nothing is due: it only reads the filter controls.
pub(super) fn refresh_counts_if_filter_changed(main: &MainWindow, host: &Host) {
    if host.window.global::<RoughPlanModel>().get_running() || is_remote(&host.source) {
        return;
    }
    let now = FilterSnapshot::capture(main);
    let due = host.session.borrow().count_watch.due(&now);
    if due {
        refresh_counts(main, host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
    };
    use crate::{LibraryModel, MessageModel, settings::WorkerSettings};

    fn snapshot(search: &str) -> FilterSnapshot {
        FilterSnapshot {
            search: search.to_string(),
            clean_shape: "All".to_string(),
            clean_gear: "All".to_string(),
            range: pleochroma_vault::model::filter::RangeFilter::default(),
            local_only: false,
            tag_filter_name: None,
            id_filter: None,
        }
    }

    /// A library file at `path` with two designs, and their ids.
    fn two_designs(path: &str) -> (Database, Vec<i64>) {
        let library = Database::new(Some(path)).expect("opens");
        let ids = ["a", "b"]
            .iter()
            .map(|label| {
                library
                    .save_diagram_entry(
                        &pleochroma_vault::model::entry::FacetingDiagramEntry {
                            title: format!("Counted {label}"),
                            url: format!("local://counted-{label}.asc"),
                            design_id: String::new(),
                        },
                        "local-import",
                    )
                    .expect("entry saved")
            })
            .collect();
        (library, ids)
    }

    #[test]
    fn a_list_that_could_not_be_read_is_not_an_empty_one() {
        let none = BTreeSet::new();
        let four = BTreeSet::from([4]);
        for (ids, excluded, expected) in [
            (Some(&[2, 4, 6][..]), Some(&four), Count::Known(2)),
            (Some(&[][..]), Some(&none), Count::Known(0)),
            (None, Some(&none), Count::Failed),
            (Some(&[2][..]), None, Count::Failed),
            (None, None, Count::Failed),
        ] {
            assert_eq!(count_of(ids, excluded), expected, "{ids:?} {excluded:?}");
        }
        for (count, text, number) in [
            (Count::Counting, "counting...", -1),
            (Count::Known(0), "0", 0),
            (Count::Known(1), "1", 1),
            (Count::Known(999), "999", 999),
            (Count::Known(1_234), "1,234", 1_234),
            (Count::Known(1_234_567), "1,234,567", 1_234_567),
            (Count::Failed, "not counted", -2),
        ] {
            assert_eq!(count.text(), text);
            assert_eq!(count.number(), number);
        }
    }

    #[test]
    fn a_damaged_library_gives_no_count() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("library.sqlite");
        let path = path.to_str().expect("a UTF-8 path");
        let (library, _ids) = two_designs(path);
        let db = Mutex::new(library);
        let second = rusqlite::Connection::open(path).expect("a second connection");
        second
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 DROP TABLE diagram_planner_exclusions;
                 CREATE TABLE diagram_planner_exclusions (other INTEGER);",
            )
            .expect("the marks are damaged");
        let counts = |found: &CountedIds| {
            (
                count_of(found.filter.as_deref(), found.excluded.as_ref()),
                count_of(found.library.as_deref(), found.excluded.as_ref()),
            )
        };

        let found = read_counted_ids(Some(path), &db, &snapshot(""));
        assert_eq!(found.excluded, None);
        assert_eq!(found.library.as_ref().map(Vec::len), Some(2));
        assert_eq!(counts(&found), (Count::Failed, Count::Failed));

        second
            .execute_batch("DROP TABLE diagram_entries;")
            .expect("the designs are gone");
        let found = read_counted_ids(Some(path), &db, &snapshot(""));
        assert_eq!(found.library, None);
        assert_eq!(found.filter, None);
    }

    #[test]
    fn a_failed_count_is_asked_for_again_with_the_next_library_list() {
        let (a, b) = (snapshot(""), snapshot("oval"));
        let mut watch = CountWatch::default();
        assert!(watch.due(&a), "never asked");

        watch.asked(a.clone());
        assert!(!watch.landed(true));
        for _ in 0..20 {
            assert!(!watch.due(&a));
        }
        assert!(watch.due(&b));

        watch.asked(a.clone());
        assert!(watch.landed(false), "the first failure");
        assert!(watch.due(&a));
        assert!(watch.due(&a), "asking changes nothing");
        assert!(watch.due(&b));

        watch.asked(a.clone());
        assert!(!watch.landed(false), "told already");
        assert!(watch.due(&a));

        watch.asked(a.clone());
        for _ in 0..20 {
            assert!(!watch.due(&a), "the question is still open");
        }
        assert!(watch.due(&b));

        watch.asked(a.clone());
        assert!(!watch.landed(true));
        watch.asked(a.clone());
        assert!(watch.landed(false), "a new failure");

        watch.forget();
        assert!(watch.due(&a));

        the_next_library_list_asks_a_failed_count_again();
    }

    fn the_next_library_list_asks_a_failed_count_again() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (main, host) = host_for_test(&memory_db());
            ComponentHandle::show(&host.window).expect("the planner shows");
            let model = host.window.global::<RoughPlanModel>();
            let ask = || host.session.borrow().count_question.ask();
            refresh_counts(&main, &host);
            land_counts(&host, &ask(), Err(Lost::Panicked));

            let noted = ask();
            crate::gui::rough_plan::library_list_changed();
            assert!(!noted.still_wanted(), "a new question was asked");
            assert_eq!(model.get_filter_count_text().as_str(), "not counted");
            assert_eq!(model.get_library_count_text().as_str(), "not counted");

            let noted = ask();
            crate::gui::rough_plan::library_list_changed();
            assert!(noted.still_wanted(), "the answer is still outstanding");
            close_planner_window();
        });
    }

    #[test]
    fn a_count_that_failed_is_shown_and_told_once() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (main, host) = host_for_test(&memory_db());
            ComponentHandle::show(&host.window).expect("the planner shows");
            let model = host.window.global::<RoughPlanModel>();
            let said = host.window.global::<MessageModel>();
            let texts = || {
                (
                    model.get_filter_count_text().to_string(),
                    model.get_library_count_text().to_string(),
                )
            };
            let both = |filter: &str, library: &str| (filter.to_string(), library.to_string());
            let ask = || host.session.borrow().count_question.ask();
            let good = || CountedIds {
                filter: Some(vec![1]),
                library: Some(vec![1, 2, 3]),
                excluded: Some([2].into()),
            };

            refresh_counts(&main, &host);
            assert_eq!(texts(), both("counting...", "counting..."));
            land_counts(&host, &ask(), Ok(good()));
            assert_eq!(texts(), both("1", "2"));
            assert_eq!(said.get_text().as_str(), "");

            let lost_filter = CountedIds {
                filter: None,
                ..good()
            };
            land_counts(&host, &ask(), Ok(lost_filter));
            assert_eq!(texts(), both("not counted", "2"));
            assert_eq!(said.get_text().as_str(), COUNTS_LOST);
            assert_eq!(said.get_kind().as_str(), "warning");

            said.invoke_dismiss_newest();
            refresh_counts(&main, &host);
            assert_eq!(texts(), both("not counted", "2"));
            land_counts(&host, &ask(), Err(Lost::Panicked));
            assert_eq!(texts(), both("not counted", "not counted"));
            assert_eq!(said.get_text().as_str(), "");

            let old = ask();
            let _newer = ask();
            land_counts(&host, &old, Ok(good()));
            assert_eq!(texts(), both("not counted", "not counted"));

            *host.source.lock().expect("the source") =
                LibrarySource::Remote(WorkerSettings::default());
            refresh_counts(&main, &host);
            assert_eq!(texts(), both("0", "0"));
            assert_eq!(model.get_error_text().as_str(), REMOTE_MESSAGE);
            let watch = &host.session.borrow().count_watch;
            assert!(watch.due(&FilterSnapshot::capture(&main)));
            assert!(watch.due(&snapshot("oval")));
            close_planner_window();
        });
    }

    #[test]
    fn the_watch_asks_only_a_local_library_at_rest() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (main, host) = host_for_test(&memory_db());
            let model = host.window.global::<RoughPlanModel>();
            {
                let mut session = host.session.borrow_mut();
                session.count_watch.asked(FilterSnapshot::capture(&main));
                session.count_watch.landed(true);
            }
            show_counts(&model, Count::Known(7), Count::Known(9));
            let shown = || model.get_filter_count_text().to_string();

            model.set_running(true);
            refresh_counts_if_filter_changed(&main, &host);
            assert_eq!(shown(), "7", "a plan runs");
            model.set_running(false);

            *host.source.lock().expect("the source") =
                LibrarySource::Remote(WorkerSettings::default());
            refresh_counts_if_filter_changed(&main, &host);
            assert_eq!(shown(), "7", "a remote library");
            *host.source.lock().expect("the source") = LibrarySource::Local;

            refresh_counts_if_filter_changed(&main, &host);
            assert_eq!(shown(), "7", "nothing is due");

            main.global::<LibraryModel>().set_search_text("oval".into());
            refresh_counts_if_filter_changed(&main, &host);
            assert_eq!(shown(), "counting...");
            close_planner_window();
        });
    }

    #[test]
    fn the_planner_lists_the_ids_sorted_and_once() {
        let library = Database::new(Some(":memory:")).expect("opens");
        let ids: Vec<i64> = ["Round Alpha", "Round Bravo", "Oval Gamma"]
            .iter()
            .map(|title| {
                library
                    .save_diagram_entry(
                        &pleochroma_vault::model::entry::FacetingDiagramEntry {
                            title: (*title).to_string(),
                            url: format!("local://{title}.asc"),
                            design_id: String::new(),
                        },
                        "local-import",
                    )
                    .expect("entry saved")
            })
            .collect();
        let listed = |tag: Option<&str>| {
            let snapshot = FilterSnapshot {
                search: "round".to_string(),
                clean_shape: "All".to_string(),
                clean_gear: "All".to_string(),
                range: pleochroma_vault::model::filter::RangeFilter::default(),
                local_only: false,
                tag_filter_name: tag.map(str::to_string),
                id_filter: None,
            };
            resolve_filtered_entry_ids(&library, &snapshot)
                .map(sorted_unique)
                .map_err(|e| e.to_string())
        };

        let mut expected = vec![ids[0], ids[1]];
        expected.sort_unstable();
        assert_eq!(listed(None), Ok(expected));
        assert_eq!(
            listed(Some("Deleted Tag")),
            Err(
                "The tag \"Deleted Tag\" no longer exists. Choose another tag or clear the tag \
                 filter."
                    .to_string()
            )
        );
    }

    #[test]
    fn the_plannable_count_leaves_out_the_excluded_designs() {
        let ids = [2, 4, 6, 8];
        // Nothing excluded: every id counts.
        assert_eq!(plannable_count(&ids, &BTreeSet::new()), 4);
        // Some excluded: only those present in the list are taken off.
        assert_eq!(plannable_count(&ids, &BTreeSet::from([4, 8])), 2);
        // Ids that are not in the list change nothing.
        assert_eq!(plannable_count(&ids, &BTreeSet::from([1, 3, 99])), 4);
        // All excluded, and a longer excluded set than the list.
        assert_eq!(plannable_count(&ids, &BTreeSet::from([2, 4, 6, 8])), 0);
        assert_eq!(
            plannable_count(&ids, &BTreeSet::from([1, 2, 4, 6, 8, 9])),
            0
        );
        // An empty list has nothing to count.
        assert_eq!(plannable_count(&[], &BTreeSet::from([1])), 0);
    }

    /// The design library's lock: the id lists of the counts are read through a
    /// connection of their own, so they arrive while another holder keeps the shared lock. It
    /// fails (no answer while the lock is held) when the counts take that lock.
    #[test]
    fn the_counts_are_read_without_the_library_lock() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("library.sqlite");
        let path = path.to_str().expect("a UTF-8 path");
        let library = Database::new(Some(path)).expect("opens");
        let ids: Vec<i64> = ["a", "b"]
            .iter()
            .map(|label| {
                library
                    .save_diagram_entry(
                        &pleochroma_vault::model::entry::FacetingDiagramEntry {
                            title: format!("Counted {label}"),
                            url: format!("local://counted-{label}.asc"),
                            design_id: String::new(),
                        },
                        "local-import",
                    )
                    .expect("entry saved")
            })
            .collect();
        library
            .set_planner_excluded(ids[1], true)
            .expect("the design exists");
        let db = Mutex::new(library);
        let snapshot = FilterSnapshot {
            search: String::new(),
            clean_shape: "All".to_string(),
            clean_gear: "All".to_string(),
            range: pleochroma_vault::model::filter::RangeFilter::default(),
            local_only: false,
            tag_filter_name: None,
            id_filter: Some(vec![ids[0]]),
        };
        let expected = CountedIds {
            filter: Some(vec![ids[0]]),
            library: Some(ids.clone()),
            excluded: Some(BTreeSet::from([ids[1]])),
        };

        let found =
            crate::gui::answer_while_locked(&db, || read_counted_ids(Some(path), &db, &snapshot));
        assert_eq!(found.as_ref(), Some(&expected));
        // Control: the same lists through the shared handle.
        assert_eq!(read_counted_ids(None, &db, &snapshot), expected);
    }
}
