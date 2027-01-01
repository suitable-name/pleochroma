//! Saving that is paused because the file cannot be trusted.

use super::*;

#[test]
fn closing_without_edits_preserves_invalid_or_incompatible_settings() {
    for bytes in [b"\xff\xfe".as_slice(), b"presets = false\n"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, bytes).unwrap();
        let (persister, outcome) = SettingsPersister::load(path.clone()).unwrap();
        assert!(!outcome.permits_writes());
        persister.flush();
        drop(persister);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn shutdown_cannot_write_pending_edits_when_recovery_is_required() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let bytes = b"presets = false\n";
    std::fs::write(&path, bytes).unwrap();
    let mut changed = SettingsFile::default();
    changed.settings.exposure = 3.5;
    let mailbox = Mailbox::new(changed);
    mailbox.lock().changed();
    mailbox.close();

    worker_loop(
        &path,
        &mailbox,
        Worker::new(
            SettingsFile::default(),
            &SettingsLoadOutcome::Incompatible {
                reason: String::new(),
            },
        ),
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn retry_after_a_transient_read_failure_does_not_save_session_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::create_dir(&path).unwrap();
    let (persister, outcome) = SettingsPersister::load(path.clone()).unwrap();
    assert!(matches!(outcome, SettingsLoadOutcome::Inaccessible { .. }));

    std::fs::remove_dir(&path).unwrap();
    let original = b"[settings]\nexposure = 2.5\n";
    std::fs::write(&path, original).unwrap();
    let export = path.with_file_name("stale-recovery-export.toml");
    assert!(try_backup(&persister, RecoveryBackup::Export(export.clone())).is_err());
    assert!(!export.exists());
    assert_eq!(
        store::retry_load_outcome(&path, None),
        SettingsLoadOutcome::Loaded
    );
    persister.update(|settings| settings.settings.exposure = 3.5);
    persister.flush();
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn denied_export_keeps_saving_suspended_and_verified_export_can_enable_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let original = b"presets = false\n";
    std::fs::write(&path, original).unwrap();
    let (persister, outcome) = SettingsPersister::load(path.clone()).unwrap();
    assert!(matches!(outcome, SettingsLoadOutcome::Incompatible { .. }));
    persister.update(|settings| settings.settings.exposure = 2.5);

    let taken = path.with_file_name("taken.toml");
    std::fs::write(&taken, b"existing backup").unwrap();
    let error = try_backup(&persister, RecoveryBackup::Export(taken.clone())).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    persister.flush();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(std::fs::read(&taken).unwrap(), b"existing backup");

    let backup = path.with_file_name("exported.toml");
    assert_eq!(
        try_backup(&persister, RecoveryBackup::Export(backup.clone())).unwrap(),
        backup
    );
    persister.flush();
    assert_eq!(std::fs::read(&backup).unwrap(), original);
    assert_eq!(store::load_or_default(&path).settings.exposure, 2.5);
}

#[test]
fn recovery_commits_before_later_queued_edits_are_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let original = b"presets = false\n";
    std::fs::write(&path, original).unwrap();
    let export = path.with_file_name("original.toml");
    let committed_path = path.clone();
    let mut initial = SettingsFile::default();
    initial.settings.exposure = 2.5;
    let mailbox = Mailbox::new(initial);
    assert!(
        mailbox
            .lock()
            .enqueue(Barrier::Recover(
                RecoveryBackup::Export(export.clone()),
                RecoveryReply(Some(Box::new(move |result| {
                    result.expect("verified original and committed first save");
                    assert_eq!(
                        store::load_or_default(&committed_path).settings.exposure,
                        2.5
                    );
                }))),
            ))
            .is_ok()
    );
    {
        let mut pending = mailbox.lock();
        pending.latest.settings.settings.exposure = 3.5;
        pending.changed();
    }
    mailbox.close();

    worker_loop(
        &path,
        &mailbox,
        Worker::new(
            SettingsFile::default(),
            &SettingsLoadOutcome::Incompatible {
                reason: String::new(),
            },
        ),
    );
    assert_eq!(store::load_or_default(&path).settings.exposure, 3.5);
    assert_eq!(std::fs::read(&export).unwrap(), original);
}

#[test]
fn a_stale_verified_backup_cannot_enable_saving_after_the_source_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let original = b"\xff\xfe";
    std::fs::write(&path, original).unwrap();
    let (persister, outcome) = SettingsPersister::load(path.clone()).unwrap();
    let SettingsLoadOutcome::PreservedCorruption { backup } = outcome else {
        panic!("expected preserved corruption, got {outcome:?}");
    };
    let latest = b"presets = false\n";
    std::fs::write(&path, latest).unwrap();
    let error = try_backup(&persister, RecoveryBackup::Existing(backup.clone())).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    persister.flush();
    assert_eq!(std::fs::read(&path).unwrap(), latest);
    assert_eq!(std::fs::read(&backup).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn a_backup_replaced_with_a_symlink_cannot_enable_saving() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let original = b"\xff\xfe";
    std::fs::write(&path, original).unwrap();
    let (persister, outcome) = SettingsPersister::load(path.clone()).unwrap();
    let SettingsLoadOutcome::PreservedCorruption { backup } = outcome else {
        panic!("expected preserved corruption, got {outcome:?}");
    };
    std::fs::remove_file(&backup).unwrap();
    symlink(&path, &backup).unwrap();

    let error = try_backup(&persister, RecoveryBackup::Existing(backup)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    persister.flush();
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn an_export_cannot_take_the_lock_file_via_a_directory_alias() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let original = b"presets = false\n";
    std::fs::write(&path, original).unwrap();
    let (persister, _) = SettingsPersister::load(path.clone()).unwrap();
    let alias = dir.path().join("alias");
    symlink(dir.path(), &alias).unwrap();
    let lock = alias.join("settings.toml.lock");

    // The recovery takes the claim first, so the lock file is there; the sentence shows that
    // the name was refused and not found occupied.
    let error = try_backup(&persister, RecoveryBackup::Export(lock.clone())).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(
        error.to_string().contains("Choose a separate backup file"),
        "{error}"
    );
    persister.flush();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(std::fs::read(&lock).unwrap(), b"");
}
