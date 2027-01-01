use super::{Destination, publish};
use pleochroma_net::atomic_write::refuse_hard_links_in;
use std::{fs, io};

#[test]
fn the_first_save_works_where_hard_links_are_unsupported() {
    let dir = tempfile::tempdir().expect("settings directory");
    let path = dir.path().join("settings.toml");
    let links = refuse_hard_links_in(dir.path());
    publish::<io::Error>(&path, b"exposure = 2.5\n", Destination::Absent, || Ok(()))
        .expect("the fallback publishes");
    assert_eq!(fs::read(&path).expect("written"), b"exposure = 2.5\n");
    assert_eq!(fs::read_dir(dir.path()).expect("lists").count(), 1);
    assert_eq!(links.refused(), 1);
    #[cfg(unix)]
    assert_private(&path);
}

#[test]
fn the_fallback_never_replaces_a_file_created_in_between() {
    let dir = tempfile::tempdir().expect("settings directory");
    let links = refuse_hard_links_in(dir.path());
    assert_late_file_survives(dir.path());
    assert_eq!(links.refused(), 1);
}

#[test]
fn the_link_route_still_refuses_a_late_file() {
    let dir = tempfile::tempdir().expect("settings directory");
    assert_late_file_survives(dir.path());
}

fn assert_late_file_survives(folder: &std::path::Path) {
    let path = folder.join("settings.toml");
    let result = publish::<io::Error>(&path, b"ours\n", Destination::Absent, || {
        fs::write(&path, b"theirs\n")
    });
    let error = result.expect_err("the late file is a conflict");
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&path).expect("kept"), b"theirs\n");
    assert_eq!(fs::read_dir(folder).expect("lists").count(), 1);
}

#[test]
fn replacing_a_settings_file_keeps_its_contents_private() {
    let dir = tempfile::tempdir().expect("settings directory");
    let path = dir.path().join("settings.toml");
    fs::write(&path, b"old\n").expect("previous settings");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("set mode");
    }
    publish::<io::Error>(&path, b"new\n", Destination::Replace, || Ok(()))
        .expect("replace settings");
    assert_eq!(fs::read(&path).expect("replaced"), b"new\n");
    assert_eq!(fs::read_dir(dir.path()).expect("lists").count(), 1);
    #[cfg(unix)]
    assert_private(&path);
}

#[test]
fn a_recheck_error_keeps_the_earlier_settings_file() {
    let dir = tempfile::tempdir().expect("settings directory");
    let path = dir.path().join("settings.toml");
    fs::write(&path, b"old\n").expect("previous settings");
    let error = publish::<io::Error>(&path, b"new\n", Destination::Replace, || {
        Err(io::ErrorKind::Interrupted.into())
    })
    .expect_err("the recheck refused");
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert_eq!(fs::read(&path).expect("earlier settings"), b"old\n");
    assert_eq!(fs::read_dir(dir.path()).expect("lists").count(), 1);
}

#[cfg(unix)]
#[test]
fn a_linked_settings_file_stays_a_link_and_its_target_is_updated() {
    use crate::settings::{SettingsFile, SettingsPersister};
    use crate::settings::store::{
        RecoveryBackup, SettingsLoadOutcome, load_or_default, load_with_outcome,
        save_after_recovery,
    };
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().expect("settings directory");
    let real_folder = dir.path().join("real");
    let config = dir.path().join("config");
    fs::create_dir(&real_folder).expect("real folder");
    fs::create_dir(&config).expect("config folder");
    let real = real_folder.join("settings.toml");
    let link = config.join("settings.toml");
    fs::write(&real, "[settings]\nexposure = 1.0\n").expect("settings");
    symlink(&real, &link).expect("link");

    let (persister, _) = SettingsPersister::load(link.clone()).expect("load");
    persister.update(|file| file.settings.exposure = 2.5);
    persister.try_flush().expect("saved");
    drop(persister);
    assert!(is_link(&link));
    assert!((load_or_default(&real).settings.exposure - 2.5).abs() < f32::EPSILON);
    assert_eq!(fs::read_dir(&real_folder).expect("lists").count(), 1);
    let mut names: Vec<_> = fs::read_dir(&config)
        .expect("lists")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    names.sort();
    let expected = ["settings.toml", "settings.toml.lock"].map(std::ffi::OsString::from);
    assert_eq!(names, expected);

    fs::write(&real, "presets = false\n").expect("damaged settings");
    let copy = config.join("copy.toml");
    save_after_recovery(
        &link,
        &SettingsFile::default(),
        RecoveryBackup::Export(copy.clone()),
    )
    .expect("recovered");
    assert!(is_link(&link));
    assert_eq!(load_with_outcome(&real).1, SettingsLoadOutcome::Loaded);
    assert_eq!(fs::read(&copy).expect("copy"), b"presets = false\n");
}

#[test]
fn a_file_and_a_chain_of_links_are_replaced_at_the_right_place() {
    let dir = tempfile::tempdir().expect("settings directory");
    let file = dir.path().join("settings.toml");
    fs::write(&file, b"old\n").expect("previous settings");
    publish::<io::Error>(&file, b"new\n", Destination::Replace, || Ok(()))
        .expect("replace a file");
    assert_eq!(fs::read(&file).expect("replaced"), b"new\n");

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let first = dir.path().join("first.toml");
        let second = dir.path().join("second.toml");
        symlink("settings.toml", &second).expect("second link");
        symlink("second.toml", &first).expect("first link");
        publish::<io::Error>(&first, b"behind\n", Destination::Replace, || Ok(()))
            .expect("replace behind the chain");
        assert_eq!(fs::read(&file).expect("replaced"), b"behind\n");
        assert!(is_link(&first));
        assert!(is_link(&second));

        let left = dir.path().join("left.toml");
        let right = dir.path().join("right.toml");
        symlink("right.toml", &left).expect("left link");
        symlink("left.toml", &right).expect("right link");
        let entries = fs::read_dir(dir.path()).expect("lists").count();
        let error = publish::<io::Error>(&left, b"lost\n", Destination::Replace, || Ok(()))
            .expect_err("a circle is refused");
        assert_eq!(error.to_string(), "the links lead in a circle");
        assert!(is_link(&left));
        assert!(is_link(&right));
        assert_eq!(fs::read_dir(dir.path()).expect("lists").count(), entries);
    }
}

#[cfg(unix)]
fn is_link(path: &std::path::Path) -> bool {
    fs::symlink_metadata(path).expect("metadata").is_symlink()
}

#[cfg(unix)]
fn assert_private(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(fs::metadata(path).expect("metadata").permissions().mode() & 0o777, 0o600);
}
