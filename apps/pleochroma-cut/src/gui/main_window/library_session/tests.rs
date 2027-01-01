use super::*;
use crate::harness_support::refuse_next_thread;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::platform::WindowEvent;
use std::sync::mpsc;

mod help_close;
mod original_file;
mod result_kind;

const EXPORTED: &str = "Exported a library copy to x.";
const TEMPORARY_MESSAGE: &str = "Temporary library. Export a copy to keep your library work.";
const CAN_BE_OPENED: &str = "The original library can be opened for writing again. Export your \
                             temporary work, then restart to use it.";

/// The file of every installed library, one entry per install.
type Installed = Rc<RefCell<Vec<Option<String>>>>;

/// A blocked start whose installs are counted and whose installed file is kept.
fn waiting_start(original: &Path) -> (Rc<Waiting>, Installed) {
    let installed = Rc::new(RefCell::new(Vec::new()));
    let kept = Rc::clone(&installed);
    let waiting = Waiting::new(original.to_path_buf(), move |_, db| {
        kept.borrow_mut().push(db.path().map(str::to_owned));
    });
    (waiting, installed)
}

/// The window of a blocked start.
fn blocked_window() -> MainWindow {
    let ui = MainWindow::new().expect("the window is built");
    let model = ui.global::<LibrarySessionModel>();
    model.set_blocked(true);
    model.set_visible(true);
    ui
}

