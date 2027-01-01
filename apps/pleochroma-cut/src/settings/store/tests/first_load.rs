//! The first start and a damaged file.

use super::*;

#[test]
fn missing_file_falls_back_to_defaults_without_panicking() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("does-not-exist.toml");
    let loaded = load_or_default(&path);
    assert_eq!(loaded, SettingsFile::default());
}

#[test]
fn corrupt_file_falls_back_to_defaults_without_panicking() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, "this is { not [ valid toml at all").unwrap();
    let loaded = load_or_default(&path);
    assert_eq!(loaded, defaults_for_existing_install());
}

#[test]
fn unreadable_directory_in_place_of_file_falls_back_to_defaults() {
    // A directory in place of a file makes `read_to_string` fail with something
    // other than `NotFound`, exercising the third fallback arm.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::create_dir_all(&path).unwrap();
    let loaded = load_or_default(&path);
    assert_eq!(loaded, defaults_for_existing_install());
}

/// Only an ABSENT file is a brand-new install: it starts in the Simple interface with
/// the welcome tour still to come.
#[test]
fn a_missing_file_is_a_new_install_that_starts_simple_with_the_tour_pending() {
    let dir = tempfile::tempdir().unwrap();
    let loaded = load_or_default(&dir.path().join("does-not-exist.toml"));
    assert_eq!(loaded.settings.ui_mode, UiMode::Simple);
    assert!(!loaded.settings.ui_flags.first_run_tour_done);
}

/// A file that existed but could not be used belongs to someone who already uses the
/// app: they keep every control and get no tour.
#[test]
fn a_corrupt_or_unreadable_file_keeps_the_full_interface_and_skips_the_tour() {
    let dir = tempfile::tempdir().unwrap();
    let corrupt = dir.path().join("corrupt.toml");
    std::fs::write(&corrupt, "this is { not [ valid toml at all").unwrap();
    let unreadable = dir.path().join("a-directory.toml");
    std::fs::create_dir_all(&unreadable).unwrap();
    for path in [corrupt, unreadable] {
        let loaded = load_or_default(&path);
        assert_eq!(loaded.settings.ui_mode, UiMode::Advanced, "{path:?}");
        assert!(loaded.settings.ui_flags.first_run_tour_done, "{path:?}");
    }
}

/// A file without the interface keys belongs to an existing user: it loads Advanced with
/// the tour done, not the newcomer's defaults.
#[test]
fn an_existing_file_without_the_interface_keys_loads_advanced_with_the_tour_done() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, "[settings]\nexposure = 1.0\n").unwrap();
    let loaded = load_or_default(&path);
    assert_eq!(loaded.settings.ui_mode, UiMode::Advanced);
    assert!(loaded.settings.ui_flags.first_run_tour_done);
}

#[test]
fn partially_corrupt_file_keeps_valid_fields_and_defaults_missing_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    // Valid TOML, missing most fields, with an extra unknown key -- must still
    // parse, defaulting everything not present.
    std::fs::write(
        &path,
        "[settings]\nexposure = 1.75\nsomething_unknown = true\n",
    )
    .unwrap();
    let loaded = load_or_default(&path);
    assert_eq!(loaded.settings.exposure, 1.75);
    assert_eq!(
        loaded.settings.target_samples,
        AppSettings::default().target_samples
    );
    // Built-ins still get filled in even with no [[presets]] at all.
    assert_eq!(
        loaded.presets.len(),
        crate::settings::model::built_in_presets().len()
    );
}
