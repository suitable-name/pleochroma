//! Two instances that write the same file.

use super::*;

#[test]
fn reverse_close_order_merges_fields_and_presets_across_later_flushes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    store::save(&path, &SettingsFile::default()).unwrap();
    let (first, _) = SettingsPersister::load(path.clone()).unwrap();
    let (second, _) = SettingsPersister::load(path.clone()).unwrap();

    second.update(|file| {
        file.settings.exposure = 2.5;
        let key = file.presets[0].key();
        file.set_preset_export_usable_by_id(&key, true).unwrap();
    });
    second.try_flush().unwrap();
    drop(second);

    first.update(|file| {
        file.settings.max_bounces = 42;
        let key = file.presets[1].key();
        file.set_preset_export_usable_by_id(&key, true).unwrap();
    });
    first.try_flush().unwrap();
    first.update(|file| file.settings.set_ui_scale_percent(125));
    first.try_flush().unwrap();
    let written = std::fs::read(&path).unwrap();
    first.try_flush().unwrap();
    drop(first);

    let file = store::load_or_default(&path);
    assert_eq!(file.settings.exposure, 2.5);
    assert_eq!(file.settings.max_bounces, 42);
    assert_eq!(file.settings.ui_scale_percent, 125);
    assert!(file.presets[0].flags.export_usable);
    assert!(file.presets[1].flags.export_usable);
    assert_eq!(std::fs::read(&path).unwrap(), written);
}

#[test]
fn simultaneous_writers_merge_disjoint_changes_on_first_install() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let (first, _) = SettingsPersister::load(path.clone()).unwrap();
    let (second, _) = SettingsPersister::load(path.clone()).unwrap();
    let start = Arc::new(std::sync::Barrier::new(2));
    let gated_snapshot = || -> DiskOverride {
        let start = Arc::clone(&start);
        let first = std::sync::atomic::AtomicBool::new(true);
        Arc::new(move |file| {
            let changed = file.settings.exposure == 2.5 || file.settings.max_bounces == 42;
            if changed && first.swap(false, Ordering::Relaxed) {
                start.wait();
            }
        })
    };
    first.set_disk_override(Some(gated_snapshot()));
    second.set_disk_override(Some(gated_snapshot()));
    first.update(|file| file.settings.exposure = 2.5);
    second.update(|file| file.settings.max_bounces = 42);

    let first = thread::spawn(move || first.try_flush());
    second.try_flush().unwrap();
    first.join().unwrap().unwrap();
    let file = store::load_or_default(&path);
    assert_eq!(file.settings.exposure, 2.5);
    assert_eq!(file.settings.max_bounces, 42);
}

#[test]
fn an_edit_queued_while_a_commit_runs_remains_dirty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let (writer, _) = SettingsPersister::load(path.clone()).unwrap();
    let writer = Arc::new(writer);
    let (entered_sender, entered_receiver) = mpsc::channel();
    let release = Arc::new(std::sync::Barrier::new(2));
    writer.set_disk_override(Some(Arc::new({
        let release = Arc::clone(&release);
        let first = std::sync::atomic::AtomicBool::new(true);
        move |file| {
            if file.settings.exposure == 2.5 && first.swap(false, Ordering::Relaxed) {
                entered_sender.send(()).unwrap();
                release.wait();
            }
        }
    })));
    writer.update(|file| file.settings.exposure = 2.5);
    let first = {
        let writer = Arc::clone(&writer);
        thread::spawn(move || writer.try_flush())
    };
    entered_receiver.recv_timeout(FLUSH_WAIT).unwrap();
    writer.update(|file| {
        file.settings.exposure = 3.5;
        file.settings.max_bounces = 42;
    });
    release.wait();
    first.join().unwrap().unwrap();
    writer.try_flush().unwrap();
    let written = store::load_or_default(&path);
    assert_eq!(written.settings.exposure, 3.5);
    assert_eq!(written.settings.max_bounces, 42);
}

#[test]
fn a_concurrent_recovery_does_not_authorize_overwriting_the_recovered_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let original = b"presets = false\n";
    std::fs::write(&path, original).unwrap();
    let (first, _) = SettingsPersister::load(path.clone()).unwrap();
    let (second, _) = SettingsPersister::load(path.clone()).unwrap();
    first.update(|file| file.settings.exposure = 2.5);
    second.update(|file| file.settings.exposure = 3.5);
    let first_backup = path.with_file_name("first-backup.toml");
    let second_backup = path.with_file_name("second-backup.toml");
    try_backup(&first, RecoveryBackup::Export(first_backup.clone())).unwrap();
    assert!(try_backup(&second, RecoveryBackup::Export(second_backup.clone())).is_err());
    assert!(matches!(
        second.try_flush(),
        Err(SettingsWriteError::RecoveryRequired)
    ));
    assert_eq!(std::fs::read(first_backup).unwrap(), original);
    assert!(!second_backup.exists());
    assert_eq!(store::load_or_default(&path).settings.exposure, 2.5);
}

#[test]
fn an_ordinary_commit_migrates_legacy_workers_and_preserves_future_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let original = concat!(
        "format_version = 999\n",
        "[settings]\nexposure = 1.0\nopaque = { future = 'kept' }\n",
        "[[settings.remote_workers]]\nname = 'A'\naddress = 'a.lan:7878'\n",
    );
    std::fs::write(&path, original).unwrap();
    let (writer, _) = SettingsPersister::load(path.clone()).unwrap();
    writer.update(|file| file.settings.exposure = 2.5);
    writer.try_flush().unwrap();
    let document: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(document["format_version"].as_integer(), Some(999));
    assert_eq!(
        document["settings"]["opaque"]["future"].as_str(),
        Some("kept")
    );
    assert!(document["settings"].get("remote_workers").is_none());
    let saved = store::load_or_default(&path);
    assert_eq!(saved.settings.exposure, 2.5);
    assert_eq!(
        saved.settings.remote.unwrap().connection.address,
        "a.lan:7878"
    );
}
