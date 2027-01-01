use super::*;
use crate::{
    AngleItem, BuildDesignModel, CommandModel, EditorTierItem, JobEditModel, LibrarySessionModel,
    MainWindow, PhysicscolorModel, PreferencesModel, RadvWorkaroundModel, RemoteWorkerModel,
    RiFieldModel, ShortcutsModel, UpdateModel,
    gui::{commands::install_command_model, messages},
};
use slint::{ModelRc, VecModel};

/// The facts about what lies over the window and what it waits for are read from it.
#[test]
fn the_captured_facts_are_the_windows_own() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        library_and_questions(&ui);
        explanations_and_dialog(&ui);
        cutting_ready(&ui);
    });
}

/// The fact of a traced picture without the Solid layer is read from the view mode.
#[test]
fn a_clean_picture_is_read_from_the_view_mode() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        for mode in 0..6 {
            ui.global::<SolidPreviewModel>().set_view_mode(mode);
            let clean = capture(&ui).has(Fact::CleanPicture);
            assert_eq!(clean, mode == 1 || mode == 4, "mode {mode}");
        }
    });
}

/// The two facts of the menu commands follow the window: the rows of the cutting instructions
/// and the kind of the library shown.
#[test]
fn the_new_facts_are_read_from_the_window() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let editor = ui.global::<EditorModel>();
        let ready = || capture(&ui).has(Fact::InstructionsReady);
        let rows = |rows: Vec<AngleItem>| ModelRc::new(VecModel::from(rows));
        editor.set_has_design(true);
        editor.set_cutting_rows(rows(Vec::new()));
        assert!(!ready());
        editor.set_cutting_rows(rows(vec![AngleItem::default()]));
        assert!(ready());
        editor.set_has_design(false);
        assert!(!ready());

        let remote = ui.global::<RemoteWorkerModel>();
        for on in [true, false] {
            remote.set_library_is_remote(on);
            assert_eq!(capture(&ui).has(Fact::LibraryIsRemote), on);
        }
    });
}

/// One question of the main window: its name, and how a test opens and closes it.
type Question = (&'static str, fn(&MainWindow, bool));

/// Every question the main window mounts.
const QUESTIONS: [Question; 11] = [
    ("unsaved", |ui, on| {
        ui.global::<EditorModel>().set_unsaved_dialog_open(on);
    }),
    ("write", |ui, on| {
        ui.global::<EditorModel>().set_write_confirm_open(on);
    }),
    ("close", |ui, on| ui.set_close_confirm_open(on)),
    ("restore", |ui, on| {
        let path = if on { "C:/x.psdd" } else { "" };
        ui.global::<EditorModel>()
            .set_startup_restore_path(path.into());
    }),
    ("new version", |ui, on| {
        ui.global::<UpdateModel>().set_consent_pending(on);
    }),
    ("RADV", |ui, on| {
        ui.global::<RadvWorkaroundModel>().set_prompt_pending(on);
    }),
    ("remote", |ui, on| {
        ui.global::<RemoteWorkerModel>()
            .set_use_remote_prompt_open(on);
    }),
    ("RI wait", |ui, on| {
        ui.global::<RiFieldModel>().set_export_waiting(on);
    }),
    ("anchor", |ui, on| {
        ui.global::<EditorModel>().set_anchor_explainer_open(on);
    }),
    ("render again", |ui, on| {
        ui.global::<JobEditModel>().set_requeue_question_open(on);
    }),
    ("color conflict", |ui, on| {
        let color = ui.global::<PhysicscolorModel>();
        color.set_ui_enabled(on);
        color.set_color_conflict_name(if on { "Chrome".into() } else { "".into() });
    }),
];

/// Each question alone holds the commands back, and nothing else does.
#[test]
fn each_question_alone_holds_the_commands_back() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<EditorModel>().set_enabled(true);
        let waits = || capture(&ui).has(Fact::QuestionOpen);
        assert!(!waits());
        for (name, open) in QUESTIONS {
            open(&ui, true);
            assert!(waits(), "{name} open");
            open(&ui, false);
            assert!(!waits(), "{name} closed");
        }
        let color = ui.global::<PhysicscolorModel>();
        color.set_color_conflict_name("Chrome".into());
        assert!(!waits(), "a conflict without the physics color");
        color.set_color_conflict_name("".into());
        ui.global::<PreferencesModel>().set_dialog_open(true);
        assert!(!waits(), "a dialog is no question");
    });
}

