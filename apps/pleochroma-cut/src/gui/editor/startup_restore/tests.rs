//! Tests of the start-up question: the looks, the timer, the answers and the deletion.

use super::*;
use crate::{
    CompareWindow,
    gui::editor::{
        callbacks::test_window::{TestWindow, round_brilliant},
        state::PendingUnsavedAction,
    },
    harness_support::refuse_next_thread,
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{ModelRc, VecModel};
use std::{cell::Cell, fs};

fn new_startup(state: &EditorState) -> Rc<Startup> {
    Rc::new(Startup::new(state.current_design_id()))
}

fn main_window() -> MainWindow {
    MainWindow::new().expect("the window is built")
}

fn path_shown(ui: &MainWindow) -> String {
    ui.global::<EditorModel>()
        .get_startup_restore_path()
        .to_string()
}

fn pending(ui: &MainWindow) -> bool {
    ui.global::<EditorModel>().get_startup_restore_pending()
}

/// A recovery file on disk and the observation of it.
fn recovery_file(folder: &Path) -> RecoveryFile {
    let path = folder.join("r.autosave.psdd");
    fs::write(&path, "x").expect("the file is written");
    RecoveryFile::observe(path).expect("the file is observed")
}

fn recent_offer(path: &str) -> Offer {
    Offer::of_recent(PathBuf::from(path))
}

fn look(names: &[&str]) -> RecentLook {
    let paths: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
    RecentLook::new(&paths)
}

fn results(recent: &RecentLook) -> (Found, Option<PathBuf>) {
    (recent.found(), recent.at_the_limit())
}

fn file(name: &str) -> Found {
    Found::File(PathBuf::from(name))
}

fn path_of(name: &str) -> PathBuf {
    PathBuf::from(name)
}

#[test]
fn the_open_of_the_command_line_runs_in_the_next_turn() {
    on_ui_thread(|| {
        let window = CompareWindow::new().expect("the window is built");
        let runs = Rc::new(Cell::new(0));
        let counted = Rc::clone(&runs);
        in_next_turn(&window, move |_| counted.set(counted.get() + 1));
        assert_eq!(runs.get(), 0);
        pump(1);
        assert_eq!(runs.get(), 1);
        pump(500);
        assert_eq!(runs.get(), 1);
    });
}

#[test]
fn an_open_for_a_closed_window_is_dropped() {
    on_ui_thread(|| {
        let window = CompareWindow::new().expect("the window is built");
        let runs = Rc::new(Cell::new(0));
        let counted = Rc::clone(&runs);
        in_next_turn(&window, move |_| counted.set(counted.get() + 1));
        drop(window);
        pump(1);
        assert_eq!(runs.get(), 0);
    });
}

#[test]
fn the_newest_file_that_exists_is_found_when_the_newer_ones_have_answered() {
    let mut recent = look(&["a", "b", "c"]);
    assert_eq!(results(&recent), (Found::Wait, None));
    recent.answer(2, true);
    assert_eq!(results(&recent), (Found::Wait, Some(path_of("c"))));
    recent.answer(0, false);
    assert_eq!(results(&recent), (Found::Wait, Some(path_of("c"))));
    recent.answer(1, true);
    assert_eq!(results(&recent), (file("b"), Some(path_of("b"))));

    let mut recent = look(&["a", "b", "c"]);
    recent.answer(0, true);
    assert_eq!(recent.found(), file("a"));

    let mut recent = look(&["a", "b", "c"]);
    for index in 0..3 {
        recent.answer(index, false);
    }
    assert_eq!(results(&recent), (Found::Nothing, None));

    let mut recent = look(&["a", "b", "c"]);
    recent.answer(1, false);
    assert_eq!(results(&recent), (Found::Wait, None));

    assert_eq!(results(&look(&[])), (Found::Nothing, None));
}

#[test]
fn each_answer_moves_the_look_and_the_first_find_ends_it() {
    on_ui_thread(|| {
        let ui = main_window();
        let state = EditorState::fresh();
        let open = state.current_design_id();
        let startup = new_startup(&state);
        *startup.recent.borrow_mut() = look(&["a", "b", "c"]);
        let asked = startup.question.ask();
        ui.global::<EditorModel>().set_startup_restore_pending(true);

        recent_answer(&ui, &startup, &asked, &open, 1, Ok(true));
        assert!(pending(&ui));
        assert_eq!(path_shown(&ui), "");
        recent_answer(&ui, &startup, &asked, &open, 0, Err(Lost::Panicked));
        assert_eq!(path_shown(&ui), "b");
        assert!(!pending(&ui));
        assert!(
            startup
                .offer
                .borrow()
                .as_ref()
                .is_some_and(|offer| offer.recovery.is_none())
        );
        assert!(!asked.still_wanted());
        recent_answer(&ui, &startup, &asked, &open, 2, Ok(true));
        assert_eq!(path_shown(&ui), "b");

        let ui = main_window();
        let startup = new_startup(&state);
        *startup.recent.borrow_mut() = look(&["a", "b", "c"]);
        let asked = startup.question.ask();
        ui.global::<EditorModel>().set_startup_restore_pending(true);
        for index in 0..3 {
            assert!(pending(&ui));
            recent_answer(&ui, &startup, &asked, &open, index, Ok(false));
        }
        assert!(!pending(&ui));
        assert_eq!(path_shown(&ui), "");
    });
}

#[test]
fn an_offer_is_shown_only_over_the_design_of_the_start() {
    let mut state = EditorState::fresh();
    let start = state.current_design_id();
    let question = Question::default();

    let asked = question.ask();
    assert!(may_offer(&asked, &start, &state.current_design_id()));
    state
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .expect("the edit applies");
    assert!(may_offer(&asked, &start, &state.current_design_id()));
    state.replace_wholesale(EditorState::fresh());
    assert!(!may_offer(&asked, &start, &state.current_design_id()));

    let start = state.current_design_id();
    question.withdraw();
    assert!(!may_offer(&asked, &start, &state.current_design_id()));
    let older = question.ask();
    let _newer = question.ask();
    assert!(!may_offer(&older, &start, &state.current_design_id()));
}

#[test]
fn the_recovery_file_goes_before_the_recent_files() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let recent = || vec![PathBuf::from("a")];

    let file = recovery_file(folder.path());
    let path = file.path().to_path_buf();
    assert!(matches!(
        after_recovery_look(Ok(Some(file)), recent()),
        Next::Offer(offer) if offer.path == path && offer.recovery.is_some()
    ));
    let both = vec![PathBuf::from("a"), PathBuf::from("b")];
    assert!(matches!(
        after_recovery_look(Ok(None), both.clone()),
        Next::LookAtRecent(paths) if paths == both
    ));
    assert!(matches!(
        after_recovery_look(Err(Lost::Panicked), recent()),
        Next::LookAtRecent(paths) if paths == recent()
    ));
    assert!(matches!(
        after_recovery_look(Ok(None), Vec::new()),
        Next::End
    ));
    assert!(matches!(
        after_recovery_look(Err(Lost::NotStarted("x".into())), Vec::new()),
        Next::End
    ));
}

