//! The importer against a real window, a library file and a folder to import from.

mod counts;
mod follow_up;

use super::{
    super::{pipeline::import_path, plan::plan_import, report::PickReport},
    Importer, ListMove, PANIC_NEXT_LOOK, list_move, remembered, request, show_imported,
};
use crate::{
    BatchModel, EditorModel, ImportStage, LibraryModel, MainWindow, MessageModel,
    bridge::library::source::LibrarySource,
    gui::{
        commands::TAB_3D, editor::native_io::setup_write_confirm_dialog_callbacks,
        library::local::helpers::test_support::VALID_ASC, long_jobs, messages,
        pickers::{self, PickerKind},
    },
    harness_support::refuse_next_thread,
    settings::{SettingsFile, SettingsPersister, WorkerSettings},
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle as _, Model as _, ModelRc, VecModel};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicBool},
};

const BLOCKED: &str = "Disabled while the import is running.";

#[test]
fn the_file_dialog_of_an_import_starts_where_the_last_one_ended() {
    let files = request(PickerKind::OpenFile, Some("/x".into()));
    assert_eq!(files.start_at, Some(PathBuf::from("/x")));
    let [filter] = files.filters.as_slice() else {
        panic!("one filter");
    };
    assert_eq!(filter.label, "Designs (*.psdd, *.asc, *.gem, *.gcs)");
    assert_eq!(filter.extensions, ["psdd", "asc", "gem", "gcs"]);

    let folder = request(PickerKind::PickFolder, None);
    assert_eq!(folder.start_at, None);
    assert!(folder.filters.is_empty());
}

/// A real window with its importer, a library file and a folder to import from.
struct Bench {
    ui: MainWindow,
    importer: Rc<Importer>,
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
    settings: Arc<SettingsPersister>,
    files: tempfile::TempDir,
    home: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        let ui = MainWindow::new().expect("the main window");
        messages::install(&ui);
        setup_write_confirm_dialog_callbacks(&ui);
        // No preview offer after an import.
        ui.global::<BatchModel>().set_preview_import_choice(3);
        let home = tempfile::tempdir().expect("a home folder");
        let library = home.path().join("library.db");
        let db = Arc::new(Mutex::new(
            Database::new(library.to_str()).expect("the library opens"),
        ));
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let settings = Arc::new(SettingsPersister::spawn(
            home.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let importer = Importer::new(
            &ui,
            Arc::clone(&db),
            Arc::clone(&source),
            Arc::clone(&settings),
        );
        let files = tempfile::tempdir().expect("a folder to import from");
        Self {
            ui,
            importer,
            db,
            source,
            settings,
            files,
            home,
        }
    }

    /// A folder `name` holding `files`.
    fn folder(&self, name: &str, files: &[(&str, String)]) -> PathBuf {
        let dir = self.files.path().join(name);
        std::fs::create_dir_all(&dir).expect("a folder");
        for (file, text) in files {
            std::fs::write(dir.join(file), text).expect("write");
        }
        dir
    }

    /// Puts `files` into the library.
    fn seed(&self, files: &[(&str, String)]) {
        let dir = self.folder("seed", files);
        import_path(&self.db, &dir, false, |_| {});
    }

    fn stage(&self) -> ImportStage {
        self.ui.global::<LibraryModel>().get_import_stage()
    }

    /// Looks at the job until the stage changes; the worker always ends, so this ends too.
    fn settle(&self) {
        let from = self.stage();
        while self.stage() == from {
            self.importer.look();
            std::thread::yield_now();
        }
    }

    /// The result text of the dialog.
    fn result(&self) -> String {
        self.ui
            .global::<LibraryModel>()
            .get_import_result_text()
            .into()
    }

    /// The text and the kind of the newest message.
    fn message(&self) -> (String, String) {
        let model = self.ui.global::<MessageModel>();
        (model.get_text().into(), model.get_kind().into())
    }

    /// How many of `names` the library holds.
    fn held(&self, names: &[&str]) -> usize {
        ids_in(&self.db, names).len()
    }

    /// Asserts that no pick is left, then that a new one may begin.
    fn ended(&self, label: &str) {
        let model = self.ui.global::<LibraryModel>();
        assert_eq!(self.stage(), ImportStage::Idle, "{label}");
        assert_eq!(model.get_import_blocked().as_str(), "", "{label}");
        assert!(!model.get_is_busy(), "{label}");
        assert!(long_jobs::running().is_empty(), "{label}");
        assert!(self.importer.begin(), "{label}");
        self.importer.finish(&self.ui);
    }
}

fn ids_in(db: &Arc<Mutex<Database>>, names: &[&str]) -> Vec<i64> {
    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
    names
        .iter()
        .filter_map(|name| db.local_entry_id_for_file_name(name).expect("lookup"))
        .collect()
}

fn text(value: &str) -> String {
    value.to_string()
}

/// Another refractive index: a newer version of the same design.
fn edited() -> String {
    VALID_ASC.replace("I 1.72", "I 1.74")
}

/// Another index list: another design.
fn other() -> String {
    VALID_ASC.replace("84 76 68 60", "84 76 68 12")
}

#[test]
fn a_pick_closes_its_dialog_only_when_nothing_is_left_to_read() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let model = bench.ui.global::<LibraryModel>();
        let mut clean = PickReport::default();
        clean.record_written(1);
        let mut failed = PickReport::default();
        failed.record_written(1);
        failed.failed.push(text("x"));

