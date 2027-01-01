use super::*;
use crate::settings::model::Existing;

#[test]
fn a_reader_sees_the_latest_value_without_a_copy_of_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let writer =
        SettingsPersister::spawn(temp.path().join("settings.toml"), SettingsFile::default());
    writer.update(|file| {
        file.settings
            .tutorials_completed
            .insert("welcome-tour".to_owned());
    });
    let ids = writer.read(|file| file.settings.tutorials_completed.clone());
    assert_eq!(
        ids.iter().map(String::as_str).collect::<Vec<_>>(),
        ["welcome-tour"]
    );

    let seen = || writer.read(|file| std::ptr::from_ref(file).addr());
    let first = seen();
    let second = seen();
    let stored = std::ptr::from_ref(&writer.mailbox.lock().latest.settings).addr();
    assert_eq!(first, stored);
    assert_eq!(second, stored);
    assert_eq!(writer.snapshot().settings.tutorials_completed, ids);
}

#[test]
fn a_stalled_writer_coalesces_updates_and_keeps_each_barrier() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.toml");
    let writer = Arc::new(SettingsPersister::spawn(
        path.clone(),
        SettingsFile::default(),
    ));
    let (started, writing) = mpsc::channel();
    let (release, stalled) = mpsc::channel();
    let stalled = Mutex::new(Some(stalled));
    writer.set_disk_override(Some(Arc::new(move |settings| {
        let taken = stalled.lock().unwrap().take();
        if let Some(stalled) = taken {
            started.send(()).unwrap();
            stalled.recv().unwrap();
        }
        settings.settings.exposure = 4.0;
    })));
    let (first_ack, first_result) = mpsc::channel();
    assert!(writer.enqueue(Barrier::Flush(first_ack)).is_ok());
    writing.recv_timeout(FLUSH_WAIT).unwrap();

    let extra = Arc::clone(&writer);
    for _ in 0..100_000 {
        extra.update(|settings| settings.settings.exposure = 1.0);
    }
    drop(extra);
    let (burst_ack, burst_result) = mpsc::channel();
    assert!(writer.enqueue(Barrier::Flush(burst_ack)).is_ok());
    assert!(matches!(
        writer.flush_with_timeout(Duration::ZERO),
        Err(SettingsWriteError::WriterTimedOut),
    ));
    assert_eq!(writer.mailbox.lock().latest.settings.settings.exposure, 1.0);
    assert_eq!(writer.mailbox.lock().barriers.len(), 2);
    assert!(!writer.mailbox.lock().shutdown.closing);
    for _ in 2..MAX_BARRIERS {
        assert!(matches!(
            writer.flush_with_timeout(Duration::ZERO),
            Err(SettingsWriteError::WriterTimedOut),
        ));
    }
    assert!(matches!(
        writer.try_flush(),
        Err(SettingsWriteError::WriterBusy)
    ));

    release.send(()).unwrap();
    first_result.recv_timeout(FLUSH_WAIT).unwrap().unwrap();
    burst_result.recv_timeout(FLUSH_WAIT).unwrap().unwrap();
    assert_eq!(store::load_or_default(&path).settings.exposure, 4.0);
    writer.set_disk_override(None);
    writer.try_flush().unwrap();
    assert_eq!(store::load_or_default(&path).settings.exposure, 1.0);

    let mailbox = Arc::clone(&writer.mailbox);
    drop(writer);
    assert!(mailbox.lock().shutdown.closing);
}

fn endpoint(name: &str) -> RemoteEndpoint {
    RemoteEndpoint::new(crate::settings::WorkerSettings {
        name: name.into(),
        address: format!("{name}:7878"),
        cert_dir: format!("worker-certs/{name}"),
        ..Default::default()
    })
}