#[test]
fn the_end_of_the_look_shows_the_offer_once() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let mut state = EditorState::fresh();
        let ui = main_window();
        let end = |state: &EditorState, offer: Option<Offer>, withdrawn: bool| {
            let startup = new_startup(state);
            let asked = startup.question.ask();
            if withdrawn {
                startup.question.withdraw();
            }
            ui.global::<EditorModel>()
                .set_startup_restore_path(SharedString::default());
            ui.global::<EditorModel>().set_startup_restore_pending(true);
            end_look(&ui, &startup, &asked, &state.current_design_id(), offer);
            assert!(!pending(&ui));
            startup
        };

        let offer = Offer::of_recovery(recovery_file(folder.path()));
        let shown = offer.path.display().to_string();
        let startup = end(&state, Some(offer), false);
        assert_eq!(path_shown(&ui), shown);
        assert!(ui.global::<EditorModel>().get_startup_restore_is_autosave());
        assert!(startup.offer.borrow().is_some());

        let startup = end(&state, Some(recent_offer("a.psdd")), false);
        assert_eq!(path_shown(&ui), "a.psdd");
        assert!(!ui.global::<EditorModel>().get_startup_restore_is_autosave());
        assert!(startup.offer.borrow().is_some());

        let startup = end(&state, None, false);
        assert_eq!(path_shown(&ui), "");
        assert!(startup.offer.borrow().is_none());

        let startup = end(&state, Some(recent_offer("a.psdd")), true);
        assert_eq!(path_shown(&ui), "");
        assert!(startup.offer.borrow().is_none());

        let startup = new_startup(&state);
        let asked = startup.question.ask();
        state.replace_wholesale(EditorState::fresh());
        ui.global::<EditorModel>().set_startup_restore_pending(true);
        end_look(
            &ui,
            &startup,
            &asked,
            &state.current_design_id(),
            Some(recent_offer("a.psdd")),
        );
        assert!(!pending(&ui));
        assert_eq!(path_shown(&ui), "");
        assert!(startup.offer.borrow().is_none());
    });
}

