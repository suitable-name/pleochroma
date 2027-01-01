//! The "regenerate for the filtered set" library actions: resolving the panel's
//! filtered set off the UI thread and handing it to the batch confirm step.

use crate::gui::messages::MessageKind;
use crate::{
    LibraryModel, MainWindow,
    bridge::library::source::LibrarySource,
    gui::{
        background::{Lost, run_in_background},
        batch::regenerate_all::{
            OfferEnv, OfferScope, offer_preview_regeneration, offer_tilt_regeneration,
            refused_for_remote_library,
        },
        library::{
            read_access::with_read_db,
            search::{FilterSnapshot, resolve_filtered_entry_ids},
            status::{self, StatusLines, StatusOwner},
        },
        show_toast,
    },
    settings::SettingsPersister,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Wires `LibraryModel::regenerate_previews_for_filtered_set` and
/// `regenerate_tilt_curves_for_filtered_set`, which regenerate the designs in the panel's
/// current search and filter set.
///
/// Each callback resolves the set on a worker ([`resolve_filtered_set_async`]) and passes it
/// to the batch's existing confirm step, so no batch logic is duplicated. The two share one busy
/// state, which belongs to this window. Under a
/// [`LibrarySource::Remote`] session it refuses with a toast. [`Database::matching_entry_ids`]
/// sees only the local catalogue, so running there would act on unrelated local ids.
///
/// An empty set shows a toast as well, since the confirm step skips it silently.
pub(in crate::gui) fn setup_regenerate_filtered_set_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    settings: &Arc<SettingsPersister>,
) {
    let env_previews = OfferEnv {
        db: Arc::clone(db),
        settings: Arc::clone(settings),
    };
    let source_previews = Arc::clone(source);
    let ui_weak_previews = ui.as_weak();
    let busy = Rc::new(Cell::new(false));
    let busy_previews = Rc::clone(&busy);
    ui.global::<LibraryModel>()
        .on_regenerate_previews_for_filtered_set(move || {
            let Some(ui) = ui_weak_previews.upgrade() else {
                return;
            };
            let env = env_previews.clone();
            resolve_filtered_set_async(
                &ui,
                &env_previews.db,
                &source_previews,
                &busy_previews,
                move |ui: &MainWindow, ids: Vec<i64>| {
                    offer_preview_regeneration(ui, &env, OfferScope::Designs(ids));
                },
            );
        });

    let db_tilt = Arc::clone(db);
    let source_tilt = Arc::clone(source);
    let ui_weak_tilt = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_regenerate_tilt_curves_for_filtered_set(move || {
            let Some(ui) = ui_weak_tilt.upgrade() else {
                return;
            };
            let db = Arc::clone(&db_tilt);
            resolve_filtered_set_async(
                &ui,
                &db_tilt,
                &source_tilt,
                &busy,
                move |ui: &MainWindow, ids: Vec<i64>| {
                    offer_tilt_regeneration(ui, &db, OfferScope::Designs(ids));
                },
            );
        });
}

/// What [`admit`] decides for one click on a "regenerate for the filtered set" action.
#[derive(Debug, PartialEq, Eq)]
enum Admission {
    /// Start resolving.
    Admit,
    /// A previous click's resolution has not finished.
    StillResolving,
    /// The library is a remote worker's; the local filtered set does not apply.
    RemoteSource,
}

/// The pure admission decision for [`resolve_filtered_set_async`]. The remote refusal
/// wins: its message tells the cutter what to change, the in-flight one only to wait.
const fn admit(in_flight: bool, is_remote: bool) -> Admission {
    if is_remote {
        Admission::RemoteSource
    } else if in_flight {
        Admission::StillResolving
    } else {
        Admission::Admit
    }
}

/// Its own line while the filtered set resolves.
const RESOLVING: &str = "Resolving the filtered set...";

/// How a finished resolution continues.
#[derive(Debug, PartialEq, Eq)]
enum Settled {
    /// The source or the filters moved on: the result describes another set.
    Changed,
    /// No design matches.
    Empty,
    /// The ids to act on.
    Ready(Vec<i64>),
    /// The query failed or its worker was lost.
    Failed(String),
}

/// Ends a resolution. The "Resolving..." line is emptied on every outcome, before the outcome is
/// acted on, so it can never stay on screen after the work is over.
fn settle<E: std::fmt::Display>(
    lines: &mut StatusLines,
    still_local: bool,
    unchanged: bool,
    resolved: Result<Vec<i64>, E>,
) -> Settled {
    lines.clear(StatusOwner::FilteredSet);
    if !still_local || !unchanged {
        return Settled::Changed;
    }
    match resolved {
        Ok(ids) if ids.is_empty() => Settled::Empty,
        Ok(ids) => Settled::Ready(ids),
        Err(e) => Settled::Failed(e.to_string()),
    }
}

