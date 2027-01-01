use super::*;
use crate::{
    gui::{
        answer_while_locked,
        batch::{ScanDb, frosting_scan::read_or_say},
        long_jobs::{self, JobSpec},
    },
    harness_support::refuse_next_thread,
    settings::{SettingsFile, WorkerSettings},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::long_jobs::LongJob;
use std::path::Path;

/// Stores a design called `name` and answers its id.
fn save_design(library: &Database, name: &str) -> i64 {
    library
        .save_diagram_entry(
            &pleochroma_vault::model::entry::FacetingDiagramEntry {
                title: name.to_owned(),
                url: format!("local://{name}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("entry saved")
}

/// A window with the Library menu's commands wired to a library of two designs.
struct Menu {
    ui: MainWindow,
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
    env: OfferEnv,
}

fn menu(folder: &Path) -> Menu {
    let env = offer_env(folder);
    let db = Arc::clone(&env.db);
    {
        let library = db.lock().expect("the lock is not poisoned");
        save_design(&library, "first");
        save_design(&library, "second");
    }
    let source = Arc::new(Mutex::new(LibrarySource::Local));
    let ui = MainWindow::new().expect("the window builds");
    setup_regenerate_all_callbacks(&ui, &db, &source, &env.settings);
    Menu {
        ui,
        db,
        source,
        env,
    }
}

/// Closes both questions as their dialogs do.
fn close_questions(ui: &MainWindow) {
    let model = ui.global::<BatchModel>();
    model.set_preview_visible(false);
    model.set_preview_confirming(false);
    model.set_tilt_visible(false);
    model.set_tilt_confirming(false);
}

/// What an offer brings along: an empty library in memory and settings stored in `folder`.
fn offer_env(folder: &Path) -> OfferEnv {
    OfferEnv {
        db: Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("the library opens"),
        )),
        settings: Arc::new(SettingsPersister::spawn(
            folder.join("settings.toml"),
            SettingsFile::default(),
        )),
    }
}

/// An offer brings its library along, so its count starts without any window setup. The
/// refused thread keeps a real scan from running beside the test.
#[test]
fn a_regeneration_counts_without_a_setup_that_ran_first() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let env = offer_env(folder.path());

        let ui = MainWindow::new().expect("the window builds");
        let fault = refuse_next_thread("tilt-scan");
        offer_tilt_regeneration(&ui, &env.db, OfferScope::Designs(vec![5, 9]));
        assert!(fault.reached());
        let model = ui.global::<BatchModel>();
        assert!(model.get_tilt_confirming());
        assert_eq!(model.get_tilt_offer_missing_count(), -1);
        assert_eq!(model.get_tilt_offer_all_label(), "All Designs (2)");

        let ui = MainWindow::new().expect("the window builds");
        let fault = refuse_next_thread("preview-scan");
        offer_preview_regeneration(&ui, &env, OfferScope::Designs(vec![5, 9]));
        assert!(fault.reached());
        let model = ui.global::<BatchModel>();
        assert!(model.get_preview_confirming());
        assert_eq!(model.get_preview_offer_missing_count(), -1);
        assert_eq!(model.get_preview_offer_all_label(), "All Designs (2)");

        let ui = MainWindow::new().expect("the window builds");
        let fault = refuse_next_thread("tilt-scan");
        offer_tilt_regeneration(&ui, &env.db, OfferScope::Designs(Vec::new()));
        assert!(!fault.reached());
        assert!(!ui.global::<BatchModel>().get_tilt_visible());
    });
}