/// A started look with the two files "a" and "b" and its timer.
fn armed(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) -> (Rc<Startup>, Asked) {
    let startup = new_startup(&state.borrow());
    *startup.recent.borrow_mut() = look(&["a", "b"]);
    let asked = startup.question.ask();
    ui.global::<EditorModel>().set_startup_restore_pending(true);
    arm_give_up(ui, &startup, asked.clone(), Rc::downgrade(state));
    (startup, asked)
}

#[test]
fn the_look_is_given_up_after_five_seconds() {
    on_ui_thread(|| {
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let ui = main_window();
        let (startup, asked) = armed(&ui, &state);
        pump(4_999);
        assert!(pending(&ui));
        assert!(asked.still_wanted());
        pump(1);
        assert!(!pending(&ui));
        assert!(!asked.still_wanted());
        let open = state.borrow().current_design_id();
        recent_answer(&ui, &startup, &asked, &open, 0, Ok(true));
        assert_eq!(path_shown(&ui), "");

        let ui = main_window();
        let (startup, asked) = armed(&ui, &state);
        pump(1_000);
        end_look(&ui, &startup, &asked, &open, Some(recent_offer("a.psdd")));
        pump(10_000);
        assert_eq!(path_shown(&ui), "a.psdd");

        let ui = main_window();
        let (startup, _asked) = armed(&ui, &state);
        startup.recent.borrow_mut().answer(1, true);
        pump(5_000);
        assert_eq!(path_shown(&ui), "b");

        let ui = main_window();
        let (startup, _asked) = armed(&ui, &state);
        startup.recent.borrow_mut().answer(1, true);
        state.borrow_mut().replace_wholesale(EditorState::fresh());
        pump(5_000);
        assert_eq!(path_shown(&ui), "");
    });
}

/// Puts `offer` on screen as the end of a look does.
fn put_on_screen(ui: &MainWindow, startup: &Startup, offer: Offer) {
    ui.global::<EditorModel>()
        .set_startup_restore_path(offer.path.display().to_string().into());
    *startup.offer.borrow_mut() = Some(offer);
}

fn recent_list(ui: &MainWindow) -> Vec<String> {
    ui.get_recent_native_files()
        .iter()
        .map(|path| path.to_string())
        .collect()
}

#[test]
fn the_answers_act_only_on_an_offer_that_is_on_screen() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let ui = main_window();
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let startup = new_startup(&state.borrow());

        *startup.offer.borrow_mut() = Some(recent_offer("a.psdd"));
        assert!(take_offer(&ui, &startup).is_none());
        put_on_screen(&ui, &startup, recent_offer("a.psdd"));
        assert!(take_offer(&ui, &startup).is_some_and(|offer| offer.path.ends_with("a.psdd")));
        assert_eq!(path_shown(&ui), "");
        assert!(take_offer(&ui, &startup).is_none());
        ui.global::<EditorModel>()
            .set_startup_restore_path("a.psdd".into());
        assert!(take_offer(&ui, &startup).is_none());
        assert_eq!(path_shown(&ui), "");

        let persister = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        SettingsPersister::install_for_this_thread(&persister);
        let design = "C:/designs/a.psdd";
        persister.update(|file| {
            file.settings.record_recent_native_file(design.to_owned());
        });
        ui.set_recent_native_files(ModelRc::new(VecModel::from(vec![SharedString::from(
            design,
        )])));
        register_answers(
            &ui,
            &startup,
            &state,
            &Arc::new(Mutex::new(RenderContext::default())),
        );
        let model = ui.global::<EditorModel>();

        put_on_screen(&ui, &startup, recent_offer(design));
        model.invoke_startup_restore_dismiss();
        assert_eq!(path_shown(&ui), "");
        assert_eq!(recent_list(&ui), [design]);

        put_on_screen(&ui, &startup, recent_offer(design));
        model.invoke_startup_restore_forget();
        assert_eq!(recent_list(&ui), Vec::<String>::new());

        ui.set_recent_native_files(ModelRc::new(VecModel::from(vec![SharedString::from(
            design,
        )])));
        let recovery = Offer::of_recovery(recovery_file(folder.path()));
        put_on_screen(&ui, &startup, recovery);
        model.invoke_startup_restore_forget();
        assert_eq!(path_shown(&ui), "");
        assert_eq!(recent_list(&ui), [design]);
    });
}

