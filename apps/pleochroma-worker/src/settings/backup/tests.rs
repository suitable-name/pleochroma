//! Backup round trips, restore paths and archive validation.

use super::*;

/// A cost small enough for tests (the format stores it in the file).
const TEST_KDF: Kdf = Kdf {
    memory_kib: 8,
    passes: 1,
    lanes: 1,
};

use crate::test_support::TempDir;

/// A restore that writes the settings to `file`, as the live store would.
fn import_to_file(
    backup: &Path,
    settings_file: &Path,
    data_dir: &Path,
    data_folder: Option<PathBuf>,
    password: &str,
) -> Result<(), String> {
    import_with(
        backup,
        settings_file,
        data_dir,
        data_folder,
        password,
        &|settings| settings.save(settings_file),
    )
    .map(|_aside| ())
}

/// A data folder with a fake certificate folder and a settings file.
fn fake_coordinator(dir: &Path) -> (PathBuf, PathBuf) {
    let data = dir.join("data");
    std::fs::create_dir_all(data.join("pki")).expect("pki");
    std::fs::write(data.join("pki").join("ca.pem"), b"CA CERT").expect("ca");
    std::fs::write(data.join("pki").join("ca.key"), b"CA PRIVATE KEY").expect("key");
    std::fs::write(data.join("pki").join("allowlist-viewers.txt"), b"abcd\n").expect("list");
    let settings = dir.join("coordinator.toml");
    CoordinatorSettings {
        name: "Studio PC".to_owned(),
        data_folder: Some(PathBuf::from("/somewhere/else")),
        ..CoordinatorSettings::default()
    }
    .save(&settings)
    .expect("settings");
    (settings, data)
}

#[test]
fn a_backup_round_trips_and_a_wrong_password_fails() {
    let guard = TempDir::new("backup-round-trip");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("studio.pleobackup");
    export_with(&settings, &data, &file, "correct horse", TEST_KDF).expect("export");

    // The file is sealed: neither the key nor the name shows in it.
    let bytes = std::fs::read(&file).expect("read");
    assert!(bytes.starts_with(MAGIC));
    assert!(!bytes.windows(14).any(|w| w == b"CA PRIVATE KEY"));
    assert!(!bytes.windows(9).any(|w| w == b"Studio PC"));

    // A wrong password changes nothing.
    let other = dir.join("other");
    std::fs::create_dir_all(&other).expect("other");
    let other_settings = other.join("coordinator.toml");
    let err = import_to_file(
        &file,
        &other_settings,
        &other.join("data"),
        None,
        "wrong password",
    )
    .expect_err("wrong password");
    assert!(err.contains("password is wrong"));
    assert!(!other.join("data").exists());
    assert!(!other_settings.exists());

    // The right one restores the certificates and the settings.
    import_to_file(
        &file,
        &other_settings,
        &other.join("data"),
        None,
        "correct horse",
    )
    .expect("import");
    assert_eq!(
        std::fs::read(other.join("data/pki/ca.key")).expect("key"),
        b"CA PRIVATE KEY"
    );
    assert_eq!(
        std::fs::read(other.join("data/pki/allowlist-viewers.txt")).expect("list"),
        b"abcd\n"
    );
    let restored = CoordinatorSettings::load(&other_settings);
    assert_eq!(restored.notice, None);
    assert_eq!(restored.settings.name, "Studio PC");
    assert_eq!(restored.settings.data_folder, None);
}

/// A computer that chose a data folder restores into it, and the restored settings
/// keep naming it. The backup's own data folder (the other computer's) is dropped. The
/// certificates are where the settings point, so the restarted coordinator reads them.
#[test]
fn a_restore_keeps_the_data_folder_this_computer_uses() {
    let guard = TempDir::new("backup-chosen-folder");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("c.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");

    let chosen = dir.join("chosen");
    let default_dir = dir.join("default");
    let here = dir.join("here.toml");
    import_to_file(&file, &here, &chosen, Some(chosen.clone()), "password one").expect("import");
    let restored = CoordinatorSettings::load(&here).settings;
    assert_eq!(restored.data_folder, Some(chosen.clone()));
    assert_eq!(
        restored.name, "Studio PC",
        "the rest of the settings is the backup's"
    );
    // The coordinator starts on `restored.data_dir(default)`: the certificates are there.
    let args = restored.serve_args(&default_dir).expect("args");
    assert_eq!(
        args.ca,
        Some(chosen.join("pki").join(crate::pki::CA_CERT_FILE))
    );
    assert_eq!(
        std::fs::read(chosen.join("pki/ca.key")).expect("key"),
        b"CA PRIVATE KEY"
    );
    assert!(!default_dir.exists(), "nothing went to the default folder");
}