        model.set_import_open(true);
        bench.importer.conclude(&bench.ui, &failed);
        assert!(model.get_import_open());
        assert_ne!(bench.result(), "");
        bench.importer.conclude(&bench.ui, &clean);
        assert!(!model.get_import_open());
        assert_eq!(bench.result(), "", "a clean run keeps no text");
        // A finished pick never opens the dialog.
        bench.importer.conclude(&bench.ui, &failed);
        assert!(!model.get_import_open());

        assert!(bench.importer.begin());
        bench
            .importer
            .check(PathBuf::from("no-such-folder"), false);
        assert!(model.get_import_open(), "true before the check has ended");
    });
}

#[test]
fn an_import_result_is_shown_until_it_was_read() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window");
        let model = ui.global::<LibraryModel>();
        let said = "bad.asc could not be read.";
        for (stage, kept) in [
            (ImportStage::Idle, ""),
            (ImportStage::Picking, said),
            (ImportStage::Checking, said),
            (ImportStage::Asking, said),
            (ImportStage::Importing, said),
        ] {
            model.set_import_open(true);
            model.set_import_result_text(said.into());
            model.set_import_stage(stage);
            model.invoke_close_import();
            assert!(!model.get_import_open(), "{stage:?}");
            assert_eq!(model.get_import_result_text().as_str(), kept, "{stage:?}");
        }
    });
}

#[test]
fn a_result_that_came_while_the_dialog_was_closed_waits_for_it() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let model = bench.ui.global::<LibraryModel>();
        // Picks `folder` and waits for its files to be checked.
        let pick = |folder: PathBuf| {
            assert!(bench.importer.begin());
            bench
                .importer
                .picked(PickerKind::PickFolder, Some(folder), false);
            bench.settle();
            assert_eq!(bench.stage(), ImportStage::Importing);
        };

        pick(bench.folder(
            "mixed",
            &[("good.asc", text(VALID_ASC)), ("bad.asc", text("no design"))],
        ));
        model.invoke_close_import();
        bench.settle();
        assert_eq!(bench.stage(), ImportStage::Idle);
        assert!(!model.get_import_open());
        let said = bench.result();
        assert!(said.contains("bad.asc"), "{said}");
        model.set_import_open(true);
        assert_eq!(bench.result(), said);
        model.invoke_close_import();
        assert_eq!(bench.result(), "");

        pick(bench.folder("open", &[("two.asc", other())]));
        assert!(model.get_import_open());
        bench.settle();
        assert!(!model.get_import_open(), "nothing to read, dialog open");
        assert_eq!(bench.result(), "");

        let third = VALID_ASC.replace("84 76 68 60", "84 76 68 36");
        pick(bench.folder("closed", &[("three.asc", third)]));
        model.invoke_close_import();
        bench.settle();
        assert!(!model.get_import_open(), "nothing to read, dialog closed");
        assert_eq!(bench.result(), "");
    });
}