#[test]
fn the_sweep_waits_for_settings_that_were_read() {
    let dir = tempfile::tempdir().unwrap();
    let read = |file: &str, prepare: &dyn Fn(&Path)| {
        let path = dir.path().join(file);
        prepare(&path);
        let (writer, _) = SettingsPersister::load(path).unwrap();
        writer.remote_was_read()
    };
    let mut settings = SettingsFile::default();
    settings.settings.remote = Some(endpoint("saved"));
    assert!(read("good.toml", &|path| store::save(path, &settings).unwrap()));

    let mut corrected = settings.clone();
    if let Some(remote) = corrected.settings.remote.as_mut() {
        remote.connection.preview_scale = crate::settings::PreviewScale::Custom(500);
    }
    assert!(!read("corrected.toml", &|path| {
        store::save(path, &corrected).unwrap();
    }));
    assert!(!read("missing.toml", &|_| {}));
    assert!(!read("damaged.toml", &|path| {
        std::fs::write(path, "not = [toml").unwrap();
    }));
    assert!(!read("incompatible.toml", &|path| {
        std::fs::write(path, "presets = false\n").unwrap();
    }));
    let spawned = SettingsPersister::spawn(dir.path().join("spawned.toml"), settings);
    assert!(!spawned.remote_was_read());
}

#[test]
fn remote_save_keeps_the_old_endpoint_until_durable_and_rebases_later_barriers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let previous = endpoint("previous");
    let replacement = endpoint("replacement");
    let mut initial = SettingsFile::default();
    initial.settings.remote = Some(previous.clone());
    store::save(&path, &initial).unwrap();
    let (writer, _) = SettingsPersister::load(path.clone()).unwrap();
    let (started, writing) = mpsc::channel();
    let (release, stalled) = mpsc::channel();
    let stalled = Mutex::new(Some(stalled));
    writer.set_disk_override(Some(Arc::new(move |settings| {
        let taken = stalled.lock().unwrap().take();
        if let Some(stalled) = taken {
            started.send(()).unwrap();
            stalled.recv().unwrap();
        }
        settings.settings.exposure = 1.25;
        settings.settings.remote = None;
    })));
    let (ack, result) = mpsc::channel();
    writer.commit_remote(0, Some(replacement.clone()), move |value| {
        ack.send(value).unwrap();
    });
    writing.recv_timeout(FLUSH_WAIT).unwrap();
    assert_eq!(writer.remote_snapshot(), (0, Some(previous.clone())));
    assert_eq!(
        store::load_or_default(&path).settings.remote,
        Some(previous)
    );
    let (busy, declined) = mpsc::channel();
    writer.commit_remote(0, None, move |value| busy.send(value).unwrap());
    assert!(matches!(
        declined.recv().unwrap(),
        Err(SettingsWriteError::WriterBusy)
    ));

    writer.update(|file| file.settings.exposure = 1.5);
    let (flush, flushed) = mpsc::channel();
    assert!(writer.enqueue(Barrier::Flush(flush)).is_ok());
    release.send(()).unwrap();
    assert_eq!(result.recv_timeout(FLUSH_WAIT).unwrap().unwrap(), 1);
    flushed.recv_timeout(FLUSH_WAIT).unwrap().unwrap();
    let saved = store::load_or_default(&path);
    assert_eq!(saved.settings.remote, Some(replacement.clone()));
    assert_eq!(saved.settings.exposure, 1.25);
    assert_eq!(writer.remote_snapshot(), (1, Some(replacement)));
    assert_eq!(writer.snapshot().settings.exposure, 1.5);
    let (late, rejected) = mpsc::channel();
    writer.commit_remote(0, None, move |value| late.send(value).unwrap());
    assert!(matches!(
        rejected.recv().unwrap(),
        Err(SettingsWriteError::Conflict)
    ));
}

fn moved(endpoint: &RemoteEndpoint, address: &str) -> RemoteEndpoint {
    let mut moved = endpoint.clone();
    moved.connection.address = address.into();
    moved
}

fn holding(remote: Option<RemoteEndpoint>) -> SettingsFile {
    let mut file = SettingsFile::default();
    file.settings.remote = remote;
    file
}