/// Ends the work of a resolution: the window is free for the next one, and [`settle`] says how
/// this one continues. A lost worker and a failed query each become a whole sentence.
fn finish(
    lines: &mut StatusLines,
    busy: &Cell<bool>,
    still_local: bool,
    unchanged: bool,
    answer: Result<Result<Vec<i64>, String>, Lost>,
) -> Settled {
    busy.set(false);
    let resolved = match answer {
        Ok(result) => {
            result.map_err(|error| format!("Could not resolve the filtered set: {error}"))
        }
        Err(lost) => Err(lost.sentence("The filtered designs could not be collected")),
    };
    settle(lines, still_local, unchanged, resolved)
}

/// The shared body of both regenerate handlers.
///
/// It applies the remote-source guard, runs the query on a worker over a read-only connection,
/// and shows toasts for an empty result or a failure. `on_ready` runs on the UI thread with the
/// non-empty id list. `busy` is set from here until the answer has landed, also when the
/// worker's start is refused or it panics.
///
/// The filter state is captured as a [`FilterSnapshot`] before the worker starts. When the
/// worker finishes, the result is used only if the source is still local and the filters are
/// unchanged. Otherwise the cutter is asked to run the action again, so no dialog opens for
/// the wrong set. Only one resolution runs at a time in a window. The result is not capped.
fn resolve_filtered_set_async(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    busy: &Rc<Cell<bool>>,
    on_ready: impl FnOnce(&MainWindow, Vec<i64>) + 'static,
) {
    let is_remote = source
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_remote();
    match admit(busy.get(), is_remote) {
        Admission::RemoteSource => {
            refused_for_remote_library(ui, source, "regenerate designs for the filtered set");
            return;
        }
        Admission::StillResolving => {
            show_toast(ui, "Still resolving the filtered set.", MessageKind::Info);
            return;
        }
        Admission::Admit => {}
    }
    let snapshot = FilterSnapshot::capture(ui);
    busy.set(true);
    status::update(ui, |lines| lines.set(StatusOwner::FilteredSet, RESOLVING));

    let db = Arc::clone(db);
    let wanted = snapshot.clone();
    let work = move || {
        with_read_db(&db, |db| resolve_filtered_entry_ids(db, &wanted))
            .map_err(|error| error.to_string())
    };
    let source = Arc::clone(source);
    let busy = Rc::clone(busy);
    run_in_background("library-filtered-set", ui, work, move |ui: &MainWindow, answer| {
        let still_local = !source
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_remote();
        let unchanged = FilterSnapshot::capture(ui) == snapshot;
        match status::update(ui, |lines| {
            finish(lines, &busy, still_local, unchanged, answer)
        }) {
            Settled::Changed => {
                show_toast(ui, "The filters changed; run the action again.", MessageKind::Info);
            }
            Settled::Empty => {
                show_toast(ui, "No designs match the current filters.", MessageKind::Info);
            }
            Settled::Ready(ids) => on_ready(ui, ids),
            Settled::Failed(sentence) => show_toast(ui, &sentence, MessageKind::Error),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        Admission, RESOLVING, Settled, admit, finish, settle,
        setup_regenerate_filtered_set_callbacks,
    };
    use crate::{
        LibraryModel, MainWindow,
        bridge::library::source::LibrarySource,
        gui::{
            background::Lost,
            library::status::{ListState, StatusLines, StatusOwner},
            window_local,
        },
        harness_support::refuse_next_thread,
        settings::{SettingsFile, SettingsPersister, WorkerSettings},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::db::sqlite::Database;
    use slint::ComponentHandle;
    use std::{
        cell::Cell,
        path::Path,
        sync::{Arc, Mutex, PoisonError},
    };

    /// A window with the two filtered-set actions wired to an empty library in memory.
    fn wired(folder: &Path) -> (MainWindow, Arc<Mutex<LibrarySource>>) {
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("the library opens"),
        ));
        let settings = Arc::new(SettingsPersister::spawn(
            folder.join("settings.toml"),
            SettingsFile::default(),
        ));
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let ui = MainWindow::new().expect("the window builds");
        setup_regenerate_filtered_set_callbacks(&ui, &db, &source, &settings);
        (ui, source)
    }

    /// Every way a resolution ends frees the action and empties its line.
    #[test]
    fn every_end_of_a_resolution_frees_the_action() {
        let end = |still_local, unchanged, answer| {
            let busy = Cell::new(true);
            let mut lines = StatusLines::default();
            lines.set(StatusOwner::FilteredSet, RESOLVING);
            let settled = finish(&mut lines, &busy, still_local, unchanged, answer);
            assert!(!busy.get(), "{settled:?} left the action busy");
            assert_eq!(
                lines.line(StatusOwner::FilteredSet),
                "",
                "{settled:?} left the line behind"
            );
            settled
        };
        assert_eq!(
            end(true, true, Ok(Ok(vec![4, 9]))),
            Settled::Ready(vec![4, 9])
        );
        assert_eq!(end(true, true, Ok(Ok(vec![]))), Settled::Empty);
        assert_eq!(end(true, false, Ok(Ok(vec![1]))), Settled::Changed);
        assert_eq!(end(false, true, Ok(Ok(vec![1]))), Settled::Changed);
        assert_eq!(
            end(true, true, Ok(Err("locked".into()))),
            Settled::Failed("Could not resolve the filtered set: locked".into())
        );
        assert_eq!(
            end(true, true, Err(Lost::Panicked)),
            Settled::Failed(
                "The filtered designs could not be collected: the work stopped because of an \
                 internal error."
                    .into()
            )
        );
        let refused = end(true, true, Err(Lost::NotStarted("no thread".into())));
        assert!(
            matches!(
                &refused,
                Settled::Failed(text)
                    if text.starts_with("The filtered designs could not be collected")
                        && text.contains("no thread")
            ),
            "{refused:?}"
        );
    }

    /// A second click is refused in the window that is resolving and allowed in another one; a
    /// remote library is refused first.
    #[test]
    fn the_busy_state_belongs_to_the_window() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a temporary folder");
            let (first, _first_source) = wired(folder.path());
            let (second, second_source) = wired(folder.path());
            let library = first.global::<LibraryModel>();
            let other = second.global::<LibraryModel>();

            let fault = refuse_next_thread("library-filtered-set");
            library.invoke_regenerate_previews_for_filtered_set();
            assert!(fault.reached());
            assert_eq!(library.get_filtered_set_status().as_str(), RESOLVING);

            library.invoke_regenerate_tilt_curves_for_filtered_set();
            assert_eq!(first.get_toast_message(), "Still resolving the filtered set.");
            assert_eq!(first.get_toast_type(), "info");

            *second_source.lock().unwrap_or_else(PoisonError::into_inner) =
                LibrarySource::Remote(WorkerSettings::default());
            other.invoke_regenerate_previews_for_filtered_set();
            let remote = "Switch to the local library to regenerate designs for the filtered set.";
            assert_eq!(second.get_toast_message(), remote);
            assert_eq!(second.get_toast_type(), "warning");
            assert_eq!(other.get_filtered_set_status().as_str(), "");

            *second_source.lock().unwrap_or_else(PoisonError::into_inner) = LibrarySource::Local;
            other.invoke_regenerate_previews_for_filtered_set();
            assert_eq!(other.get_filtered_set_status().as_str(), RESOLVING);
            assert_eq!(second.get_toast_message(), remote);
            window_local::release_all();
        });
    }

    /// The "Resolving the filtered set..." line is emptied on every way a resolution can end
    /// (changed filters or source, no match, ids, a failed query). The list's line and the
    /// start-up line are never touched.
    #[test]
    fn the_resolving_line_is_cleared_on_every_outcome() {
        /// One outcome: still local, unchanged, the resolved list, what the settle reports.
        type Case = (bool, bool, Result<Vec<i64>, String>, Settled);
        let started = || {
            let mut lines = StatusLines::default();
            lines.set(StatusOwner::Bootstrap, "Library loaded: 5 designs.");
            lines.set_list_state(&ListState::Failed("x".to_owned()));
            lines.set(StatusOwner::FilteredSet, RESOLVING);
            lines
        };
        let cases: [Case; 5] = [
            (false, true, Ok(vec![1]), Settled::Changed),
            (true, false, Ok(vec![1]), Settled::Changed),
            (true, true, Ok(vec![]), Settled::Empty),
            (true, true, Ok(vec![4, 9]), Settled::Ready(vec![4, 9])),
            (
                true,
                true,
                Err("locked".to_owned()),
                Settled::Failed("locked".to_owned()),
            ),
        ];
        for (still_local, unchanged, resolved, expected) in cases {
            let mut lines = started();
            assert_eq!(
                settle(&mut lines, still_local, unchanged, resolved),
                expected
            );
            assert_eq!(
                lines.line(StatusOwner::FilteredSet),
                "",
                "{expected:?} left the line behind"
            );
            assert_eq!(lines.list(), "x");
            assert_eq!(lines.visible(), "x");
        }
    }

    #[test]
    fn a_second_click_while_resolving_is_refused() {
        assert_eq!(admit(true, false), Admission::StillResolving);
        assert_eq!(admit(false, false), Admission::Admit);
    }

    #[test]
    fn a_remote_source_is_refused_before_the_in_flight_check() {
        assert_eq!(admit(false, true), Admission::RemoteSource);
        assert_eq!(admit(true, true), Admission::RemoteSource);
    }
}
