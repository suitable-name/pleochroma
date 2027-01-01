use super::super::failure_tests::endpoint;
use super::*;
use crate::settings::store::{self, RecordList};
use std::sync::{Arc, Mutex, Weak};

/// A folder with a regular file `blocker`, and a settings path below it that cannot be made.
fn blocked_path() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let blocker = folder.path().join("blocker");
    std::fs::write(&blocker, b"a file, not a folder").unwrap();
    let path = blocker.join("settings.toml");
    (folder, blocker, path)
}

fn with_exposure(exposure: f32) -> SettingsFile {
    let mut file = SettingsFile::default();
    file.settings.exposure = exposure;
    file
}

fn snapshot(exposure: f32) -> Snapshot {
    Snapshot::from_settings(with_exposure(exposure))
}

fn worker(outcome: &SettingsLoadOutcome) -> Worker {
    let mut worker = Worker::new(SettingsFile::default(), outcome);
    worker.retry.delays = [Duration::ZERO; 3];
    worker
}

fn incompatible() -> SettingsLoadOutcome {
    SettingsLoadOutcome::Incompatible {
        reason: String::new(),
    }
}

/// Runs the loop on a path that cannot be made until the handler hears of the failure, which
/// clears the way and closes the mailbox. Returns what was told.
fn run_until_told(path: &Path, blocker: PathBuf) -> Vec<SaveNews> {
    let mailbox = Arc::new(Mailbox::new(with_exposure(2.5)));
    {
        let mut pending = mailbox.lock();
        pending.changed();
        pending.due = Instant::now();
    }
    let told = Arc::new(Mutex::new(Vec::new()));
    let weak: Weak<Mailbox> = Arc::downgrade(&mailbox);
    let heard = Arc::clone(&told);
    *mailbox.on_news.lock().unwrap() = Some(Arc::new(move |news| {
        heard.lock().unwrap().push(news);
        std::fs::remove_file(&blocker).unwrap();
        std::fs::create_dir(&blocker).unwrap();
        if let Some(mailbox) = weak.upgrade() {
            mailbox.close();
        }
    }));
    worker_loop(path, &mailbox, worker(&SettingsLoadOutcome::New));
    told.lock().unwrap().clone()
}

#[test]
fn a_failed_save_is_repeated_without_another_change() {
    let (_folder, blocker, path) = blocked_path();
    let told = run_until_told(&path, blocker);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(matches!(told[0], SaveNews::Failed(_)), "{told:?}");
    assert_eq!(store::load_or_default(&path).settings.exposure, 2.5);
}

#[test]
fn a_failed_debounced_save_reaches_the_news_handler() {
    let (_folder, blocker, path) = blocked_path();
    let told = run_until_told(&path, blocker);
    let Some(SaveNews::Failed(text)) = told.first() else {
        panic!("expected a failed save, got {told:?}");
    };
    assert!(text.starts_with("Settings could not be saved to "), "{text}");
    assert!(text.contains(&path.display().to_string()), "{text}");
}

#[test]
fn the_third_failure_in_a_row_is_told_and_no_other() {
    let [two, ten, sixty] = RETRY_DELAYS;
    assert_eq!(RETRY_DELAYS, [2, 10, 60].map(Duration::from_secs));
    let mut retry = Retry::new();
    let answers = [(); 5].map(|()| retry.failed(false));
    assert_eq!(
        answers,
        [
            (two, false),
            (ten, false),
            (sixty, true),
            (sixty, false),
            (sixty, false),
        ]
    );
    retry.landed();
    let answers = [(); 3].map(|()| retry.failed(false));
    assert_eq!(answers, [(two, false), (ten, false), (sixty, true)]);

    let mut retry = Retry::new();
    let told = [false, false, true, false, false].map(|heard| retry.failed(heard).1);
    assert_eq!(told, [false, false, false, true, false]);
}

#[test]
fn the_writer_does_the_next_thing_in_the_right_order() {
    const S: Duration = Duration::from_secs(5);
    let now = Instant::now();
    let pending = |revision: u64, due: Instant, closing: bool| {
        let mut pending = Pending::new(SettingsFile::default());
        pending.revision = revision;
        pending.due = due;
        pending.shutdown.closing = closing;
        pending
    };
    let barrier = |mut pending: Pending| {
        let (ack, _) = mpsc::channel();
        pending.barriers.push_back(Request {
            revision: 0,
            snapshot: snapshot(1.0),
            barrier: Barrier::Flush(ack),
        });
        pending
    };

    let mut abandoned = barrier(pending(1, now, true));
    abandoned.shutdown.abandon = true;
    assert_eq!(next(&abandoned, 0, None, now), Next::Stop);
    assert_eq!(next(&barrier(pending(1, now, false)), 0, None, now), Next::Barrier);

    let rows = [
        (1, 0, now, None, false, Next::Commit),
        (1, 0, now + S, None, false, Next::WaitFor(S)),
        (1, 0, now + S, None, true, Next::Commit),
        (1, 1, now, Some(now), false, Next::Commit),
        (1, 1, now, Some(now + S), false, Next::WaitFor(S)),
        (1, 1, now, Some(now + S), true, Next::Commit),
        (2, 1, now + S, Some(now), false, Next::WaitFor(S)),
        (0, 0, now, None, false, Next::Wait),
        (0, 0, now, None, true, Next::Stop),
    ];
    for (row, (revision, attempted, due, retry_at, closing, expected)) in
        rows.into_iter().enumerate()
    {
        let pending = pending(revision, due, closing);
        assert_eq!(
            next(&pending, attempted, retry_at, now),
            expected,
            "row {row}"
        );
    }
}