#[test]
fn a_second_pick_is_refused_until_the_first_has_ended() {
    on_ui_thread(|| {
        let bench = Bench::new();
        bench.seed(&[("a.asc", text(VALID_ASC))]);
        let folder = bench.folder("pick", &[("a.asc", edited()), ("b.asc", other())]);
        let model = bench.ui.global::<LibraryModel>();

        assert!(bench.importer.begin());
        assert!(!bench.importer.begin());
        assert_eq!(bench.stage(), ImportStage::Picking);
        assert_eq!(model.get_import_blocked().as_str(), BLOCKED);
        assert_eq!(
            bench.message(),
            (LongJob::LibraryImport.refusal(), text("info"))
        );

        bench
            .importer
            .picked(PickerKind::PickFolder, Some(folder.clone()), false);
        assert!(!bench.importer.begin());
        assert_eq!(bench.stage(), ImportStage::Checking);
        assert_eq!(long_jobs::running(), [LongJob::LibraryImport]);

        bench.settle();
        pickers::set_test_pick_answer(Some(folder));
        bench.importer.start(PickerKind::OpenFile, false);
        assert_eq!(bench.stage(), ImportStage::Asking);
        assert_eq!(long_jobs::running(), [LongJob::LibraryImport]);

        bench.ui.global::<EditorModel>().invoke_write_confirm_cancel();
        assert_eq!(bench.stage(), ImportStage::Idle);
        assert_eq!(model.get_import_blocked().as_str(), "");
        assert_eq!(long_jobs::running(), [] as [pleochroma_editor::long_jobs::LongJob; 0]);
        assert_eq!(bench.held(&["b.asc"]), 0);

        // The refused start above did not use the answer.
        bench.importer.start(PickerKind::PickFolder, false);
        assert_eq!(bench.stage(), ImportStage::Checking);
    });
}

#[test]
fn every_way_out_of_a_pick_ends_it() {
    on_ui_thread(|| {
        let bench = Bench::new();
        bench.seed(&[("a.asc", text(VALID_ASC))]);
        let taken = bench.folder("taken", &[("a.asc", edited())]);
        let new = bench.folder("new", &[("b.asc", other())]);
        let model = bench.ui.global::<LibraryModel>();
        let importer = &bench.importer;
        let pick = |folder: &Path| {
            assert!(importer.begin());
            importer.picked(PickerKind::PickFolder, Some(folder.to_path_buf()), false);
        };

        model.set_import_open(false);
        assert!(importer.begin());
        importer.picked(PickerKind::PickFolder, None, false);
        assert_eq!(bench.message().0, "");
        assert_eq!(bench.result(), "");
        assert!(!model.get_import_open());
        bench.ended("cancelled dialog");

        pick(Path::new("/not/there"));
        bench.settle();
        assert!(bench.result().ends_with("is not a file or folder."));
        assert_eq!(bench.message().1, "error");
        assert!(model.get_import_open());
        bench.ended("missing folder");

        pick(&taken);
        bench.settle();
        let before = bench.message();
        bench.ui.global::<EditorModel>().invoke_write_confirm_cancel();
        assert_eq!(bench.message(), before);
        bench.ended("declined question");

        let fault = refuse_next_thread("library-import-plan");
        pick(&new);
        assert!(fault.reached());
        assert!(bench.result().contains("The files could not be checked"));
        bench.ended("refused plan thread");

        let fault = refuse_next_thread("library-import");
        pick(&new);
        bench.settle();
        assert!(fault.reached());
        assert!(bench.result().contains("The import could not start"));
        bench.ended("refused import thread");

        pick(&new);
        PANIC_NEXT_LOOK.set(true);
        importer.look();
        assert_eq!(
            bench.result(),
            "The import stopped because of an internal error: deliberate"
        );
        assert_eq!(bench.message().1, "error");
        bench.ended("a job that died");

        model.set_import_open(true);
        pick(&new);
        bench.settle();
        bench.settle();
        assert!(!model.get_import_open());
        assert_eq!(bench.message().1, "success");
        bench.ended("finished import");
    });
}

#[test]
fn the_stage_goes_through_every_step_of_an_import() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let folder = bench.folder("two", &[("a.asc", text(VALID_ASC)), ("b.asc", other())]);
        let model = bench.ui.global::<LibraryModel>();
        let gate = bench.db.lock().expect("the library");
        assert!(bench.importer.begin());
        bench
            .importer
            .picked(PickerKind::PickFolder, Some(folder), false);
        bench.importer.look();
        bench.importer.look();
        assert_eq!(bench.stage(), ImportStage::Checking);
        assert!(model.get_is_busy() && model.get_import_open());
        drop(gate);

        bench.settle();
        assert_eq!(bench.stage(), ImportStage::Importing);
        assert!(model.get_is_busy());
        assert_eq!(model.get_import_total(), 2);
        bench.settle();
        assert_eq!(bench.stage(), ImportStage::Idle);
        assert!(!model.get_is_busy());
        assert_eq!(model.get_import_done(), 2);
        assert!((model.get_import_progress() - 1.0).abs() < f32::EPSILON);
    });
}

