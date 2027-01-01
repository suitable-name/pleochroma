//! Writing at once and after a delay.

use super::*;

/// How many polls of `step` fit in `wait`: the polling loops below count polls instead of
/// reading a clock.
fn polls(wait: Duration, step: Duration) -> u32 {
    u32::try_from(wait.as_millis() / step.as_millis()).unwrap_or(u32::MAX)
}

#[test]
fn flush_writes_immediately_without_waiting_for_the_debounce() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let persister = SettingsPersister::spawn(path.clone(), SettingsFile::default());

    // 2.5 is exactly representable in both f32 and f64, so it round-trips through
    // TOML without the long decimal tail an arbitrary value like 1.9 would pick up.
    persister.update(|s| s.settings.exposure = 2.5);
    persister.try_flush().unwrap();
    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(contents.contains("exposure = 2.5"), "{contents}");
}

#[test]
fn snapshot_reflects_update_immediately_even_before_the_write_lands() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let persister = SettingsPersister::spawn(path, SettingsFile::default());
    persister.update(|s| s.settings.max_bounces = 42);
    assert_eq!(persister.snapshot().settings.max_bounces, 42);
    persister.close_without_flushing();
}

/// A design's own lighting is shown while the light controls still write the settings.
/// With the normal values installed as the override, closing the app (a flush) leaves the
/// file holding them; the in-memory settings hold what the controls set; clearing the
/// override lets the in-memory values reach the disk.
#[test]
fn a_disk_override_keeps_loaned_values_out_of_the_file_but_not_out_of_memory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let persister = SettingsPersister::spawn(path.clone(), SettingsFile::default());
    // 1.5, 2.5 and 3.5 are exactly representable, see the flush test.
    persister.update(|s| s.settings.exposure = 1.5);
    persister.flush();
    assert_eq!(store::load_or_default(&path).settings.exposure, 1.5);

    // The normal exposure is pinned; the design's lighting then moves the control.
    persister.set_disk_override(Some(Arc::new(|file: &mut SettingsFile| {
        file.settings.exposure = 1.5;
    })));
    persister.update(|s| {
        s.settings.exposure = 2.5;
        s.settings.max_bounces = 42;
    });
    assert_eq!(
        persister.snapshot().settings.exposure,
        2.5,
        "the controls still read what they set"
    );

    // Closing the app writes the snapshot through the override.
    persister.flush();
    let on_disk = store::load_or_default(&path).settings;
    assert_eq!(
        on_disk.exposure, 1.5,
        "the normal exposure is what the file keeps"
    );
    assert_eq!(
        on_disk.max_bounces, 42,
        "a setting the override does not name is saved"
    );

    // Letting go of the override writes the in-memory values.
    persister.set_disk_override(None);
    persister.update(|s| s.settings.exposure = 3.5);
    persister.flush();
    assert_eq!(store::load_or_default(&path).settings.exposure, 3.5);
}

/// The override reaches the debounced write too, so an app that is killed (not closed)
/// while a design's lighting shows does not leave it in the file either.
#[test]
fn a_disk_override_also_applies_to_the_debounced_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let persister = SettingsPersister::spawn(path.clone(), SettingsFile::default());
    persister.set_disk_override(Some(Arc::new(|file: &mut SettingsFile| {
        file.settings.exposure = 1.5;
    })));
    persister.update(|s| s.settings.exposure = 2.5);

    let mut left = polls(Duration::from_secs(10), Duration::from_millis(50));
    let written = loop {
        if let Ok(contents) = std::fs::read_to_string(&path)
            && contents.contains("exposure = ")
        {
            break contents;
        }
        assert!(left > 0, "the debounced write never came");
        left -= 1;
        thread::sleep(Duration::from_millis(50));
    };
    assert!(written.contains("exposure = 1.5"), "{written}");
    assert!(!written.contains("exposure = 2.5"), "{written}");
}

/// A recent file recorded through the persister is written on exit.
#[test]
fn a_recent_file_recorded_through_the_persister_survives_flush() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let persister = SettingsPersister::spawn(path.clone(), SettingsFile::default());

    persister.update(|s| {
        s.settings
            .record_recent_native_file("saved-this-session.psdd".to_owned());
    });
    persister.flush();

    // `flush` returns after the write, so no polling is needed.
    let on_disk = store::load_or_default(&path);
    assert_eq!(
        on_disk.settings.recent_native_files,
        vec!["saved-this-session.psdd".to_owned()]
    );
}

/// A clean session must preserve the newer document byte for byte.
#[test]
fn a_clean_flush_preserves_a_file_written_by_another_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let persister = SettingsPersister::spawn(path.clone(), SettingsFile::default());

    let mut direct = SettingsFile::default();
    direct
        .settings
        .record_recent_native_file("written-directly.psdd".to_owned());
    store::save(&path, &direct).unwrap();
    let original = std::fs::read(&path).unwrap();
    persister.try_flush().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn the_installed_handle_is_per_thread_and_shares_the_persisters_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let persister = Arc::new(SettingsPersister::spawn(path, SettingsFile::default()));
    SettingsPersister::install_for_this_thread(&persister);

    let installed = SettingsPersister::installed_for_this_thread().expect("installed");
    assert!(Arc::ptr_eq(&installed, &persister));
    installed.update(|s| s.settings.max_bounces = 17);
    assert_eq!(persister.snapshot().settings.max_bounces, 17);

    // Another thread has its own (empty) slot.
    let elsewhere = thread::spawn(|| SettingsPersister::installed_for_this_thread().is_none())
        .join()
        .unwrap();
    assert!(elsewhere);
    persister.close_without_flushing();
}