#[test]
fn a_save_that_needs_a_decision_is_not_repeated() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    let bytes = b"presets = false\n";
    std::fs::write(&path, bytes).unwrap();
    let mut worker = worker(&incompatible());
    let now = Instant::now();
    worker.retry_at = Some(now);
    let mailbox = Mailbox::new(with_exposure(2.5));
    let (send, told) = mpsc::channel();
    *mailbox.on_news.lock().unwrap() = Some(Arc::new(move |news| {
        send.send(news).unwrap();
    }));
    mailbox.lock().changed();

    let result = worker.commit(&path, snapshot(2.5));
    worker.settle(Some(result.as_ref().map(|&()| ())), false, false, now);
    assert_eq!(worker.retry_at, None);

    mailbox.close();
    worker_loop(&path, &mailbox, worker);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(
        told.try_iter().collect::<Vec<_>>(),
        [SaveNews::NeedsRecovery]
    );
}

/// A save onto a path that cannot be made; returns whether to tell it.
fn fail(worker: &mut Worker, path: &Path, exposure: f32) -> bool {
    let result = worker.commit(path, snapshot(exposure));
    assert!(matches!(result, Err(SettingsWriteError::Io(_))), "{result:?}");
    let end = Some(result.as_ref().map(|&()| ()));
    worker.settle(end, false, false, Instant::now())
}

#[test]
fn a_failure_after_a_recovery_is_told_again() {
    let (_folder, _blocker, blocked) = blocked_path();
    for row in 0..3 {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let mut worker = worker(&SettingsLoadOutcome::Loaded);
        let first = [(); 3].map(|()| fail(&mut worker, &blocked, 2.5));
        assert_eq!(first, [false, false, true], "row {row}");

        let now = Instant::now();
        match row {
            0 => {
                std::fs::write(&path, b"presets = false\n").unwrap();
                worker.blocked = true;
                let export = folder.path().join("original.toml");
                let result =
                    worker.recover(&path, snapshot(1.5), RecoveryBackup::Export(export));
                worker.settle(end_of_recovery(&result), true, false, now);
            }
            1 => {
                let result = worker
                    .commit_remote(&path, snapshot(1.5), Some(&endpoint("new")))
                    .map(|_| 0_u64);
                worker.settle(end_of_remote(&result), true, false, now);
            }
            _ => {
                let result = worker.commit(&path, snapshot(1.5));
                let end = Some(result.as_ref().map(|&()| ()));
                worker.settle(end, false, false, now);
            }
        }
        assert_eq!(worker.retry.failures, 0, "row {row}");
        let again = [(); 3].map(|()| fail(&mut worker, &blocked, 3.5));
        assert_eq!(again, [false, false, true], "row {row}");
    }
}

#[test]
fn the_bookkeeping_knows_every_end_of_a_save() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let io_error = SettingsWriteError::Io(io::Error::other("full"));
    let held = SettingsWriteError::NotSaved(Vec::new());
    let decision = SettingsWriteError::RecoveryRequired;
    let rows = [
        (None, false, false, (false, 2, Some(now))),
        (Some(Ok(())), false, false, (false, 0, None)),
        (Some(Err(&held)), false, false, (false, 0, None)),
        (Some(Err(&io_error)), false, false, (true, 3, Some(later))),
        (Some(Err(&io_error)), true, false, (false, 3, Some(later))),
        (Some(Err(&io_error)), false, true, (true, 3, None)),
        (Some(Err(&decision)), false, false, (false, 2, None)),
    ];
    for (row, (end, heard, closing, expected)) in rows.into_iter().enumerate() {
        let mut worker = Worker::new(SettingsFile::default(), &SettingsLoadOutcome::Loaded);
        worker.retry.failures = 2;
        worker.retry_at = Some(now);
        let told = worker.settle(end, heard, closing, now);
        assert_eq!(
            (told, worker.retry.failures, worker.retry_at),
            expected,
            "row {row}"
        );
    }
}