/// A writer that loaded a file holding `start`, after which the file holds `theirs`.
fn overtaken(
    start: Option<RemoteEndpoint>,
    theirs: Option<RemoteEndpoint>,
) -> (tempfile::TempDir, PathBuf, SettingsPersister) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    store::save(&path, &holding(start)).unwrap();
    let (writer, _) = SettingsPersister::load(path.clone()).unwrap();
    store::save(&path, &holding(theirs)).unwrap();
    (dir, path, writer)
}

fn commit_now(
    writer: &SettingsPersister,
    revision: u64,
    endpoint: Option<RemoteEndpoint>,
) -> Result<u64, SettingsWriteError> {
    let (ack, result) = mpsc::channel();
    writer.commit_remote(revision, endpoint, move |value| ack.send(value).unwrap());
    result.recv_timeout(FLUSH_WAIT).unwrap()
}

#[test]
fn the_later_coordinator_wins_as_a_whole() {
    let previous = endpoint("previous");
    let mut slower = previous.clone();
    slower.connection.cadence_ms = 900;
    let rows = [
        (
            Some(previous.clone()),
            Some(endpoint("new")),
            Some(moved(&previous, "other:7880")),
        ),
        (
            Some(previous.clone()),
            Some(endpoint("new")),
            Some(endpoint("their")),
        ),
        (
            Some(previous.clone()),
            Some(moved(&previous, "moved:7878")),
            Some(slower),
        ),
        (
            Some(previous.clone()),
            None,
            Some(moved(&previous, "other:7880")),
        ),
        (None, Some(endpoint("new")), Some(endpoint("their"))),
    ];
    for (row, (start, ours, theirs)) in rows.into_iter().enumerate() {
        let (_dir, path, writer) = overtaken(start, theirs);
        let answer = commit_now(&writer, 0, ours.clone());
        assert!(matches!(answer, Ok(1)), "row {row}: {answer:?}");
        let saved = store::load_or_default(&path).settings.remote;
        assert_eq!(saved, ours, "row {row}");
        assert_eq!(writer.remote_snapshot(), (1, ours), "row {row}");
    }
}

#[test]
fn a_coordinator_this_window_does_not_know_is_taken_over() {
    let previous = endpoint("previous");
    let theirs = endpoint("their");
    let runs = [
        (None, None),
        (
            Some(moved(&previous, "moved:7878")),
            Some(moved(&theirs, "moved:7878")),
        ),
    ];
    for (first, second) in runs {
        let (_dir, path, writer) = overtaken(Some(previous.clone()), Some(theirs.clone()));
        let bytes = std::fs::read(&path).unwrap();
        writer.update(|file| file.settings.exposure = 2.5);
        let refused = commit_now(&writer, 0, first);
        assert!(
            matches!(&refused, Err(SettingsWriteError::Conflict)),
            "{refused:?}"
        );
        assert_eq!(writer.remote_snapshot(), (1, Some(theirs.clone())));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);

        writer.try_flush().unwrap();
        let saved = store::load_or_default(&path).settings;
        assert_eq!(saved.exposure, 2.5);
        assert_eq!(saved.remote, Some(theirs.clone()));

        let answer = commit_now(&writer, 1, second.clone());
        assert!(matches!(answer, Ok(2)), "{answer:?}");
        assert_eq!(store::load_or_default(&path).settings.remote, second);
    }
}

#[test]
fn an_endpoint_that_cannot_be_saved_as_it_is_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let (writer, _) = SettingsPersister::load(dir.path().join("settings.toml")).unwrap();
    let before = writer.remote_snapshot();
    let mut odd = endpoint("odd");
    odd.connection.preview_scale = crate::settings::PreviewScale::Custom(u32::MAX);
    let answer = commit_now(&writer, 0, Some(odd));
    assert!(
        matches!(&answer, Err(SettingsWriteError::Io(error)) if error.to_string()
            == "The coordinator's settings hold a value that cannot be saved."),
        "{answer:?}"
    );
    assert_eq!(writer.remote_snapshot(), before);
}