/// The tilt half that a closed preview question leaves behind counts without any window setup.
/// The refused thread keeps a real scan from running beside the test.
#[test]
fn the_tilt_half_follows_the_closed_preview_question() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let env = offer_env(folder.path());

        for (held, running, starts) in [
            (true, false, true),
            (false, false, false),
            (true, true, false),
        ] {
            let ui = MainWindow::new().expect("the window builds");
            crate::gui::messages::install(&ui);
            set_pending_tilt(&ui, held);
            let tilt = running.then(|| long_jobs::enter(&ui, JobSpec::plain(LongJob::TiltBatch)));
            let fault = refuse_next_thread("tilt-scan");

            preview_dialog_closed(&ui, &env);

            let model = ui.global::<BatchModel>();
            assert_eq!(fault.reached(), starts, "{held} {running}");
            assert_eq!(model.get_tilt_visible(), starts, "{held} {running}");
            assert!(!model.get_pending_tilt(), "{held} {running}");
            assert_eq!(
                ui.get_toast_message().is_empty(),
                !running,
                "{held} {running}"
            );
            if let Some(tilt) = tilt {
                tilt.finish(&ui);
            }
        }
    });
}

/// A menu command opens its question while the library is held by someone else: it lists
/// nothing itself. A remote library opens none.
#[test]
fn the_question_opens_before_the_library_is_listed() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let Menu { ui, db, source, .. } = menu(folder.path());
        let library = ui.global::<LibraryModel>();
        let model = ui.global::<BatchModel>();

        let held = db.lock().expect("the lock is not poisoned");
        library.invoke_regenerate_all_tilt_curves();
        drop(held);
        assert!(model.get_tilt_confirming());
        assert_eq!(model.get_tilt_offer_count(), -1);
        assert_eq!(model.get_tilt_offer_missing_count(), -1);
        assert_eq!(model.get_tilt_offer_all_label(), "All Designs (counting...)");
        assert_eq!(
            model.get_tilt_offer_missing_label(),
            "Missing or Outdated Only (counting...)"
        );
        assert_eq!(offered_ids(&ui, ScopeKind::Tilt), (vec![], vec![]));

        let held = db.lock().expect("the lock is not poisoned");
        library.invoke_regenerate_all_previews();
        drop(held);
        assert!(model.get_preview_confirming());
        assert_eq!(model.get_preview_offer_count(), -1);
        assert_eq!(model.get_preview_offer_missing_count(), -1);
        assert_eq!(
            model.get_preview_offer_all_label(),
            "All Designs (counting...)"
        );
        assert_eq!(
            model.get_preview_offer_missing_label(),
            "Missing or Outdated Only (counting...)"
        );
        assert_eq!(offered_ids(&ui, ScopeKind::Preview), (vec![], vec![]));

        close_questions(&ui);
        *source.lock().expect("the lock is not poisoned") =
            LibrarySource::Remote(WorkerSettings::default());
        for invoke in [
            LibraryModel::invoke_regenerate_all_tilt_curves,
            LibraryModel::invoke_regenerate_all_previews,
        ] {
            ui.global::<crate::MessageModel>().invoke_dismiss_newest();
            invoke(&library);
            assert!(!model.get_tilt_visible());
            assert!(!model.get_preview_visible());
            assert_eq!(
                ui.get_toast_message(),
                "Switch to the local library to regenerate its designs."
            );
        }
    });
}

/// The tilt half of "Regenerate Both" is held only when the preview question opened, follows
/// its closing once, and is skipped with a message while a tilt batch runs.
#[test]
fn the_tilt_half_is_held_only_when_the_question_opened() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let Menu { ui, env, .. } = menu(folder.path());
        let library = ui.global::<LibraryModel>();
        let model = ui.global::<BatchModel>();

        library.invoke_regenerate_all_previews_and_tilt_curves();
        assert!(model.get_pending_tilt());

        close_questions(&ui);
        preview_dialog_closed(&ui, &env);
        assert!(!model.get_pending_tilt());
        assert!(model.get_tilt_confirming());
        assert_eq!(model.get_tilt_offer_count(), -1);

        close_questions(&ui);
        preview_dialog_closed(&ui, &env);
        assert!(!model.get_tilt_visible());

        library.invoke_regenerate_all_previews_and_tilt_curves();
        close_questions(&ui);
        let tilt = long_jobs::enter(&ui, JobSpec::plain(LongJob::TiltBatch));
        preview_dialog_closed(&ui, &env);
        assert!(!model.get_pending_tilt());
        assert!(!model.get_tilt_visible());
        assert!(
            ui.get_toast_message()
                .starts_with("The tilt half of \"Regenerate Both\" was skipped.")
        );
        tilt.finish(&ui);

        let preview = long_jobs::enter(&ui, JobSpec::plain(LongJob::PreviewBatch));
        library.invoke_regenerate_all_previews_and_tilt_curves();
        assert!(!model.get_pending_tilt());

        set_pending_tilt(&ui, true);
        library.invoke_regenerate_all_previews();
        assert!(model.get_pending_tilt());
        preview.finish(&ui);

        set_pending_tilt(&ui, true);
        library.invoke_regenerate_all_previews();
        assert!(!model.get_pending_tilt());
    });
}

