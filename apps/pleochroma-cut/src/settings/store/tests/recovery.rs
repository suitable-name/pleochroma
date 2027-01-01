//! How the file was found, and publishing over it or keeping it.

use super::*;

#[test]
fn new_and_loaded_files_are_distinguished_and_writable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let (_, new) = load_with_outcome(&path);
    assert_eq!(new, SettingsLoadOutcome::New);
    assert!(new.permits_writes());

    std::fs::write(&path, "[settings]\n").unwrap();
    let (_, loaded) = load_with_outcome(&path);
    assert_eq!(loaded, SettingsLoadOutcome::Loaded);
    assert!(loaded.permits_writes());
}

#[test]
fn undecodable_bytes_are_preserved_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let bytes = b"[settings]\n\xff\xfe\n";
    std::fs::write(&path, bytes).unwrap();

    let (settings, outcome) = load_with_outcome(&path);
    assert_eq!(settings, defaults_for_existing_install());
    let SettingsLoadOutcome::PreservedCorruption { backup } = outcome else {
        panic!("expected preserved corruption, got {outcome:?}");
    };
    assert_eq!(std::fs::read(&backup).unwrap(), bytes);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_denied_corruption_backup_leaves_the_original_in_place_and_saving_blocked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let bytes = b"[settings\n";
    std::fs::write(&path, bytes).unwrap();

    let (_, outcome) = load_from(&path, std::fs::read(&path), |file, original| {
        assert_eq!(file, path);
        assert_eq!(original, bytes);
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "backup denied",
        ))
    });
    assert_eq!(
        outcome,
        SettingsLoadOutcome::Corrupt {
            backup_error: "backup denied".into()
        }
    );
    assert!(!outcome.permits_writes());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_read_failure_never_authorizes_writes_to_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let bytes = b"[settings]\nexposure = 2.5\n";
    std::fs::write(&path, bytes).unwrap();

    for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::NotFound] {
        let (_, outcome) = load_from(&path, Err(io::Error::from(kind)), |_, _| {
            panic!("the backup must never run after a failed read")
        });
        assert!(matches!(outcome, SettingsLoadOutcome::Inaccessible { .. }));
        assert!(!outcome.permits_writes());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    assert_eq!(retry_load_outcome(&path, None), SettingsLoadOutcome::Loaded);
}

#[test]
fn recovery_rechecks_the_current_file_at_publication() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let backup = dir.path().join("backup.toml");
    let broken = b"[broken\n";
    let repaired = b"[settings]\nexposure = 2.5\n";
    std::fs::write(&path, broken).unwrap();
    let verified = RecoveryBackup::Export(backup.clone())
        .verify(&path)
        .unwrap();

    let result = save_before_rename(&path, &SettingsFile::default(), || {
        std::fs::write(&path, repaired)?;
        verified.revalidate(&path)
    });

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(std::fs::read(&path).unwrap(), repaired);
    assert_eq!(std::fs::read(&backup).unwrap(), broken);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn dangling_settings_links_are_neither_new_install_nor_migration_destination() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("legacy.toml");
    let missing = dir.path().join("missing");
    let link = dir.path().join("link");
    std::fs::write(&legacy, "[settings]\n").unwrap();
    symlink(&missing, &link).unwrap();

    for destination in [link.clone(), link.join("settings.toml")] {
        copy_legacy_settings_if_absent(&legacy, &destination);
        let (_, outcome) = load_with_outcome(&destination);
        assert!(matches!(outcome, SettingsLoadOutcome::Inaccessible { .. }));
        assert!(!outcome.permits_writes());
        assert!(!missing.exists());
        assert_eq!(std::fs::read_link(&link).unwrap(), missing);
    }
}

#[test]
fn an_interrupted_replacement_preserves_the_live_file_and_foreign_temporaries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let fixed = path.with_extension("toml.tmp");
    let orphan = dir.path().join("settings.toml.tmp-left-by-other-writer");
    let original = b"[settings]\nexposure = 2.5\n";
    fs::write(&path, original).unwrap();
    fs::write(&fixed, b"fixed").unwrap();
    fs::write(&orphan, b"orphan").unwrap();

    let result = save_before_rename(&path, &SettingsFile::default(), || {
        assert_eq!(fs::read(&path).unwrap(), original);
        Err(io::Error::from(io::ErrorKind::Interrupted))
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&fixed).unwrap(), b"fixed");
    assert_eq!(fs::read(&orphan).unwrap(), b"orphan");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);

    save(&path, &SettingsFile::default()).unwrap();
    assert_eq!(fs::read(&fixed).unwrap(), b"fixed");
    assert_eq!(fs::read(&orphan).unwrap(), b"orphan");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn first_publication_cannot_clobber_a_file_created_after_the_absence_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let result: io::Result<()> = publish(&path, b"ours", Destination::Absent, || {
        fs::write(&path, b"other writer")
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&path).unwrap(), b"other writer");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