/// The settings reach the store through the one `write` step (the store's locked
/// change), not through a save of its own; the settings file is not touched by the restore
/// itself, and a failing step is reported with the folder of the old certificates.
#[test]
fn a_restore_hands_the_settings_to_the_store_and_reports_its_failure() {
    let guard = TempDir::new("backup-write-step");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("w.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");
    let before = std::fs::read(&settings).expect("settings");

    let handed = std::cell::RefCell::new(None);
    import_with(&file, &settings, &data, None, "password one", &|restored| {
        *handed.borrow_mut() = Some(restored);
        Ok(())
    })
    .expect("import");
    let handed = handed
        .into_inner()
        .expect("the store was given the settings");
    assert_eq!(handed.name, "Studio PC");
    assert_eq!(handed.data_folder, None);
    assert_eq!(std::fs::read(&settings).expect("settings"), before);

    let fresh = dir.join("fresh-data");
    let err = import_with(&file, &settings, &fresh, None, "password one", &|_| {
        Err("disk full".to_owned())
    })
    .expect_err("the write step failed");
    assert_eq!(
        err,
        "The certificates were restored, but the settings could not be written: disk full"
    );
}

#[test]
fn a_restore_sets_the_old_certificates_aside() {
    let guard = TempDir::new("backup-aside");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("b.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");
    std::fs::write(data.join("pki").join("ca.key"), b"NEWER KEY").expect("change");
    import_to_file(&file, &settings, &data, None, "password one").expect("import");
    assert_eq!(
        std::fs::read(data.join("pki/ca.key")).expect("restored"),
        b"CA PRIVATE KEY"
    );
    let aside = std::fs::read_dir(&data)
        .expect("data")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|n| n.starts_with("pki.before-restore-"))
        .expect("set aside");
    assert_eq!(
        std::fs::read(data.join(aside).join("ca.key")).expect("old key"),
        b"NEWER KEY"
    );
}

/// The new certificates are staged in `pki.restore-tmp` and renamed into place: nothing is
/// left behind, and a failure before the swap leaves the current folder alone.
#[test]
fn a_restore_stages_the_certificates_and_leaves_no_staging_folder() {
    let guard = TempDir::new("backup-staging");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("s.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");
    // A leftover of an earlier failed restore is cleared first.
    let staging = data.join("pki.restore-tmp");
    std::fs::create_dir_all(&staging).expect("leftover");
    std::fs::write(staging.join("stale.pem"), b"stale").expect("stale");
    import_to_file(&file, &settings, &data, None, "password one").expect("import");
    assert!(!staging.exists());
    assert!(!data.join("pki/stale.pem").exists());
    assert_eq!(
        std::fs::read(data.join("pki/ca.key")).expect("restored"),
        b"CA PRIVATE KEY"
    );
}

#[test]
fn keys_and_secrets_are_recognized_by_name() {
    for secret in ["ca.key", "server.key", "SERVER.KEY", "issue.secret"] {
        assert!(is_secret_file(secret), "{secret}");
    }
    for plain in ["ca.pem", "server.pem", "allowlist-viewers.txt"] {
        assert!(!is_secret_file(plain), "{plain}");
    }
}

#[test]
fn short_passwords_and_missing_certificates_are_refused() {
    let guard = TempDir::new("backup-refuse");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("c.pleobackup");
    assert!(export_with(&settings, &data, &file, "short", TEST_KDF).is_err());
    assert!(!file.exists());
    let empty = dir.join("empty-data");
    std::fs::create_dir_all(&empty).expect("empty");
    assert!(export_with(&settings, &empty, &file, "long enough", TEST_KDF).is_err());
}

#[test]
fn a_damaged_or_foreign_file_is_refused() {
    let guard = TempDir::new("backup-damaged");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("d.pleobackup");
    export_with(&settings, &data, &file, "long enough", TEST_KDF).expect("export");
    let mut bytes = std::fs::read(&file).expect("read");

    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    assert!(open(&bytes, "long enough").is_err());
    bytes[last] ^= 0x01;
    // The header is authenticated: a changed salt fails like a wrong password.
    bytes[25] ^= 0x01;
    assert!(open(&bytes, "long enough").is_err());
    bytes[25] ^= 0x01;
    assert!(open(&bytes, "long enough").is_ok());

    assert!(open(b"not a backup at all, just some text bytes", "x").is_err());
    let mut hostile = bytes.clone();
    hostile[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(open(&hostile, "long enough").is_err());
}

#[test]
fn the_archive_refuses_names_outside_the_certificate_folder() {
    let good = vec![
        Entry {
            name: "pki/ca.pem".to_owned(),
            data: Zeroizing::new(vec![1, 2, 3]),
        },
        Entry {
            name: SETTINGS_ENTRY.to_owned(),
            data: Zeroizing::new(vec![]),
        },
    ];
    let bytes = encode(&good).expect("encode");
    assert_eq!(decode(&bytes).expect("decode").len(), 2);
    for bad in ["pki/../x", "../x", "pki/a/b", "other.txt", "pki/"] {
        let entries = vec![Entry {
            name: bad.to_owned(),
            data: Zeroizing::new(vec![]),
        }];
        assert!(decode(&encode(&entries).expect("encode")).is_err(), "{bad}");
    }
    assert!(decode(&bytes[..bytes.len() - 1]).is_err());
}