/// One sentence for every batch a remote library refuses, and none for the local one.
#[test]
fn a_remote_library_refuses_every_batch_by_name() {
    let remote = LibrarySource::Remote(WorkerSettings::default());
    assert_eq!(
        remote_library_refusal(&LibrarySource::Local, "generate previews"),
        None
    );
    for what in [
        "generate previews",
        "compute tilt curves",
        "compute RI ranges",
        "regenerate its designs",
        "regenerate designs for the filtered set",
    ] {
        assert_eq!(
            remote_library_refusal(&remote, what),
            Some(format!("Switch to the local library to {what}."))
        );
    }
}

/// The guard answers and speaks, also when a panic poisoned the lock of the source.
#[test]
fn a_remote_library_is_named_in_a_message_and_a_local_one_is_silent() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let local = Mutex::new(LibrarySource::Local);
        assert!(!refused_for_remote_library(&ui, &local, "generate previews"));
        assert!(!ui.get_toast_visible());

        let remote = Mutex::new(LibrarySource::Remote(WorkerSettings::default()));
        assert!(refused_for_remote_library(&ui, &remote, "generate previews"));
        assert_eq!(
            ui.get_toast_message(),
            "Switch to the local library to generate previews."
        );
        assert_eq!(ui.get_toast_type(), "warning");

        std::thread::scope(|scope| {
            let poisoning = scope.spawn(|| {
                let _held = remote.lock();
                panic!("poisons the source");
            });
            assert!(poisoning.join().is_err());
        });
        assert!(remote.is_poisoned());
        assert!(refused_for_remote_library(&ui, &remote, "generate previews"));
    });
}

#[test]
fn missing_among_keeps_only_the_offered_ids_in_offer_order() {
    // `all_entry_ids` already leaves ignored designs out, and so does the vault's
    // missing scan, so an ignored design (9, 7 here) can reach neither side.
    let all = [1, 2, 3, 5, 8];
    let missing = [8, 3, 7, 9];
    assert_eq!(missing_among(&all, &missing), vec![3, 8]);
    assert_eq!(missing_among(&all, &[]).len(), 0);
    assert_eq!(missing_among(&[], &missing).len(), 0);
}