#[test]
fn the_question_closes_only_when_nothing_is_left_to_delete() {
    let path = Path::new("C:/s/r.autosave.psdd");
    let end = |answer: Result<Removal, Lost>| {
        let after = after_removal(&answer, path);
        (after.keep_question, after.message)
    };
    let error = |text: String| Some((MessageKind::Error, text));
    let warning = |text: &str| Some((MessageKind::Warning, text.to_owned()));

    assert_eq!(end(Ok(Removal::Gone)), (false, None));
    assert_eq!(
        end(Ok(Removal::Failed("Access is denied.".into()))),
        (
            true,
            error(
                "The recovery file could not be deleted: Access is denied. It is still at \
                 C:/s/r.autosave.psdd."
                    .to_owned()
            )
        )
    );
    assert_eq!(
        end(Err(Lost::Panicked)),
        (
            true,
            error(Lost::Panicked.sentence("The recovery file could not be deleted"))
        )
    );
    let (keep, message) = end(Err(Lost::NotStarted("no thread".into())));
    assert!(keep);
    assert!(
        matches!(message, Some((MessageKind::Error, text)) if text.contains("no thread"))
    );
    assert_eq!(
        end(Ok(Removal::Changed)),
        (
            false,
            warning(
                "The recovery file was not deleted: it changed after it was offered. The next \
                 start offers it again."
            )
        )
    );
    assert_eq!(
        end(Ok(Removal::InUse)),
        (
            false,
            warning(
                "The recovery file was not deleted: another running Pleochroma Cut uses it."
            )
        )
    );
}

#[test]
fn a_failed_delete_puts_the_file_back_into_the_offer() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let ui = main_window();
        let startup = new_startup(&EditorState::fresh());
        put_on_screen(
            &ui,
            &startup,
            Offer {
                path: PathBuf::from("p"),
                recovery: None,
            },
        );
        let failed = Ok(Removal::Failed("x".into()));

        land_removal(&ui, &startup, Some(recovery_file(folder.path())), &failed);
        assert_eq!(path_shown(&ui), "p");
        assert!(
            startup
                .offer
                .borrow()
                .as_ref()
                .is_some_and(|offer| offer.recovery.is_some())
        );
        assert!(
            ui.get_toast_message()
                .starts_with("The recovery file could not be deleted")
        );

        let taken = take_recovery(&startup);
        land_removal(&ui, &startup, taken, &Ok(Removal::Gone));
        assert_eq!(path_shown(&ui), "");
        assert!(startup.offer.borrow().is_none());

        // Another reason, so that the message is not the one already on screen.
        let failed_again = Ok(Removal::Failed("y".into()));
        land_removal(
            &ui,
            &startup,
            Some(recovery_file(folder.path())),
            &failed_again,
        );
        assert_eq!(path_shown(&ui), "");
        assert!(
            ui.get_toast_message()
                .starts_with("The recovery file could not be deleted: y.")
        );
    });
}

/// A window with an offer of `path` on screen and a look that still runs.
fn offered(window: &TestWindow, path: &Path) -> (Rc<Startup>, Asked) {
    let startup = new_startup(&window.state.borrow());
    put_on_screen(&window.ui, &startup, Offer::of_recent(path.to_path_buf()));
    let asked = startup.question.ask();
    window
        .ui
        .global::<EditorModel>()
        .set_startup_restore_pending(true);
    (startup, asked)
}

fn hand_to(window: &TestWindow, startup: &Startup, path: &Path, others: usize) {
    open_handed(
        &window.ui,
        startup,
        &window.state,
        &window.render_ctx,
        path.to_path_buf(),
        others,
    );
}

