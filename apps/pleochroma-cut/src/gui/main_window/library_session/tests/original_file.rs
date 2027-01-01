//! The library file itself: the paths it may have, whether it can be written again, the export
//! of a copy and the close of a late one.

use super::*;
use std::{cell::Cell, ffi::OsString};

#[test]
fn library_export_reports_success_write_failure_and_loss() {
    let path = Path::new("/x/a.sqlite");
    assert_eq!(export_text(path, Ok(Ok(()))), "Exported a library copy to /x/a.sqlite.");
    assert_eq!(
        export_text(path, Ok(Err(anyhow::anyhow!("full")))),
        "Could not export the temporary library. full"
    );
    assert_eq!(
        export_text(path, Err(Lost::Closed)),
        "Could not export the temporary library: the work was stopped before it ended."
    );
}

#[cfg(unix)]
#[test]
fn a_non_unicode_library_path_cannot_open_a_lossy_alternative() {
    use std::os::unix::ffi::OsStringExt as _;
    let profile = tempfile::tempdir().unwrap();
    let wanted = profile
        .path()
        .join(OsString::from_vec(b"vault-\xff.sqlite".to_vec()));
    let alternate = PathBuf::from(wanted.to_string_lossy().into_owned());
    fs::write(&alternate, b"keep this other file").unwrap();
    assert!(open_original(&wanted).is_err());
    assert!(!wanted.exists());
    assert_eq!(fs::read(alternate).unwrap(), b"keep this other file");
}

/// A path below `folder` whose name is not Unicode.
fn not_unicode(folder: &Path) -> PathBuf {
    #[cfg(unix)]
    let name = {
        use std::os::unix::ffi::OsStringExt as _;
        OsString::from_vec(b"vault-\xff.sqlite".to_vec())
    };
    #[cfg(windows)]
    let name = {
        use std::os::windows::ffi::OsStringExt as _;
        OsString::from_wide(&[0x76, 0xD800])
    };
    folder.join(name)
}

#[test]
fn a_library_path_that_is_no_text_says_where_it_is_set() {
    let told = |error: anyhow::Error| {
        let text = error.to_string();
        assert!(text.starts_with("The path "), "{text}");
        assert!(
            text.contains("holds characters the library cannot use."),
            "{text}"
        );
        text
    };
    let profile = tempfile::tempdir().unwrap();
    let path = not_unicode(profile.path());
    let opened = open_original(&path).err().expect("the path is refused");
    let probed = probe_original(&path).expect_err("the path is refused");
    for text in [told(opened), told(probed)] {
        assert!(text.contains(LIBRARY_PATH_ENV), "{text}");
        assert!(
            text.ends_with("or start the program from another folder."),
            "{text}"
        );
        assert!(!text.contains("Choose"), "{text}");
    }

    // A path that ends in no file name gets the same advice.
    let nameless = probe_original(&profile.path().join("..")).expect_err("no file name");
    let nameless = nameless.to_string();
    assert!(nameless.starts_with("The path names no file. "), "{nameless}");
    assert!(nameless.contains(LIBRARY_PATH_ENV), "{nameless}");
    assert!(!nameless.contains("Choose"), "{nameless}");

    // The folder of the export is what the cutter chose.
    let strange = not_unicode(profile.path());
    fs::create_dir(&strange).unwrap();
    let (db, vault) = TemporaryVault::open().unwrap();
    let refused = export_snapshot(&vault.path(), &strange.join("copy.sqlite"))
        .expect_err("the folder is refused");
    let exported = told(refused);
    assert!(exported.ends_with("Choose another folder."), "{exported}");
    assert_eq!(fs::read_dir(&strange).unwrap().count(), 0);
    drop(db);

    // The folder for temporary files cannot be changed for a running test.
    let advice = "The folder for temporary files has such a name.";
    let temporary = told(sqlite_path(&path, advice).expect_err("the path is refused"));
    assert!(temporary.ends_with(advice), "{temporary}");
}

#[test]
fn a_usable_path_passes_unchanged() {
    let path = Path::new("a/vault \u{e4}.sqlite");
    assert_eq!(sqlite_path(path, "x").unwrap(), "a/vault \u{e4}.sqlite");
}

#[test]
fn retry_can_find_a_newly_available_location_without_creating_the_original() {
    let profile = tempfile::tempdir().unwrap();
    let parent = profile.path().join("was-inaccessible");
    fs::write(&parent, b"blocked").unwrap();
    let original = parent.join("library.sqlite");
    assert!(probe_original(&original).is_err());
    fs::remove_file(&parent).unwrap();
    fs::create_dir(&parent).unwrap();
    assert!(probe_original(&original).is_ok());
    assert!(!original.exists());
}

#[test]
fn a_library_copy_reaches_a_drive_without_hard_links() -> anyhow::Result<()> {
    let destination = tempfile::tempdir()?;
    let (db, vault) = TemporaryVault::open()?;
    let writer = Connection::open(vault.path())?;
    writer.execute_batch(
        "PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE recovery_fixture (value BLOB);
         INSERT INTO recovery_fixture VALUES (x'ABCD');",
    )?;
    let links = pleochroma_net::atomic_write::refuse_hard_links_in(destination.path());
    let target = destination.path().join("exported.sqlite");
    export_snapshot(&vault.path(), &target)?;
    assert_eq!(fs::read_dir(destination.path())?.count(), 1);
    assert_eq!(links.refused(), 1);

    let error = export_snapshot(&vault.path(), &target).expect_err("the copy keeps its name");
    assert!(error.to_string().contains("A file already exists at"), "{error}");
    let verified: Vec<u8> = open_reader(&target)?
        .query_row("SELECT value FROM recovery_fixture", [], |row| row.get(0))?;
    assert_eq!(verified, [0xab, 0xcd]);
    drop(writer);
    drop(db);
    Ok(())
}