/// A menu command under a question is refused with the reason, the manual is not.
#[test]
fn a_command_waits_for_the_question_and_says_so() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        install_command_model(&ui);
        ui.global::<LibrarySessionModel>().set_blocked(false);
        ui.global::<EditorModel>().set_enabled(true);
        let commands = ui.global::<CommandModel>();
        let question = ui.global::<JobEditModel>();

        question.set_requeue_question_open(true);
        assert_eq!(
            commands.invoke_why_not("file.new".into()),
            "Answer the open question first."
        );
        assert!(commands.invoke_can("help.manual".into()));
        assert!(commands.invoke_can("help.context".into()));
        commands.invoke_run("file.new".into());
        assert!(!ui.global::<EditorModel>().get_new_dialog_open());
        let said = ui.get_toast_message();
        assert!(said.ends_with("Answer the open question first."), "{said}");

        question.set_requeue_question_open(false);
        assert!(commands.invoke_can("file.new".into()));
    });
}

fn library_and_questions(ui: &MainWindow) {
    let library = ui.global::<LibrarySessionModel>();
    for blocked in [true, false] {
        library.set_blocked(blocked);
        assert_eq!(capture(ui).has(Fact::LibraryOpen), !blocked);
    }

    let preferences = ui.global::<PreferencesModel>();
    for simple in [true, false] {
        preferences.set_simple_mode(simple);
        assert_eq!(capture(ui).has(Fact::AdvancedShown), !simple);
    }

    let editor = ui.global::<EditorModel>();
    assert!(!capture(ui).has(Fact::QuestionOpen));
    editor.set_unsaved_dialog_open(true);
    assert!(capture(ui).has(Fact::QuestionOpen));
    editor.set_unsaved_dialog_open(false);
    editor.set_write_confirm_open(true);
    assert!(capture(ui).has(Fact::QuestionOpen));
    editor.set_write_confirm_open(false);
    editor.set_startup_restore_path("x".into());
    assert!(capture(ui).has(Fact::QuestionOpen));
    editor.set_startup_restore_path("".into());
    ui.set_close_confirm_open(true);
    assert!(capture(ui).has(Fact::QuestionOpen));
    ui.set_close_confirm_open(false);
    assert!(!capture(ui).has(Fact::QuestionOpen));

    let build = ui.global::<BuildDesignModel>();
    for busy in [true, false] {
        build.set_busy(busy);
        assert_eq!(capture(ui).has(Fact::BuildBusy), busy);
    }
}

fn explanations_and_dialog(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_deep_solve_hint("h1".into());
    editor.set_optimize_hint("h2".into());
    let state = capture(ui);
    assert_eq!(state.explanation(Fact::DeepSolveAvailable), Some("h1"));
    assert_eq!(state.explanation(Fact::OptimizeAvailable), Some("h2"));
    assert!(!state.has(Fact::DialogOpen));

    ui.global::<ShortcutsModel>().set_open(true);
    let state = capture(ui);
    assert!(state.has(Fact::DialogOpen));
    assert_eq!(state.explanation(Fact::DialogOpen), Some("Keyboard Shortcuts"));
    ui.global::<ShortcutsModel>().set_open(false);
}

fn cutting_ready(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_has_design(false);
    let state = capture(ui);
    assert!(!state.has(Fact::CuttingReady));
    assert_eq!(
        state.explanation(Fact::CuttingReady),
        Some("Open or create a design first.")
    );
    editor.set_has_design(true);
    editor.set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
    let state = capture(ui);
    assert!(state.has(Fact::CuttingReady));
    assert_eq!(state.explanation(Fact::CuttingReady), None);
}
