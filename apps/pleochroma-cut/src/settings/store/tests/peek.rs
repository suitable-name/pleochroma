//! The values that are read before the window exists.

use super::*;

#[test]
fn peeking_the_scale_reads_the_saved_percentage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut file = SettingsFile::default();
    file.settings.ui_scale_percent = 125;
    save(&path, &file).unwrap();
    assert_eq!(peek_ui_scale_percent_at(&path), 125);
}

#[test]
fn peeking_the_scale_never_fails() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    // No file, a directory, broken TOML, a missing key, an unoffered value, a
    // negative one, a value of the wrong type and a key in the wrong table.
    assert_eq!(
        peek_ui_scale_percent_at(&dir.path().join("does-not-exist.toml")),
        0
    );
    assert_eq!(peek_ui_scale_percent_at(dir.path()), 0);
    assert_eq!(
        peek_ui_scale_percent_at(&write("broken.toml", "not { toml")),
        0
    );
    assert_eq!(
        peek_ui_scale_percent_at(&write("no-key.toml", "[settings]\nexposure = 1.0\n")),
        0
    );
    assert_eq!(
        peek_ui_scale_percent_at(&write("odd.toml", "[settings]\nui_scale_percent = 133\n")),
        0
    );
    assert_eq!(
        peek_ui_scale_percent_at(&write(
            "negative.toml",
            "[settings]\nui_scale_percent = -125\n"
        )),
        0
    );
    assert_eq!(
        peek_ui_scale_percent_at(&write(
            "text.toml",
            "[settings]\nui_scale_percent = \"125\"\n"
        )),
        0
    );
    assert_eq!(
        peek_ui_scale_percent_at(&write("top-level.toml", "ui_scale_percent = 125\n")),
        0
    );
}

#[test]
fn peeking_the_path_cache_limit_reads_the_saved_value_and_never_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut file = SettingsFile::default();
    file.settings.path_cache_disk_limit_gb = 120;
    save(&path, &file).unwrap();
    assert_eq!(peek_path_cache_disk_limit_gb_at(&path), 120);

    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    // No file, a directory, broken TOML, a missing key, a negative value and one of the wrong
    // type all give the default.
    for path in [
        dir.path().join("does-not-exist.toml"),
        dir.path().to_path_buf(),
        write("broken.toml", "not { toml"),
        write("no-key.toml", "[settings]\nexposure = 1.0\n"),
        write(
            "negative.toml",
            "[settings]\npath_cache_disk_limit_gb = -5\n",
        ),
        write(
            "text.toml",
            "[settings]\npath_cache_disk_limit_gb = \"120\"\n",
        ),
    ] {
        assert_eq!(
            peek_path_cache_disk_limit_gb_at(&path),
            DEFAULT_PATH_CACHE_DISK_LIMIT_GB,
            "{path:?}"
        );
    }
}

#[test]
fn peeking_the_radv_answer_reads_what_was_saved_and_never_fails() {
    use crate::settings::model::RadvWorkaroundChoice;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    for choice in [RadvWorkaroundChoice::On, RadvWorkaroundChoice::Off] {
        let mut file = SettingsFile::default();
        file.settings.radv_scheduler_workaround = Some(choice);
        save(&path, &file).unwrap();
        assert_eq!(peek_radv_choice_at(&path), Some(choice));
    }
    // Not answered: no key, no file, a directory, broken TOML.
    save(&path, &SettingsFile::default()).unwrap();
    assert_eq!(peek_radv_choice_at(&path), None);
    assert_eq!(
        peek_radv_choice_at(&dir.path().join("does-not-exist.toml")),
        None
    );
    assert_eq!(peek_radv_choice_at(dir.path()), None);
    std::fs::write(&path, "not { toml").unwrap();
    assert_eq!(peek_radv_choice_at(&path), None);
}
