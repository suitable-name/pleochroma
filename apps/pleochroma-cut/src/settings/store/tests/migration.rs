//! [`copy_legacy_settings_if_absent`] takes both paths, so these tests use temp directories
//! instead of the real config directory.

use super::*;

#[test]
fn migrates_when_editor_settings_are_absent() {
    let dir = tempfile::tempdir().unwrap();
    let old_path = dir.path().join("old-settings.toml");
    let new_path = dir.path().join("new-settings.toml");
    std::fs::write(&old_path, "[settings]\nexposure = 2.5\n").unwrap();

    copy_legacy_settings_if_absent(&old_path, &new_path);

    assert!(new_path.exists());
    assert_eq!(
        std::fs::read_to_string(&new_path).unwrap(),
        std::fs::read_to_string(&old_path).unwrap()
    );
    // Copy, never move: the legacy file must still be there afterward.
    assert!(old_path.exists());
}

#[test]
fn does_not_fire_when_editor_settings_already_exist() {
    let dir = tempfile::tempdir().unwrap();
    let old_path = dir.path().join("old-settings.toml");
    let new_path = dir.path().join("new-settings.toml");
    std::fs::write(&old_path, "[settings]\nexposure = 2.5\n").unwrap();
    std::fs::write(&new_path, "[settings]\nexposure = 9.9\n").unwrap();

    copy_legacy_settings_if_absent(&old_path, &new_path);

    // Untouched -- the editor's own file must never be clobbered by a legacy
    // one, even though the legacy file exists and differs.
    assert_eq!(
        std::fs::read_to_string(&new_path).unwrap(),
        "[settings]\nexposure = 9.9\n"
    );
}

#[test]
fn survives_a_missing_legacy_file() {
    let dir = tempfile::tempdir().unwrap();
    let old_path = dir.path().join("does-not-exist.toml");
    let new_path = dir.path().join("new-settings.toml");

    copy_legacy_settings_if_absent(&old_path, &new_path);

    assert!(
        !new_path.exists(),
        "nothing to migrate from -> nothing written"
    );
}

#[test]
fn survives_an_unreadable_legacy_file() {
    // A folder where a file is expected cannot be read: the case "exists but unreadable",
    // apart from "absent".
    let dir = tempfile::tempdir().unwrap();
    let old_path = dir.path().join("old-settings.toml");
    std::fs::create_dir_all(&old_path).unwrap();
    let new_path = dir.path().join("new-settings.toml");

    copy_legacy_settings_if_absent(&old_path, &new_path);

    assert!(
        !new_path.exists(),
        "a failed copy must not leave a partial/empty destination file"
    );
}

#[test]
fn creates_the_destination_directory_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    let old_path = dir.path().join("old-settings.toml");
    std::fs::write(&old_path, "[settings]\nexposure = 3.0\n").unwrap();
    let new_path = dir.path().join("nested").join("new-settings.toml");

    copy_legacy_settings_if_absent(&old_path, &new_path);

    assert!(new_path.exists());
}
