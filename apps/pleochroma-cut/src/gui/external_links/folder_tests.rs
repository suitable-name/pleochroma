//! Tests of finding and opening a folder on a worker.

use super::{NotOpened, find_and_open, first_exports_folder, told};
use crate::{
    gui::{
        background::{Lost, Posted, Question, Reply, run},
        messages::MessageKind,
    },
    harness_support::refuse_next_thread,
};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

const NO_EXPORTS: &str = "There is no exports folder yet. Export something first.";

/// A `find` with nothing to open.
fn nothing_to_open() -> NotOpened {
    NotOpened {
        text: "none".to_owned(),
        kind: MessageKind::Info,
    }
}

/// An opener that notes what it was given.
fn noting(noted: &RefCell<Vec<PathBuf>>) -> impl FnOnce(&Path) -> Result<(), String> {
    move |path| {
        noted.borrow_mut().push(path.to_path_buf());
        Ok(())
    }
}

#[test]
fn a_folder_is_opened_only_when_it_is_still_wanted() {
    let question = Question::default();
    let noted = RefCell::new(Vec::new());
    let found = || Ok(PathBuf::from("a"));

    assert_eq!(
        find_and_open(&question.ask(), found, noting(&noted)),
        Ok(())
    );
    assert_eq!(noted.take(), [PathBuf::from("a")]);

    let again = question.clone();
    let second_press = move || {
        let _newer = again.ask();
        found()
    };
    assert_eq!(
        find_and_open(&question.ask(), second_press, noting(&noted)),
        Ok(())
    );
    assert_eq!(noted.take(), [] as [PathBuf; 0]);

    assert_eq!(
        find_and_open(&question.ask(), || Err(nothing_to_open()), noting(&noted)),
        Err(nothing_to_open())
    );
    assert_eq!(noted.take(), [] as [PathBuf; 0]);

    let refused = |_: &Path| Err("Could not open a: x".to_owned());
    assert_eq!(
        find_and_open(&question.ask(), found, refused),
        Err(NotOpened::from("Could not open a: x".to_owned()))
    );
}

#[test]
fn a_lost_worker_is_an_error_with_its_reason() {
    assert_eq!(told(Ok(Ok(()))), Ok(()));
    assert_eq!(told(Ok(Err(nothing_to_open()))), Err(nothing_to_open()));
    for (lost, text) in [
        (
            Lost::NotStarted("no threads".into()),
            "The folder could not be opened: the worker thread could not be created (no threads).",
        ),
        (
            Lost::Panicked,
            "The folder could not be opened: the work stopped because of an internal error.",
        ),
    ] {
        assert_eq!(told(Err(lost)), Err(NotOpened::from(text.to_owned())));
    }
}

#[test]
fn the_exports_folder_is_the_first_one_that_exists() {
    let root = tempfile::tempdir().expect("folder");
    let [chosen, last, saved, beside] =
        ["chosen", "last", "saved", "beside"].map(|name| root.path().join(name));
    for folder in [&chosen, &last, &saved, &beside] {
        fs::create_dir(folder).expect("folder");
    }
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let chosen_text = text(chosen.clone());
    let export_file = text(last.join("sheet.pdf"));
    let save_file = text(saved.join("ring.asc"));
    let gone = root.path().join("gone");
    let gone_folder = text(gone.clone());
    let gone_file = text(gone.join("ring.asc"));
    let none = || NotOpened {
        text: NO_EXPORTS.to_owned(),
        kind: MessageKind::Info,
    };
    for (chosen_in, export_in, save_in, beside_start, expected) in [
        (
            chosen_text.as_str(),
            export_file.as_str(),
            save_file.as_str(),
            &beside,
            Ok(chosen),
        ),
        (
            gone_folder.as_str(),
            export_file.as_str(),
            save_file.as_str(),
            &beside,
            Ok(last.clone()),
        ),
        (
            "",
            export_file.as_str(),
            save_file.as_str(),
            &beside,
            Ok(last),
        ),
        ("", "", save_file.as_str(), &beside, Ok(saved)),
        ("", "", gone_file.as_str(), &beside, Ok(beside.clone())),
        ("", "", "", &gone, Err(none())),
    ] {
        assert_eq!(
            first_exports_folder(chosen_in, export_in, save_in, beside_start.clone()),
            expected,
            "{chosen_in:?} {export_in:?} {save_in:?}"
        );
    }
}

#[test]
fn a_refused_folder_worker_is_told_and_the_next_press_works() {
    let posted = Posted::default();
    let question = Question::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let finds = Arc::new(AtomicUsize::new(0));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let press = || {
        let asked = question.ask();
        let finds = Arc::clone(&finds);
        let opened = Arc::clone(&opened);
        let log = Rc::clone(&seen);
        run(
            "open-folder",
            move || {
                find_and_open(
                    &asked,
                    move || {
                        finds.fetch_add(1, Ordering::Relaxed);
                        Ok(PathBuf::from("a"))
                    },
                    move |path| {
                        opened
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push(path.to_path_buf());
                        Ok(())
                    },
                )
            },
            Reply::expect_with(posted.poster(), move |answer| {
                log.borrow_mut().push(told(answer));
            }),
        );
        posted.wait_for(1);
        assert_eq!(posted.land(), 1);
    };

    let fault = refuse_next_thread("open-folder");
    press();
    assert!(fault.reached());
    assert_eq!(finds.load(Ordering::Relaxed), 0);
    let refused = seen.borrow_mut().pop().expect("an answer");
    let problem = refused.expect_err("the start was refused");
    assert_eq!(problem.kind, MessageKind::Error);
    assert!(
        problem
            .text
            .starts_with("The folder could not be opened: the worker thread could not be created"),
        "{}",
        problem.text
    );

    press();
    assert_eq!(seen.borrow_mut().pop(), Some(Ok(())));
    assert_eq!(finds.load(Ordering::Relaxed), 1);
    assert_eq!(
        *opened.lock().unwrap_or_else(PoisonError::into_inner),
        [PathBuf::from("a")]
    );
}