#[test]
fn the_picked_folder_is_remembered_by_its_kind() {
    assert_eq!(
        remembered(PickerKind::OpenFile, Path::new("/x/a.asc")),
        Some(Path::new("/x"))
    );
    assert_eq!(
        remembered(PickerKind::PickFolder, Path::new("/x/y")),
        Some(Path::new("/x/y"))
    );
    on_ui_thread(|| {
        let bench = Bench::new();
        let folder = bench.folder("kept", &[("a.asc", text(VALID_ASC))]);
        assert!(bench.importer.begin());
        bench
            .importer
            .picked(PickerKind::OpenFile, Some(folder.join("a.asc")), false);
        assert_eq!(
            Path::new(&bench.settings.snapshot().settings.last_import_directory),
            folder
        );
    });
}

#[test]
fn an_import_goes_with_its_window() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let folder = bench.folder("gone", &[("a.asc", text(VALID_ASC))]);
        let db = Arc::clone(&bench.db);
        let gate = db.lock().expect("the library");
        assert!(bench.importer.begin());
        bench
            .importer
            .picked(PickerKind::PickFolder, Some(folder), false);
        let weak = Rc::downgrade(&bench.importer);
        let Bench {
            ui,
            importer,
            files: _files,
            home: _home,
            ..
        } = bench;
        drop(ui);
        drop(importer);
        assert!(weak.upgrade().is_none());
        drop(gate);
    });
}

#[test]
fn cancel_ends_the_check_or_the_import_and_nothing_else() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let model = bench.ui.global::<LibraryModel>();
        let importer = &bench.importer;
        let three = bench.folder(
            "three",
            &[
                ("a.asc", text(VALID_ASC)),
                ("b.asc", other()),
                ("c.asc", edited()),
            ],
        );
        let names = ["a.asc", "b.asc", "c.asc"];

        importer.cancel();
        assert_eq!(bench.stage(), ImportStage::Idle);
        assert!(!model.get_import_stopping());
        assert_eq!(bench.message().0, "");

        assert!(importer.begin());
        importer.cancel();
        assert_eq!(bench.stage(), ImportStage::Picking);
        importer.finish(&bench.ui);

        let gate = bench.db.lock().expect("the library");
        assert!(importer.begin());
        importer.picked(PickerKind::PickFolder, Some(three.clone()), false);
        importer.cancel();
        importer.cancel();
        assert!(model.get_import_stopping());
        drop(gate);
        bench.settle();
        assert!(!model.get_import_stopping());
        assert_eq!(bench.stage(), ImportStage::Idle);
        let said = "Import cancelled. Nothing was imported.";
        assert_eq!(bench.result(), said);
        assert_eq!(bench.message(), (text(said), text("info")));
        assert_eq!(bench.held(&names), 0);

        let stop = AtomicBool::new(false);
        let plan = plan_import(&bench.db, &three, false, &stop).expect("planned");
        model.set_import_open(true);
        assert!(importer.begin());
        let gate = bench.db.lock().expect("the library");
        importer.import(plan);
        importer.cancel();
        drop(gate);
        bench.settle();
        assert_eq!(bench.stage(), ImportStage::Idle);
        assert!(model.get_import_open());
        assert!(bench.result().contains(" Cancelled: "), "{}", bench.result());
        assert!(bench.held(&names) < 3);
        assert_eq!(bench.message().1, "info");
        assert!(importer.begin());
        assert!(!model.get_import_stopping());
        importer.finish(&bench.ui);

        bench.seed(&[("a.asc", text(VALID_ASC))]);
        let taken = bench.folder("taken", &[("a.asc", edited())]);
        assert!(importer.begin());
        importer.picked(PickerKind::PickFolder, Some(taken), false);
        bench.settle();
        importer.cancel();
        assert_eq!(bench.stage(), ImportStage::Asking);
        assert!(bench.ui.global::<EditorModel>().get_write_confirm_open());
    });
}