fn assert_offer_gone(window: &TestWindow, startup: &Startup, asked: &Asked) {
    assert_eq!(path_shown(&window.ui), "");
    assert!(!pending(&window.ui));
    assert!(!asked.still_wanted());
    assert!(take_offer(&window.ui, startup).is_none());
}

#[test]
fn a_handed_file_goes_the_way_of_open_recent() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let path = folder.path().join("a.psdd");
        fs::write(&path, "x").expect("the file is written");

        // With an unsaved edit the question comes first, and nothing is read.
        let window = TestWindow::on(round_brilliant());
        window.state.borrow_mut().mark_metadata_edited();
        let design = window.state.borrow().current_design_id();
        let (startup, asked) = offered(&window, &path);
        let fault = refuse_next_thread("open-read");
        hand_to(&window, &startup, &path, 0);
        assert_offer_gone(&window, &startup, &asked);
        assert!(window.ui.global::<EditorModel>().get_unsaved_dialog_open());
        assert!(matches!(
            &window.state.borrow().pending_unsaved_action,
            Some(PendingUnsavedAction::OpenFile { path: kept, show_edit: true }) if *kept == path
        ));
        assert!(!fault.reached());
        assert_eq!(window.state.borrow().current_design_id(), design);
        assert!(window.state.borrow().is_dirty());
        drop(fault);

        // Without one the file is read at once.
        let window = TestWindow::on(round_brilliant());
        window.state.borrow_mut().mark_saved();
        let (startup, asked) = offered(&window, &path);
        let fault = refuse_next_thread("open-read");
        hand_to(&window, &startup, &path, 0);
        assert_offer_gone(&window, &startup, &asked);
        assert!(fault.reached());
        assert_eq!(window.ui.get_toast_message(), "");

        for (others, sentence) in [
            (
                1,
                "One window holds one design, so 1 other file was not opened.",
            ),
            (
                3,
                "One window holds one design, so 3 other files were not opened.",
            ),
        ] {
            hand_to(&window, &startup, &path, others);
            assert_eq!(window.ui.get_toast_message(), sentence);
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_second_press_while_the_file_is_being_deleted_does_nothing() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let startup = new_startup(&EditorState::fresh());
    let offer = Offer::of_recovery(recovery_file(folder.path()));
    let path = offer.path.clone();
    *startup.offer.borrow_mut() = Some(offer);
    assert!(take_recovery(&startup).is_some());
    assert!(take_recovery(&startup).is_none());
    assert!(
        startup
            .offer
            .borrow()
            .as_ref()
            .is_some_and(|offer| offer.path == path)
    );
    *startup.offer.borrow_mut() = Some(recent_offer("a.psdd"));
    assert!(take_recovery(&startup).is_none());
    *startup.offer.borrow_mut() = None;
    assert!(take_recovery(&startup).is_none());
}

#[test]
fn a_refused_recovery_delete_leaves_the_file_and_offer_available() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("scratch folder: {error}"));
        let ui = main_window();
        let startup = new_startup(&EditorState::fresh());
        let offer = Offer::of_recovery(recovery_file(folder.path()));
        let path = offer.path.clone();
        put_on_screen(&ui, &startup, offer);
        let file = take_recovery(&startup).unwrap_or_else(|| panic!("missing recovery file"));
        let (work, done) = removal_job(&startup, file);
        let posted = background::Posted::default();
        let reply = background::Reply::expect_with(posted.poster(), background::for_window(&ui, done));
        let fault = crate::harness_support::refuse_next_thread("recovery-delete");
        assert!(!fault.reached());

        background::run("recovery-delete", work, reply);
        assert!(fault.reached());
        assert!(startup.offer.borrow().as_ref().is_some_and(|offer| offer.recovery.is_none()));
        posted.wait_for(1);
        assert_eq!(posted.land(), 1);

        assert_eq!(path_shown(&ui), path.to_string_lossy().as_ref());
        assert!(startup.offer.borrow().as_ref().is_some_and(|offer| {
            offer.path == path && offer.recovery.is_some()
        }));
        let message = ui.get_toast_message();
        assert!(message.starts_with("The recovery file could not be deleted"));
        assert!(message.contains("refused by the UI harness"));
        assert_eq!(fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display())), "x");
    });
}