/// Every way a count can end; a file-backed library is counted without the shared lock.
#[test]
fn a_count_lists_the_library_and_its_outdated_designs_together() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("library.sqlite");
    let path = path.to_str().expect("a UTF-8 path");
    let library = Database::new(Some(path)).expect("opens");
    let ids: Vec<i64> = ["first", "second", "third"]
        .into_iter()
        .map(|name| save_design(&library, name))
        .collect();
    assert_eq!(ids, [1, 2, 3]);
    let count = |db: &Database, scope: OfferScope, scan: Result<Vec<i64>, Unread>| {
        count_scope(db, &scope, |_| scan)
    };
    let counted = |all: Vec<i64>, missing: Vec<i64>| Ok(Counted { all, missing });

    assert_eq!(
        count(&library, OfferScope::Library, Ok(vec![3, 1, 99])),
        counted(vec![1, 2, 3], vec![1, 3])
    );
    assert_eq!(
        count(&library, OfferScope::Designs(vec![3, 2]), Ok(vec![1, 3])),
        counted(vec![3, 2], vec![3])
    );
    assert_eq!(
        count(&library, OfferScope::Designs(vec![2]), Ok(vec![])),
        counted(vec![2], vec![])
    );
    let unread = Unread::of("the frosting could not be read");
    assert_eq!(
        count(&library, OfferScope::Library, Err(unread.clone())),
        Err(unread)
    );

    let shared = Mutex::new(library);
    let found = answer_while_locked(&shared, || {
        read_or_say(&ScanDb::File(path.to_owned()), |db| {
            count_scope(db, &OfferScope::Library, |_| Ok(vec![]))
        })
    });
    assert_eq!(found, Some(counted(vec![1, 2, 3], vec![])));

    let second = rusqlite::Connection::open(path).expect("a second connection opens");
    pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
    second
        .execute_batch("ALTER TABLE diagram_entries RENAME TO gone;")
        .expect("the table is renamed");
    let library = shared.into_inner().expect("the lock is not poisoned");
    let error = count_scope(&library, &OfferScope::Library, |_| {
        panic!("nothing was listed")
    })
    .expect_err("the list cannot be read");
    let line = error.summary_line("previews");
    assert!(line.contains("the designs could not be listed"), "{line}");

    let empty = Database::new(Some(":memory:")).expect("the library opens");
    assert_eq!(
        count(&empty, OfferScope::Library, Ok(vec![])),
        Ok(Counted::default())
    );
}

#[test]
fn chosen_ids_picks_the_missing_set_only_for_a_regeneration_that_asked_for_it() {
    let all = vec![1, 2, 3];
    let missing = vec![2];
    assert_eq!(
        chosen_ids(true, true, all.clone(), missing.clone()),
        vec![2]
    );
    assert_eq!(chosen_ids(true, false, all.clone(), missing.clone()), all);
    // The startup, import and filter-panel offers hold the exact set to run.
    assert_eq!(chosen_ids(false, true, all.clone(), missing), all);
}

/// The ids a confirm step starts are the exact ids it was
/// offered, also above `i32::MAX`, for the full and the missing-only offer. The ids are kept
/// as text in each window's own `BatchModel`, so two windows holding different offers read
/// back their own sets; a thread-local would hold one set for every window of the thread.
#[test]
fn the_confirm_step_starts_the_exact_offered_ids_above_i32_max() {
    let big = i64::from(i32::MAX);
    let all_a = vec![big - 1, big, big + 1, big + 2];
    let missing_a = vec![big + 1, big + 2];
    let all_b = vec![7, i64::MAX];
    // Each window's model holds its own texts; reading one never sees the other.
    let window_a = (ids_as_texts(&all_a), ids_as_texts(&missing_a));
    let window_b = (ids_as_texts(&all_b), ids_as_texts(&[]));
    let (offered_all, offered_missing) = (texts_as_ids(&window_a.0), texts_as_ids(&window_a.1));
    assert_eq!(
        chosen_ids(false, false, offered_all.clone(), offered_missing.clone()),
        all_a
    );
    assert_eq!(
        chosen_ids(true, true, offered_all, offered_missing),
        missing_a
    );
    assert_eq!(texts_as_ids(&window_b.0), all_b);
    assert_eq!(texts_as_ids(&window_b.1), Vec::<i64>::new());
}

/// The ONE selection both confirm steps make reads the exact
/// texts, so ids above `i32::MAX` start as they were offered, for either pill.
#[test]
fn the_confirm_selection_reads_the_exact_texts_above_i32_max() {
    let big = i64::from(i32::MAX);
    let all = ids_as_texts(&[big + 5, big + 6, 3]);
    let missing = ids_as_texts(&[big + 6]);
    assert_eq!(
        ids_to_start(false, true, &all, &missing),
        vec![big + 5, big + 6, 3]
    );
    assert_eq!(ids_to_start(true, true, &all, &missing), vec![big + 6]);
    assert_eq!(
        ids_to_start(true, false, &all, &missing),
        vec![big + 5, big + 6, 3]
    );
}