#[test]
fn startup_reports_a_worker_launch_failure() {
    let result = SettingsPersister::start(
        PathBuf::from("settings.toml"),
        SettingsFile::default(),
        &SettingsLoadOutcome::New,
        |_worker| Err(io::Error::other("injected worker startup failure")),
    );
    let error = result
        .err()
        .expect("failed startup cannot return a persister");
    assert_eq!(error.to_string(), "injected worker startup failure");
}

#[test]
fn a_disconnected_writer_returns_a_typed_flush_error() {
    let mailbox = Arc::new(Mailbox::new(SettingsFile::default()));
    let writer = SettingsPersister {
        mailbox: Arc::clone(&mailbox),
        remote_from_file: false,
        began_writable: true,
    };
    drop(WorkerLifetime(mailbox));
    assert!(matches!(
        writer.try_flush(),
        Err(SettingsWriteError::WriterDisconnected)
    ));
}

#[test]
fn padded_preset_names_preserve_both_payloads_and_publish_their_canonical_names() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    let mut fixtures = SettingsFile::default();
    let mut first = fixtures.presets[0].clone();
    first.name = "Bench".into();
    first.flags.built_in = false;
    first.exposure = 1.25;
    let mut second = first.clone();
    second.name = " Bench ".into();
    second.exposure = 2.5;
    fixtures.presets.extend([first, second]);
    store::save(&path, &fixtures).unwrap();

    let (writer, _, corrections) = SettingsPersister::load_for_session(path.clone()).unwrap();
    assert!(corrections.names().iter().any(|field| {
        field
            .rsplit_once('.')
            .is_some_and(|(_, last)| last == "name")
    }));
    let effective = writer.snapshot();
    assert_eq!(
        effective
            .presets
            .iter()
            .find(|p| p.name == "Bench")
            .map(|p| p.exposure),
        Some(1.25)
    );
    assert_eq!(
        effective
            .presets
            .iter()
            .find(|p| p.name == "Bench (2)")
            .map(|p| p.exposure),
        Some(2.5)
    );
    writer.update(|file| {
        let key = file.key_of("Bench (2)");
        assert!(file.rename_preset_by_id(&key, " Bench ").is_err());
        let mut preset = file
            .presets
            .iter()
            .find(|p| p.name == "Bench")
            .unwrap()
            .clone();
        preset.name = " Bench ".into();
        preset.exposure = 1.5;
        file.save_user_preset(preset, Existing::Replace).unwrap();
    });
    writer.try_flush().unwrap();
    let raw: SettingsFile = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        raw.presets
            .iter()
            .find(|p| p.name == "Bench")
            .map(|p| p.exposure),
        Some(1.5)
    );
    assert_eq!(
        raw.presets
            .iter()
            .find(|p| p.name == "Bench (2)")
            .map(|p| p.exposure),
        Some(2.5)
    );
}

#[test]
fn explicit_abandon_resolves_pending_barriers_without_a_shutdown_write() {
    let directory = tempfile::tempdir().unwrap();
    let filename = directory.path().join("settings.toml");
    let mailbox = Arc::new(Mailbox::new(SettingsFile::default()));
    let writer = SettingsPersister {
        mailbox: Arc::clone(&mailbox),
        remote_from_file: false,
        began_writable: true,
    };
    writer.update(|settings| settings.settings.exposure = 1.5);
    let (observed, reply) = mpsc::channel();
    writer.back_up_and_enable(RecoveryBackup::Export(filename.clone()), move |result| {
        observed.send(result).unwrap();
    });
    writer.close_without_flushing();
    assert!(matches!(
        reply.recv_timeout(FLUSH_WAIT).unwrap(),
        Err(SettingsRecoveryError::Backup(error)) if error.kind() == io::ErrorKind::BrokenPipe
    ));
    assert!(next_work(&mailbox, 0, None).is_none());
    assert!(!filename.exists());
}
