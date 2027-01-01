//! Where the settings file and the library live.

use super::*;

#[test]
fn default_settings_path_is_non_empty_and_ends_with_settings_file_name() {
    let path = default_settings_path();
    assert!(path.to_string_lossy().ends_with("settings.toml"));
    assert!(path.components().any(|c| c.as_os_str() == APP_DIR_NAME));
}

#[test]
fn the_library_override_wins_over_every_other_place() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LIBRARY_FILE_NAME), b"").unwrap();
    let path = library_path_from(
        Some(OsString::from("D:/libraries/mine.sqlite")),
        Some(dir.path().to_path_buf()),
        Some(dir.path().join("config")),
    );
    assert_eq!(path, PathBuf::from("D:/libraries/mine.sqlite"));
}

#[test]
fn an_existing_library_in_the_working_directory_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LIBRARY_FILE_NAME), b"").unwrap();
    let path = library_path_from(
        None,
        Some(dir.path().to_path_buf()),
        Some(dir.path().join("config")),
    );
    assert_eq!(path, dir.path().join(LIBRARY_FILE_NAME));
}

#[test]
fn without_a_local_library_it_lives_beside_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let path = library_path_from(
        Some(OsString::new()),
        Some(dir.path().to_path_buf()),
        Some(config.clone()),
    );
    assert_eq!(path, config.join(APP_DIR_NAME).join(LIBRARY_FILE_NAME));
    assert_eq!(
        path.parent(),
        default_settings_path_under_for_test(&config).parent()
    );
}

/// The settings file under `config`, as [`settings_path_under`] builds it.
fn default_settings_path_under_for_test(config: &Path) -> PathBuf {
    config.join(APP_DIR_NAME).join(SETTINGS_FILE_NAME)
}
