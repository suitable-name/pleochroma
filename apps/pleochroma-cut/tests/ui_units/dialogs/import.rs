//! The Import Designs dialog: its ways to close, its picks, its stages and its Cancel.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ImportDialogUnit, ImportStage, LibraryModel, click, click_at, exists,
    find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, SharedString};

const BLOCKED: &str = "Disabled while the import is running.";

/// The unit with the dialog open.
fn dialog() -> ImportDialogUnit {
    let ui = ImportDialogUnit::new().expect("the unit is built");
    ui.global::<LibraryModel>().set_import_open(true);
    pump(0);
    ui
}

fn press(ui: &ImportDialogUnit, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
    pump(600);
}

#[test]
fn the_questions_of_an_import_take_their_clicks_above_the_dialog() {
    on_ui_thread(|| {
        let ui = dialog();
        let answers = Calls::<SharedString>::default();
        ui.on_answered(answers.sink());
        ui.set_question_open(true);
        pump(0);
        press(&ui, "Continue");
        press(&ui, "Cancel");
        assert_eq!(
            answers.take(),
            [SharedString::from("continue"), SharedString::from("cancel")]
        );
        assert!(ui.global::<LibraryModel>().get_import_open());
        assert!(exists(&ui, "Import Designs"));
    });
}

#[test]
fn the_import_dialog_closes_by_each_way_and_starts_the_picks() {
    on_ui_thread(|| {
        let ui = dialog();
        let library = ui.global::<LibraryModel>();
        let folders = Calls::<bool>::default();
        library.on_pick_asc_folder(folders.sink());
        let files = Calls::<()>::default();
        let sink = files.sink();
        library.on_pick_asc_file(move || sink(()));
        let reopen = || {
            library.set_import_open(true);
            pump(600);
        };

        keys(&ui, "Escape");
        pump(0);
        assert!(!library.get_import_open());
        reopen();
        click_at(&ui, 5.0, 5.0);
        pump(0);
        assert!(!library.get_import_open());
        reopen();
        press(&ui, "Close the import panel");
        assert!(!library.get_import_open());
        reopen();

        press(&ui, "Choose Folder...");
        click(&find(
            &ui,
            AccessibleRole::Checkbox,
            "Include Subfolders (Set This First)",
        ));
        pump(600);
        press(&ui, "Choose Folder...");
        press(&ui, "Choose File...");
        library.set_import_open(false);
        pump(0);
        reopen();
        press(&ui, "Choose Folder...");

        assert_eq!(folders.take(), [false, true, false]);
        assert_eq!(files.take().len(), 1);
        assert!(library.get_import_open(), "a pick leaves the dialog open");
    });
}

#[test]
fn every_way_out_of_the_import_dialog_empties_a_read_result() {
    on_ui_thread(|| {
        let ui = dialog();
        let library = ui.global::<LibraryModel>();
        let said = "bad.asc could not be read.";
        let open = |stage: ImportStage| {
            library.set_import_stage(stage);
            library.set_import_result_text(said.into());
            library.set_import_open(true);
            pump(600);
            assert_eq!(exists(&ui, said), stage == ImportStage::Idle, "{stage:?}");
        };
        let closed = |kept: &str, way: &str| {
            pump(0);
            assert!(!library.get_import_open(), "{way}");
            assert_eq!(library.get_import_result_text().as_str(), kept, "{way}");
        };

        open(ImportStage::Idle);
        keys(&ui, "Escape");
        closed("", "Escape");

        open(ImportStage::Idle);
        click_at(&ui, 5.0, 5.0);
        closed("", "a press beside the card");

        open(ImportStage::Idle);
        press(&ui, "Close the import panel");
        closed("", "the close button");

        open(ImportStage::Importing);
        keys(&ui, "Escape");
        closed(said, "Escape while importing");
    });
}

#[test]
fn the_dialog_says_the_stage_and_greys_its_buttons_with_a_reason() {
    on_ui_thread(|| {
        let ui = dialog();
        let library = ui.global::<LibraryModel>();
        let folders = Calls::<bool>::default();
        library.on_pick_asc_folder(folders.sink());

        library.set_import_result_text("Imported 1 design.".into());
        pump(0);
        assert!(exists(&ui, "Imported 1 design."));
        assert!(!exists(&ui, "Importing..."));
        library.set_import_result_text("".into());
        pump(0);
        assert!(!exists(&ui, "Imported 1 design."));

        library.set_import_blocked(BLOCKED.into());
        for (stage, line) in [
            (ImportStage::Picking, "Waiting for the file dialog..."),
            (ImportStage::Checking, "Checking the files..."),
            (ImportStage::Asking, "Waiting for your answer..."),
            (ImportStage::Importing, "Importing..."),
        ] {
            library.set_import_stage(stage);
            pump(0);
            assert!(exists(&ui, line), "{line}");
            for label in ["Choose File...", "Choose Folder..."] {
                let button = find(&ui, AccessibleRole::Button, label);
                assert_eq!(button.accessible_enabled(), Some(false), "{label}");
                assert_eq!(button.accessible_description(), Some(BLOCKED.into()), "{label}");
                click(&button);
                pump(600);
            }
        }
        assert_eq!(folders.take(), [] as [bool; 0]);

        library.set_import_total(12);
        library.set_import_done(2);
        pump(0);
        assert!(exists(&ui, "file 2 / 12"));
        assert!(exists(&ui, "Import Progress"));
        library.set_import_total(1);
        library.set_import_done(1);
        pump(0);
        assert!(!exists(&ui, "file 1 / 1"));
        assert!(!exists(&ui, "Import Progress"));
    });
}

#[test]
fn the_cancel_button_shows_in_the_two_working_stages_and_says_that_it_stops() {
    on_ui_thread(|| {
        let ui = dialog();
        let library = ui.global::<LibraryModel>();
        let cancels = Calls::<()>::default();
        let sink = cancels.sink();
        library.on_cancel_import(move || sink(()));
        for (stage, shown) in [
            (ImportStage::Idle, false),
            (ImportStage::Picking, false),
            (ImportStage::Checking, true),
            (ImportStage::Asking, false),
            (ImportStage::Importing, true),
        ] {
            library.set_import_stage(stage);
            pump(0);
            assert_eq!(exists(&ui, "Cancel"), shown, "{stage:?}");
        }
        press(&ui, "Cancel");
        library.set_import_stopping(true);
        pump(0);
        let button = find(&ui, AccessibleRole::Button, "Stopping...");
        assert_eq!(button.accessible_enabled(), Some(false));
        click(&button);
        pump(600);
        assert_eq!(cancels.take().len(), 1);
    });
}