#[test]
fn closing_the_window_stops_its_import() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let folder = bench.folder(
            "closed",
            &[
                ("a.asc", text(VALID_ASC)),
                ("b.asc", other()),
                ("c.asc", edited()),
            ],
        );
        let db = Arc::clone(&bench.db);
        let stop = AtomicBool::new(false);
        let plan = plan_import(&db, &folder, false, &stop).expect("planned");
        assert!(bench.importer.begin());
        let gate = db.lock().expect("the library");
        bench.importer.import(plan);
        let Bench {
            ui,
            importer,
            db: of_bench,
            files: _files,
            home: _home,
            ..
        } = bench;
        drop(of_bench);
        drop(ui);
        drop(importer);
        drop(gate);
        // The worker holds the last other handle of the library.
        while Arc::strong_count(&db) > 1 {
            std::thread::yield_now();
        }
        assert!(ids_in(&db, &["a.asc", "b.asc", "c.asc"]).len() < 3);
    });
}

/// Brings the import of an edited `a.asc`, a new `b.asc` and a file that is none to its second
/// question.
fn to_the_second_question(bench: &Bench) {
    to_the_second_question_with(
        bench,
        &[
            ("a.asc", edited()),
            ("b.asc", other()),
            ("bad.asc", text("not an asc file")),
        ],
        "both",
    );
}

fn to_the_second_question_with(bench: &Bench, files: &[(&str, String)], folder_name: &str) {
    bench.seed(&[("a.asc", text(VALID_ASC))]);
    let folder = bench.folder(folder_name, files);
    assert!(bench.importer.begin());
    bench
        .importer
        .picked(PickerKind::PickFolder, Some(folder), false);
    bench.settle();
    let tagged = ids_in(&bench.db, &["a.asc"]);
    let path = bench.home.path().join("library.db");
    let second = Database::new(Some(path.to_str().expect("UTF-8 library path"))).expect("opens");
    second
        .add_tag_to_entry(tagged[0], folder_name)
        .expect("tag");
    bench.ui.global::<EditorModel>().invoke_write_confirm_accept();
    bench.settle();
    assert_eq!(bench.stage(), ImportStage::Asking);
    assert_eq!(
        bench.ui.global::<EditorModel>().get_write_confirm_heading().as_str(),
        "The Library Changed"
    );
}

#[test]
fn the_questions_are_asked_with_their_headings_and_buttons() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let editor = bench.ui.global::<EditorModel>();
        bench.seed(&[("a.asc", text(VALID_ASC))]);
        let folder = bench.folder(
            "both",
            &[
                ("a.asc", edited()),
                ("b.asc", other()),
                ("bad.asc", text("not an asc file")),
            ],
        );
        assert!(bench.importer.begin());
        bench
            .importer
            .picked(PickerKind::PickFolder, Some(folder), false);
        bench.settle();
        assert!(editor.get_write_confirm_open());
        assert_eq!(
            editor.get_write_confirm_heading().as_str(),
            "Update Existing Design?"
        );
        assert_eq!(editor.get_write_confirm_primary_label().as_str(), "Continue");
        assert!(!editor.get_write_confirm_show_dont_ask());

        let tagged = ids_in(&bench.db, &["a.asc"]);
        Database::new(bench.home.path().join("library.db").to_str())
            .expect("opens")
            .add_tag_to_entry(tagged[0], "Competition")
            .expect("tag");
        editor.invoke_write_confirm_accept();
        bench.settle();
        assert!(editor.get_write_confirm_open());
        assert_eq!(
            editor.get_write_confirm_heading().as_str(),
            "The Library Changed"
        );
        assert_eq!(
            editor.get_write_confirm_primary_label().as_str(),
            "Import Now"
        );
        editor.invoke_write_confirm_cancel();

        let new = bench.folder(
            "new",
            &[("c.asc", other()), ("d.asc", other().replace("I 1.72", "I 1.76"))],
        );
        assert!(bench.importer.begin());
        bench
            .importer
            .picked(PickerKind::PickFolder, Some(new), false);
        bench.settle();
        assert!(!editor.get_write_confirm_open());
        bench.settle();
        assert!(!editor.get_write_confirm_open());
        assert_eq!(bench.stage(), ImportStage::Idle);
    });
}