#[test]
fn a_refused_coordinator_does_not_forget_a_save_that_is_still_open() {
    let saved: Result<u64, SettingsWriteError> = Ok(1);
    assert!(matches!(end_of_remote(&saved), Some(Ok(()))));
    let refused = Err(SettingsWriteError::Conflict);
    assert!(end_of_remote(&refused).is_none());
    let failed = Err(SettingsWriteError::Io(io::Error::other("full")));
    assert!(matches!(
        end_of_remote(&failed),
        Some(Err(SettingsWriteError::Io(_)))
    ));

    assert!(matches!(
        end_of_recovery(&Ok(PathBuf::from("b"))),
        Some(Ok(()))
    ));
    let no_backup = Err(SettingsRecoveryError::Backup(io::Error::other("denied")));
    assert!(end_of_recovery(&no_backup).is_none());
    let no_save = Err(SettingsRecoveryError::Save {
        backup: PathBuf::from("b"),
        error: io::Error::other("full"),
    });
    assert!(end_of_recovery(&no_save).is_none());
}

#[test]
fn the_question_comes_once_and_ends_only_with_a_real_save() {
    let mut worker = Worker::new(SettingsFile::default(), &SettingsLoadOutcome::Loaded);
    let saved = || Ok(Some(Saved::default()));
    let io_error = || Err(SettingsWriteError::Io(io::Error::other("full")));
    let refused = || Err(SettingsWriteError::RecoveryRequired);
    let asked = vec![SaveNews::NeedsRecovery];
    let calls = [
        (saved(), (false, false), Vec::new()),
        (io_error(), (false, false), Vec::new()),
        (refused(), (true, true), asked.clone()),
        (refused(), (true, true), Vec::new()),
        (io_error(), (true, true), Vec::new()),
        (Ok(None), (true, false), Vec::new()),
        (refused(), (true, true), asked),
        (saved(), (false, false), vec![SaveNews::Resumed]),
    ];
    for (call, (answer, flags, news)) in calls.into_iter().enumerate() {
        worker.note_decision(&answer);
        assert_eq!((worker.blocked, worker.asked), flags, "call {call}");
        assert_eq!(std::mem::take(&mut worker.news), news, "call {call}");
    }
}

#[test]
fn a_backup_is_refused_only_while_saving_works() {
    let rows = [
        (true, false, false),
        (true, true, false),
        (false, false, false),
        (true, true, true),
    ];
    for (row, (writable, blocked, taken)) in rows.into_iter().enumerate() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, b"presets = false\n").unwrap();
        let export = folder.path().join("original.toml");
        if taken {
            std::fs::write(&export, b"existing backup").unwrap();
        }
        let rig = HeldRecord {
            list: RecordList::Rigs,
            before: None,
            after: "Rig 1".into(),
        };
        let mut worker = Worker::new(SettingsFile::default(), &SettingsLoadOutcome::Loaded);
        worker.writable = writable;
        worker.blocked = blocked;
        worker.asked = true;
        worker.told.insert(rig.sentence());
        worker.held.push(rig);

        let result = worker.recover(
            &path,
            snapshot(2.5),
            RecoveryBackup::Export(export.clone()),
        );
        match row {
            0 => {
                assert!(
                    matches!(&result, Err(SettingsRecoveryError::Backup(error))
                        if error.to_string() == "Saving is already enabled."),
                    "{result:?}"
                );
                assert!(!export.exists());
            }
            3 => {
                assert!(
                    matches!(result, Err(SettingsRecoveryError::Backup(_))),
                    "{result:?}"
                );
                assert!(worker.blocked);
            }
            _ => {
                assert!(result.is_ok(), "row {row}: {result:?}");
                assert!(worker.writable && !worker.blocked && !worker.asked, "row {row}");
                assert!(worker.held.is_empty() && worker.told.is_empty(), "row {row}");
                assert!(worker.news.is_empty(), "row {row}");
            }
        }
    }
}

#[test]
fn a_held_record_is_told_once_until_it_is_gone() {
    let mut worker = Worker::new(SettingsFile::default(), &SettingsLoadOutcome::New);
    let rig = HeldRecord {
        list: RecordList::Rigs,
        before: None,
        after: "Rig 1".into(),
    };
    let held = Saved {
        held: vec![rig.clone()],
        kept: Vec::new(),
    };
    let kept = Saved {
        held: Vec::new(),
        kept: vec!["K.".into()],
    };
    let none = Saved::default();
    let calls = [
        (&held, 1),
        (&held, 1),
        (&none, 1),
        (&held, 2),
        (&kept, 3),
        (&kept, 4),
    ];
    for (call, (saved, told)) in calls.into_iter().enumerate() {
        worker.note_saved(saved);
        assert_eq!(worker.news.len(), told, "call {call}");
    }
    assert_eq!(worker.news[0], SaveNews::NotAsAsked(rig.sentence()));
    assert_eq!(worker.news[3], SaveNews::NotAsAsked("K.".into()));
}
