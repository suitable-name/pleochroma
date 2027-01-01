use super::*;

#[test]
fn the_original_is_copied_only_when_something_could_not_be_read() {
    let path = Path::new("settings.toml");
    let unread = [Unread {
        path: "settings.backdrop".to_owned(),
        reason: "odd".to_owned(),
    }];
    assert_eq!(
        keep_original(path, b"x", &[], |_, _| panic!("no copy is needed")),
        None
    );
    assert_eq!(
        keep_original(path, b"x", &unread, |_, _| Ok("copy".into())),
        Some(PathBuf::from("copy"))
    );
    assert_eq!(
        keep_original(path, b"x", &unread, |_, _| Err(
            io::ErrorKind::PermissionDenied.into()
        )),
        None
    );
}

#[test]
fn a_copy_stays_when_its_folder_cannot_be_synced() {
    let folder = tempfile::tempdir().expect("directory");
    for (name, fails) in [("first", true), ("second", false)] {
        let path = folder.path().join(name);
        let mut seen = Vec::new();
        create_verified_copy_with(&path, b"original", verify_backup, |synced| {
            seen.push(synced.to_path_buf());
            if fails {
                Err(io::ErrorKind::Unsupported.into())
            } else {
                Ok(())
            }
        })
        .expect("the copy stays");
        assert_eq!(fs::read(&path).expect("the copy"), b"original");
        assert_eq!(seen, [folder.path().to_path_buf()]);
    }
}

#[test]
fn a_copy_that_cannot_be_written_leaves_nothing() {
    let folder = tempfile::tempdir().expect("directory");
    let taken = folder.path().join("taken");
    fs::write(&taken, b"other").expect("fixture");
    let missing = folder.path().join("missing").join("copy");
    for (path, kind) in [
        (&taken, io::ErrorKind::AlreadyExists),
        (&missing, io::ErrorKind::NotFound),
    ] {
        let error = create_verified_copy_with(path, b"original", verify_backup, |_| {
            panic!("no copy, no sync")
        })
        .expect_err("refused");
        assert_eq!(error.kind(), kind);
    }
    assert_eq!(fs::read(&taken).expect("untouched"), b"other");
    assert!(!folder.path().join("missing").exists());
}

#[test]
fn a_copy_that_does_not_match_is_refused() {
    let folder = tempfile::tempdir().expect("directory");
    let good = folder.path().join("good");
    fs::write(&good, b"original").expect("fixture");
    assert!(verify_backup(&good, b"original").is_ok());
    let other = verify_backup(&good, b"changed").expect_err("other bytes");
    assert_eq!(other.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        other.to_string(),
        "The backup does not match the original settings."
    );
    let not_a_file = verify_backup(folder.path(), b"original").expect_err("a folder");
    assert_eq!(not_a_file.kind(), io::ErrorKind::InvalidData);
    assert_eq!(not_a_file.to_string(), "The backup must be a regular file");

    let path = folder.path().join("copy");
    let error = create_verified_copy_with(
        &path,
        b"original",
        |_, _| Err(io::ErrorKind::InvalidData.into()),
        |_| panic!("no copy, no sync"),
    )
    .expect_err("refused");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(!path.exists());
}

#[test]
fn existing_copy_looks_only_at_the_files_of_this_settings_file() {
    let folder = tempfile::tempdir().expect("settings directory");
    let path = folder.path().join("settings.toml");
    let write = |name: &str| fs::write(folder.path().join(name), b"x").expect("fixture");

    assert_eq!(existing_copy(&path, b"x"), None);
    write("other.toml.corrupt-1");
    write("settings.toml.bak");
    assert_eq!(existing_copy(&path, b"x"), None);
    write("settings.toml.corrupt-2");
    write("settings.toml.corrupt-1");
    assert_eq!(
        existing_copy(&path, b"x"),
        Some(folder.path().join("settings.toml.corrupt-1"))
    );
    let unlisted = folder.path().join("missing").join("settings.toml");
    assert_eq!(existing_copy(&unlisted, b"x"), None);
}