/// Only the dialog that waits for a scan is changed by its error: it shows it while it waits for
/// the count, a scan nobody waits for says it in a toast, and a replaced dialog's scan is silent.
#[test]
fn a_scan_error_is_shown_by_the_state_of_the_dialog() {
    for (confirming, asked, expected) in [
        (true, Asked::ThisDialog, ScanErrorAction::ShowInDialog),
        (false, Asked::ThisDialog, ScanErrorAction::Toast),
        (true, Asked::Nobody, ScanErrorAction::Toast),
        (false, Asked::Nobody, ScanErrorAction::Toast),
        (true, Asked::OlderDialog, ScanErrorAction::Ignore),
        (false, Asked::OlderDialog, ScanErrorAction::Ignore),
    ] {
        assert_eq!(
            scan_error_action(confirming, asked),
            expected,
            "{confirming} {asked:?}"
        );
    }
}

#[test]
fn choice_labels_count_and_pluralise() {
    assert_eq!(
        missing_choice_label(None),
        "Missing or Outdated Only (counting...)"
    );
    assert_eq!(missing_choice_label(Some(0)), "All designs are up to date");
    assert_eq!(
        missing_choice_label(Some(1)),
        "Missing or Outdated Only (1 design)"
    );
    assert_eq!(
        missing_choice_label(Some(12)),
        "Missing or Outdated Only (12 designs)"
    );
    assert_eq!(all_choice_label(None), "All Designs (counting...)");
    assert_eq!(all_choice_label(Some(3299)), "All Designs (3299)");
}

/// A ticket stands for exactly one counter value, also across the
/// wrap of the stored `int`, so only the newest scan of a window is current.
#[test]
fn scope_tickets_are_distinct_across_a_bump_and_the_wrap() {
    let mut stored = i32::MAX - 1;
    let mut seen = Vec::new();
    for _ in 0..4 {
        stored = bump_generation(stored);
        let ticket = ticket_of(stored);
        assert!(!seen.contains(&ticket), "ticket {ticket} reused");
        seen.push(ticket);
    }
    assert_eq!(ticket_of(bump_generation(i32::MAX)), ticket_of(i32::MIN));
}

/// The tilt half is skipped with the job that stands in its way, a batch of another kind
/// included, and an offer is blocked while any library batch runs.
#[test]
fn the_tilt_half_is_skipped_with_the_job_that_stands_in_its_way() {
    assert_eq!(ScopeKind::Preview.job(), LongJob::PreviewBatch);
    assert_eq!(ScopeKind::Tilt.job(), LongJob::TiltBatch);
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let env = offer_env(folder.path());
        let ui = MainWindow::new().expect("the window builds");
        crate::gui::messages::install(&ui);
        let model = ui.global::<BatchModel>();

        set_pending_tilt(&ui, true);
        let ri = long_jobs::enter(&ui, JobSpec::plain(LongJob::RiRangeBatch));
        preview_dialog_closed(&ui, &env);
        assert_eq!(
            ui.get_toast_message(),
            "The tilt half of \"Regenerate Both\" was skipped. The RI range batch is running. \
             Wait for it to finish or cancel it first."
        );
        assert!(!model.get_pending_tilt());
        assert!(!model.get_tilt_visible());

        // Nothing is held: nothing is said.
        crate::gui::messages::dismiss_test_window(&ui);
        preview_dialog_closed(&ui, &env);
        assert_eq!(ui.get_toast_message(), "");

        assert!(offer_blocked(&ui, ScopeKind::Preview));
        assert_eq!(ui.get_toast_message(), LongJob::RiRangeBatch.refusal().as_str());
        ri.finish(&ui);
        crate::gui::messages::dismiss_test_window(&ui);
        assert!(!offer_blocked(&ui, ScopeKind::Preview));
        assert_eq!(ui.get_toast_message(), "");
    });
}