#[test]
fn a_try_starts_once_and_its_answer_ends_it() {
    on_ui_thread(|| {
        let ui = blocked_window();
        let (waiting, installed) = waiting_start(Path::new("library.sqlite"));
        let model = ui.global::<LibrarySessionModel>();
        model.set_original_result("old".into());
        model.set_restart_available(true);

        assert!(begin_check(&model));
        assert!(model.get_checking());
        assert_eq!(model.get_original_result(), "");
        assert!(!model.get_restart_available());
        assert!(!begin_check(&model));

        land_retry(&ui, &waiting, Ok(Err(anyhow::anyhow!("locked"))));
        assert!(!model.get_checking());
        assert_eq!(
            model.get_original_result(),
            "Tried again. The library still cannot be opened."
        );
        assert_eq!(
            model.get_message(),
            "Could not open the design library at library.sqlite. locked"
        );
        assert!(model.get_blocked());
        assert_eq!(installed.borrow().len(), 0);

        assert!(begin_check(&model));
        land_retry(&ui, &waiting, Err(Lost::Panicked));
        assert_eq!(
            model.get_original_result().as_str(),
            Lost::Panicked.sentence("The library could not be tried")
        );

        assert!(begin_check(&model));
        let db = Database::new(Some(":memory:")).unwrap();
        land_retry(&ui, &waiting, Ok(Ok(db)));
        assert_eq!(installed.borrow().len(), 1);
        assert!(!model.get_blocked());
        assert!(!model.get_visible());

        model.set_busy(true);
        assert!(!begin_check(&model));
        assert!(!model.get_checking());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_temporary_library_and_the_probe_land_with_their_words() {
    on_ui_thread(|| {
        let ui = blocked_window();
        let model = ui.global::<LibrarySessionModel>();
        let prepare = || {
            model.set_temporary(false);
            model.set_preparing(true);
            model.set_checking(true);
            model.set_restart_available(false);
            model.set_result(EXPORTED.into());
            model.set_result_ok(true);
            model.set_original_result("".into());
        };
        let temporary = |answer| {
            prepare();
            let (waiting, installed) = waiting_start(Path::new("library.sqlite"));
            land_temporary(&ui, &waiting, answer);
            assert!(!model.get_preparing());
            assert!(model.get_checking());
            assert_eq!(model.get_original_result(), "");
            installed.borrow().len()
        };

        assert_eq!(temporary(Ok(TemporaryVault::open())), 1);
        assert!(model.get_temporary());
        assert_eq!(model.get_message(), TEMPORARY_MESSAGE);
        assert_eq!(temporary(Ok(Err(anyhow::anyhow!("no space")))), 0);
        assert_eq!(model.get_result(), "Could not open a temporary library. no space");
        assert!(!model.get_result_ok());
        assert!(!model.get_temporary());
        assert_eq!(temporary(Err(Lost::Panicked)), 0);
        assert_eq!(
            model.get_result().as_str(),
            Lost::Panicked.sentence("The temporary library could not be opened")
        );
        assert!(!model.get_result_ok());

        let probed = |answer| {
            prepare();
            land_probe(&ui, Path::new("library.sqlite"), answer);
            assert!(!model.get_checking());
            assert!(model.get_preparing());
            assert_eq!(model.get_result(), EXPORTED);
            (
                model.get_restart_available(),
                model.get_original_result().to_string(),
            )
        };
        assert_eq!(probed(Ok(Ok(()))), (true, CAN_BE_OPENED.to_owned()));
        assert_eq!(
            probed(Ok(Err(anyhow::anyhow!("locked")))),
            (
                false,
                "Could not open the design library at library.sqlite. locked".to_owned()
            )
        );
        assert_eq!(
            probed(Err(Lost::Panicked)),
            (
                false,
                Lost::Panicked.sentence("The original library could not be tried")
            )
        );
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_answer_after_the_choice_never_replaces_the_temporary_library() {
    on_ui_thread(|| {
        let profile = tempfile::tempdir().unwrap();
        let original = profile.path().join("original.sqlite");
        drop(Database::new(original.to_str()).unwrap());
        // The window after the temporary library was chosen while the original is tried.
        let chosen = || {
            let ui = blocked_window();
            let (waiting, installed) = waiting_start(&original);
            let model = ui.global::<LibrarySessionModel>();
            assert!(begin_check(&model));
            land_temporary(&ui, &waiting, Ok(TemporaryVault::open()));
            assert!(!begin_check(&model));
            assert!(!begin_check(&model));
            (ui, waiting, installed)
        };
        let unchanged = |ui: &MainWindow, installed: &RefCell<Vec<Option<String>>>| {
            let installed = installed.borrow();
            assert_eq!(installed.len(), 1);
            assert!(
                installed[0]
                    .as_deref()
                    .is_some_and(|path| path.ends_with("vault.sqlite")),
                "{installed:?}"
            );
            let model = ui.global::<LibrarySessionModel>();
            assert!(model.get_temporary() && model.get_visible() && !model.get_blocked());
            assert_eq!(model.get_message(), TEMPORARY_MESSAGE);
            assert!(!model.get_restart_available());
        };

        let (ui, waiting, installed) = chosen();
        let fault = refuse_next_thread("library-session-probe");
        let late = Database::new(original.to_str()).unwrap();
        land_retry(&ui, &waiting, Ok(Ok(late)));
        assert!(fault.reached(), "the probe was asked for");
        assert!(ui.global::<LibrarySessionModel>().get_checking());
        unchanged(&ui, &installed);

        let (ui, waiting, installed) = chosen();
        land_retry(&ui, &waiting, Ok(Err(anyhow::anyhow!("locked"))));
        let model = ui.global::<LibrarySessionModel>();
        assert!(!model.get_checking());
        assert_eq!(
            model.get_original_result().as_str(),
            format!(
                "Could not open the design library at {}. locked",
                original.display()
            )
        );
        unchanged(&ui, &installed);

        let (ui, waiting, installed) = chosen();
        land_retry(&ui, &waiting, Err(Lost::Panicked));
        let model = ui.global::<LibrarySessionModel>();
        assert!(!model.get_checking());
        assert_eq!(
            model.get_original_result().as_str(),
            Lost::Panicked.sentence("The original library could not be tried")
        );
        unchanged(&ui, &installed);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_library_that_opens_while_the_temporary_one_is_made_is_used() {
    on_ui_thread(|| {
        let ui = blocked_window();
        let (waiting, installed) = waiting_start(Path::new("library.sqlite"));
        let model = ui.global::<LibrarySessionModel>();
        model.set_preparing(true);
        model.set_checking(true);
        let db = Database::new(Some(":memory:")).unwrap();
        land_retry(&ui, &waiting, Ok(Ok(db)));

        let opened = TemporaryVault::open().unwrap();
        let file = opened.1.path();
        let fault = refuse_next_thread("library-session-discard");
        land_temporary(&ui, &waiting, Ok(Ok(opened)));
        let unchanged = || {
            assert_eq!(installed.borrow().len(), 1);
            assert!(!model.get_temporary());
            assert!(!model.get_blocked());
            assert!(!model.get_visible());
            assert!(!model.get_preparing());
        };
        unchanged();
        assert!(fault.reached());
        assert!(!file.parent().unwrap().exists());

        model.set_preparing(true);
        land_temporary(&ui, &waiting, Ok(Err(anyhow::anyhow!("no space"))));
        unchanged();
        crate::gui::window_local::release_all();
    });
}

/// Plays the worker of the first opening: what it sends is the answer `waiting` looks for.
fn play_opening(waiting: &Waiting) -> mpsc::Sender<anyhow::Result<Database>> {
    let (sender, receiver) = mpsc::channel();
    *waiting.opening.borrow_mut() = Some(receiver);
    sender
}

fn memory_library() -> Database {
    Database::new(Some(":memory:")).expect("the in-memory library opens")
}

const LOST_START: &str =
    "The design library could not be opened: the work stopped because of an internal error.";

#[test]
fn a_quick_library_is_installed_before_the_first_frame() {
    on_ui_thread(|| {
        let profile = tempfile::tempdir().unwrap();
        let original = profile.path().join("library.sqlite");
        // The answers that are there already (none: the worker was lost), or no worker at all.
        let start = |answers: Option<Vec<anyhow::Result<Database>>>| {
            let ui = MainWindow::new().expect("the window is built");
            let (waiting, installed) = waiting_start(&original);
            if let Some(answers) = answers {
                let sender = play_opening(&waiting);
                for answer in answers {
                    assert!(sender.send(answer).is_ok());
                }
                drop(sender);
                first_look(&ui, &waiting, Duration::from_millis(5));
                late_look(&ui, &waiting);
            } else {
                let lost = Lost::NotStarted("no threads left".into());
                land_start(&ui, &waiting, Err(lost));
            }
            let installs = installed.borrow().len();
            (ui, installs, waiting.wired.get())
        };
        let blocked = |ui: &MainWindow| {
            let model = ui.global::<LibrarySessionModel>();
            assert!(model.get_blocked() && model.get_visible() && !model.get_checking());
            model.get_message().to_string()
        };

        let (ui, installs, wired) = start(Some(vec![Ok(memory_library())]));
        let model = ui.global::<LibrarySessionModel>();
        assert_eq!((installs, wired), (1, false));
        assert!(!model.get_blocked() && !model.get_visible() && !model.get_checking());

        let (ui, installs, wired) = start(Some(vec![Err(anyhow::anyhow!("held"))]));
        assert_eq!((installs, wired), (0, true));
        assert!(blocked(&ui).contains("held"));

        let (ui, installs, wired) = start(Some(Vec::new()));
        assert_eq!((installs, wired), (0, true));
        assert_eq!(blocked(&ui), LOST_START);

        let (ui, installs, wired) = start(None);
        assert_eq!((installs, wired), (0, true));
        assert!(blocked(&ui).contains("no threads left"));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_slow_library_shows_the_window_and_is_installed_when_it_answers() {
    on_ui_thread(|| {
        let original = PathBuf::from("library.sqlite");
        let opening = format!(
            "Opening the design library at {}...",
            original.display()
        );
        let waits = || {
            let ui = MainWindow::new().expect("the window is built");
            let (waiting, installed) = waiting_start(&original);
            let sender = play_opening(&waiting);
            first_look(&ui, &waiting, Duration::ZERO);
            let model = ui.global::<LibrarySessionModel>();
            assert!(model.get_blocked() && model.get_visible() && model.get_checking());
            assert!(!model.get_temporary());
            assert_eq!(model.get_message().as_str(), opening);
            assert!(installed.borrow().is_empty());
            model.invoke_retry();
            assert!(model.get_checking());
            (ui, waiting, installed, sender)
        };

        let (ui, waiting, installed, sender) = waits();
        assert!(sender.send(Ok(memory_library())).is_ok());
        late_look(&ui, &waiting);
        let model = ui.global::<LibrarySessionModel>();
        assert_eq!(installed.borrow().len(), 1);
        assert!(!model.get_blocked() && !model.get_visible() && !model.get_checking());

        let (ui, waiting, installed, sender) = waits();
        assert!(sender.send(Err(anyhow::anyhow!("held"))).is_ok());
        late_look(&ui, &waiting);
        let model = ui.global::<LibrarySessionModel>();
        assert!(model.get_blocked() && !model.get_checking());
        assert!(model.get_message().contains("held"));
        assert!(installed.borrow().is_empty());
        let fault = refuse_next_thread("library-session-retry");
        model.invoke_retry();
        assert!(fault.reached(), "one check was started");
        assert!(model.get_checking());

        let (ui, waiting, installed, sender) = waits();
        drop(sender);
        late_look(&ui, &waiting);
        let model = ui.global::<LibrarySessionModel>();
        assert_eq!(model.get_message(), LOST_START);
        assert!(model.get_blocked() && installed.borrow().is_empty());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_cutter_goes_on_while_the_original_hangs() {
    on_ui_thread(|| {
        let profile = tempfile::tempdir().unwrap();
        let original = profile.path().join("original.sqlite");
        let second = profile.path().join("second.sqlite");
        let chosen = || {
            let ui = MainWindow::new().expect("the window is built");
            let (waiting, installed) = waiting_start(&original);
            let sender = play_opening(&waiting);
            first_look(&ui, &waiting, Duration::ZERO);
            land_temporary(&ui, &waiting, Ok(TemporaryVault::open()));
            let model = ui.global::<LibrarySessionModel>();
            assert!(model.get_temporary() && model.get_visible() && !model.get_blocked());
            assert!(model.get_checking());
            for _ in 0..3 {
                model.invoke_retry();
            }
            assert!(model.get_checking());
            assert_eq!(installed.borrow().len(), 1);
            (ui, waiting, installed, sender)
        };
        let unchanged = |ui: &MainWindow,
                         waiting: &Rc<Waiting>,
                         installed: &RefCell<Vec<Option<String>>>| {
            late_look(ui, waiting);
            let installed = installed.borrow();
            assert_eq!(installed.len(), 1);
            assert!(
                installed[0]
                    .as_deref()
                    .is_some_and(|path| path.ends_with("vault.sqlite")),
                "{installed:?}"
            );
            let model = ui.global::<LibrarySessionModel>();
            assert!(model.get_temporary() && !model.get_blocked());
            assert_eq!(model.get_message(), TEMPORARY_MESSAGE);
            assert!(waiting.opening.borrow().is_none());
        };

        let (ui, waiting, installed, sender) = chosen();
        let fault = refuse_next_thread("library-session-probe");
        let late = Database::new(second.to_str()).unwrap();
        assert!(sender.send(Ok(late)).is_ok());
        late_look(&ui, &waiting);
        assert!(fault.reached(), "the probe was asked for");
        assert!(ui.global::<LibrarySessionModel>().get_checking());
        unchanged(&ui, &waiting, &installed);

        let (ui, waiting, installed, sender) = chosen();
        assert!(sender.send(Err(anyhow::anyhow!("held"))).is_ok());
        late_look(&ui, &waiting);
        let model = ui.global::<LibrarySessionModel>();
        assert!(!model.get_checking() && !model.get_restart_available());
        assert_eq!(
            model.get_original_result().as_str(),
            format!(
                "Could not open the design library at {}. held",
                original.display()
            )
        );
        unchanged(&ui, &waiting, &installed);

        let (ui, waiting, installed, sender) = chosen();
        drop(sender);
        late_look(&ui, &waiting);
        let model = ui.global::<LibrarySessionModel>();
        assert!(!model.get_checking() && !model.get_restart_available());
        assert_eq!(
            model.get_original_result().as_str(),
            Lost::Panicked.sentence("The original library could not be tried")
        );
        unchanged(&ui, &waiting, &installed);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_original_that_opens_before_the_temporary_library_is_ready_is_used() {
    on_ui_thread(|| {
        let original = PathBuf::from("library.sqlite");
        let preparing = || {
            let ui = MainWindow::new().expect("the window is built");
            let (waiting, installed) = waiting_start(&original);
            let sender = play_opening(&waiting);
            first_look(&ui, &waiting, Duration::ZERO);
            ui.global::<LibrarySessionModel>().set_preparing(true);
            (ui, waiting, installed, sender)
        };

        let (ui, waiting, installed, sender) = preparing();
        assert!(sender.send(Ok(memory_library())).is_ok());
        late_look(&ui, &waiting);
        land_temporary(&ui, &waiting, Ok(TemporaryVault::open()));
        let model = ui.global::<LibrarySessionModel>();
        assert_eq!(*installed.borrow(), [None::<String>]);
        assert!(!model.get_temporary() && !model.get_blocked() && !model.get_visible());
        assert!(!model.get_checking() && !model.get_preparing());

        let (ui, waiting, installed, sender) = preparing();
        assert!(sender.send(Err(anyhow::anyhow!("held"))).is_ok());
        late_look(&ui, &waiting);
        let model = ui.global::<LibrarySessionModel>();
        assert!(model.get_blocked() && model.get_preparing());
        assert!(model.get_message().contains("held"));
        land_temporary(&ui, &waiting, Ok(TemporaryVault::open()));
        assert_eq!(installed.borrow().len(), 1);
        assert!(model.get_temporary() && !model.get_blocked());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_window_closed_while_the_library_opens_takes_no_answer() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (waiting, installed) = waiting_start(Path::new("library.sqlite"));
        let sender = play_opening(&waiting);
        first_look(&ui, &waiting, Duration::ZERO);
        let model = ui.global::<LibrarySessionModel>();
        let message = model.get_message();
        ui.show().unwrap();
        assert!(ui.window().is_visible());

        ui.window().dispatch_event(WindowEvent::CloseRequested);
        assert!(!ui.window().is_visible());
        assert!(waiting.opening.borrow().is_none());
        assert!(sender.send(Ok(memory_library())).is_err());
        late_look(&ui, &waiting);
        land_retry(&ui, &waiting, Ok(Ok(memory_library())));
        let opened = TemporaryVault::open().unwrap();
        let file = opened.1.path();
        land_temporary(&ui, &waiting, Ok(Ok(opened)));

        assert!(installed.borrow().is_empty());
        assert!(!model.get_temporary());
        assert_eq!(model.get_message(), message);
        assert!(!file.parent().unwrap().exists());
        crate::gui::window_local::release_all();
    });
}