#[test]
fn exports_current_wal_and_preserves_a_newer_original_and_occupied_destination() {
    let profile = tempfile::tempdir().unwrap();
    let original = profile.path().join("original.sqlite");
    make_newer_library(&original);
    let untouched = fs::read(&original).unwrap();
    assert!(
        open_original(&original)
            .err()
            .unwrap()
            .downcast_ref::<LibraryTooNew>()
            .is_some()
    );
    assert!(probe_original(&original).is_err());
    let (db, vault) = TemporaryVault::open().unwrap();
    assert_ne!(
        db.path().map(PathBuf::from).as_deref(),
        Some(original.as_path())
    );
    assert!(db.path().is_some());
    let writer = Connection::open(vault.path()).unwrap();
    writer
        .execute_batch(
            "PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE recovery_fixture (value BLOB);
             INSERT INTO recovery_fixture VALUES (x'ABCD');",
        )
        .unwrap();
    let reserved = profile.path().join("existing.sqlite");
    fs::write(&reserved, b"existing").unwrap();
    assert!(export_snapshot(&vault.path(), &reserved).is_err());
    assert_eq!(fs::read(&reserved).unwrap(), b"existing");
    let with_sidecar = profile.path().join("stale.sqlite");
    fs::write(with_sidecar.with_extension("sqlite-wal"), b"stale").unwrap();
    assert!(export_snapshot(&vault.path(), &with_sidecar).is_err());
    assert!(!with_sidecar.exists());
    let private_destination = vault.path().with_file_name("recovery.sqlite");
    assert!(export_snapshot(&vault.path(), &private_destination).is_err());
    assert!(!private_destination.exists());
    let exported = profile.path().join("exported.sqlite");
    export_snapshot(&vault.path(), &exported).unwrap();
    let verified: Vec<u8> = open_reader(&exported)
        .unwrap()
        .query_row("SELECT value FROM recovery_fixture", [], |row| row.get(0))
        .unwrap();
    assert_eq!(verified, [0xab, 0xcd]);
    assert_eq!(fs::read(&original).unwrap(), untouched);
    drop(writer);
    drop(db);
}

/// A library that only a newer build may write.
fn make_newer_library(path: &Path) {
    let setup = Connection::open(path).unwrap();
    setup
        .execute_batch(
            "CREATE TABLE library_writer (id INTEGER PRIMARY KEY, min_generation INTEGER);
             INSERT INTO library_writer VALUES (1, 99999);",
        )
        .unwrap();
}

#[test]
fn retry_does_not_call_a_read_only_library_available() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("library.sqlite");
    drop(Database::new(path.to_str()).unwrap());
    let before = fs::metadata(&path).unwrap().permissions();
    let mut read_only = before.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();
    if fs::OpenOptions::new().write(true).open(&path).is_ok() {
        pleochroma_cut_test_support::skip::report(
            "retry_does_not_call_a_read_only_library_available",
            "the read-only part is left out, this user may write every file",
        );
    } else {
        assert!(probe_original(&path).is_err());
    }
    fs::set_permissions(&path, before).unwrap();
    probe_original(&path).expect("the library can be written again");

    let missing = profile.path().join("new.sqlite");
    probe_original(&missing).expect("a new library can be made here");
    assert!(!missing.exists());
    let deeper = profile.path().join("not/yet/library.sqlite");
    probe_original(&deeper).expect("its folder can be made");
    assert!(!profile.path().join("not").exists());
    let file = profile.path().join("a-file");
    fs::write(&file, b"a file").unwrap();
    assert!(probe_original(&file.join("library.sqlite")).is_err());
}

#[test]
fn a_full_drive_is_no_available_library() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.sqlite");
    fs::write(&path, b"library").unwrap();
    let alone = || {
        let names: Vec<_> = fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [OsString::from("library.sqlite")]);
    };
    room_beside(&path).expect("there is room");
    alone();

    let seen = Cell::new(0);
    let refused = |kind: io::ErrorKind| {
        let error = room_beside_with(&path, |_, bytes| {
            seen.set(bytes.len());
            Err(kind.into())
        })
        .expect_err("the write is refused");
        assert_eq!(seen.replace(0), 1 << 20);
        assert!(
            error.chain().any(|cause| cause
                .downcast_ref::<io::Error>()
                .is_some_and(|cause| cause.kind() == kind)),
            "{error:?}"
        );
        alone();
        error.to_string()
    };
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
        assert_eq!(refused(kind), "There is no room for the library to grow.");
    }
    let other = refused(io::ErrorKind::PermissionDenied);
    assert!(
        other.starts_with("No file can be written beside the library: "),
        "{other}"
    );

    room_beside(&folder.path().join("not/yet/library.sqlite")).expect("the folder above has room");
    assert!(!folder.path().join("not").exists());
}

#[test]
fn a_late_library_is_closed_before_it_is_tried() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("library.sqlite");
    drop(Database::new(path.to_str()).unwrap());
    let late = Database::new(path.to_str()).unwrap();
    prove(&path, Some(late)).expect("the closed library can be opened");
    assert!(!path.with_extension("sqlite-wal").exists());
    prove(&path, None).expect("nothing to close");

    let newer = profile.path().join("newer.sqlite");
    make_newer_library(&newer);
    let error = prove(&newer, None).expect_err("a newer library is refused");
    assert!(error.downcast_ref::<LibraryTooNew>().is_some(), "{error}");
}