#[test]
fn the_pick_ends_with_one_summary_for_all_its_runs() {
    for accept in [true, false] {
        on_ui_thread(move || {
            let bench = Bench::new();
            let model = bench.ui.global::<LibraryModel>();
            let editor = bench.ui.global::<EditorModel>();
            let selected = Calls::<i32>::default();
            model.on_select_diagram(selected.sink());
            to_the_second_question(&bench);
            assert_eq!(
                editor.get_write_confirm_heading().as_str(),
                "The Library Changed"
            );
            assert_eq!(bench.stage(), ImportStage::Asking);
            let said = bench.result();
            assert!(said.contains("bad.asc"), "{said}");
            assert!(said.contains(" 1 file waits for your answer."), "{said}");
            assert_eq!(bench.message().0, "");

            if accept {
                editor.invoke_write_confirm_accept();
                bench.settle();
            } else {
                editor.invoke_write_confirm_cancel();
            }
            assert_eq!(bench.stage(), ImportStage::Idle);
            let said = bench.result();
            assert!(!said.contains("waits"), "{said}");
            assert!(said.contains("bad.asc"), "{said}");
            assert_eq!(bench.message(), (said.clone(), text("error")));
            assert!(model.get_import_open());
            let filter: Vec<i32> = model.get_recent_import_filter().iter().collect();
            let ids = |names: &[&str]| -> Vec<i32> {
                ids_in(&bench.db, names)
                    .into_iter()
                    .map(|id| i32::try_from(id).expect("small"))
                    .collect()
            };
            if accept {
                assert!(said.contains("Imported 2 designs."), "{said}");
                let mut both = filter;
                both.sort_unstable();
                assert_eq!(both, ids(&["a.asc", "b.asc"]));
            } else {
                let line = "a.asc (its designs in the library changed: 1 design edited)";
                assert!(said.contains(line), "{said}");
                // One design is selected, not filtered for.
                assert_eq!(filter, [] as [i32; 0]);
                assert_eq!(selected.take(), ids(&["b.asc"]));
            }
        });
    }
}

#[test]
fn the_list_moves_only_for_the_local_library_and_never_takes_the_picture_from_an_edit() {
    for editing in [false, true] {
        for remote in [false, true] {
            assert_eq!(list_move(&[], remote, editing), ListMove::Nothing);
        }
        assert_eq!(list_move(&[7], true, editing), ListMove::Nothing);
        assert_eq!(list_move(&[7, 8, 9], true, editing), ListMove::Nothing);
    }
    assert_eq!(list_move(&[7], false, false), ListMove::SelectOnly(7));
    assert_eq!(
        list_move(&[7], false, true),
        ListMove::Filter { unfold: false }
    );
    assert_eq!(
        list_move(&[7, 8, 9], false, false),
        ListMove::Filter { unfold: true }
    );
    assert_eq!(
        list_move(&[7, 8, 9], false, true),
        ListMove::Filter { unfold: false }
    );
}

#[test]
fn an_import_moves_the_list_as_decided() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let model = bench.ui.global::<LibraryModel>();
        let selected = Calls::<i32>::default();
        model.on_select_diagram(selected.sink());
        let show = |ids: &[i64]| {
            model.set_panel_collapsed(true);
            model.set_recent_import_filter(ModelRc::new(VecModel::from(vec![1])));
            show_imported(&bench.ui, &bench.db, &bench.source, ids);
            let filter: Vec<i32> = model.get_recent_import_filter().iter().collect();
            (filter, model.get_panel_collapsed())
        };

        assert_eq!(show(&[7]), (vec![], false));
        assert_eq!(selected.take(), [7]);
        assert_eq!(show(&[7, 8]), (vec![7, 8], false));
        assert_eq!(selected.take(), [] as [i32; 0]);

        bench.ui.global::<EditorModel>().set_has_design(true);
        bench.ui.set_active_tab(TAB_3D);
        assert_eq!(show(&[7]), (vec![7], true));
        assert_eq!(selected.take(), [] as [i32; 0]);
        bench.ui.global::<EditorModel>().set_has_design(false);

        *bench.source.lock().expect("the source") =
            LibrarySource::Remote(WorkerSettings::default());
        model.set_selected_entry_id(3);
        let asked = model.get_local_search_request();
        assert_eq!(show(&[7]), (vec![1], true));
        assert_eq!(selected.take(), [] as [i32; 0]);
        assert_eq!(model.get_selected_entry_id(), 3);
        assert_eq!(model.get_local_search_request(), asked);

        *bench.source.lock().expect("the source") = LibrarySource::Local;
        assert_eq!(show(&[i64::MAX]).0, [] as [i32; 0]);
        assert_eq!(selected.take(), [] as [i32; 0]);
    });
}
