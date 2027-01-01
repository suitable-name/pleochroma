//! Saves that meet a file that vanished or broke, a panic or a writer that ended, and the
//! names a backup may take.

use super::*;
use crate::harness_support::refuse_next_thread;
use crate::settings::model::{Existing, RemoteEndpoint};
use pleochroma_cut_core::rough_plan::locate::{Projection, RigProfile, ViewPose};
use std::sync::atomic::{AtomicBool, Ordering};

const GOOD: &[u8] = b"[settings]\nexposure = 1.0\n";
const BROKEN: &[u8] = b"[settings";
const PAUSED: &[u8] = b"presets = false\n";

/// Asks for the backup and waits for the answer.
pub(super) fn try_backup(
    persister: &SettingsPersister,
    backup: RecoveryBackup,
) -> io::Result<PathBuf> {
    recovery_answer(persister, backup).map_err(|error| match error {
        SettingsRecoveryError::Backup(error) | SettingsRecoveryError::Save { error, .. } => error,
    })
}

fn recovery_answer(
    persister: &SettingsPersister,
    backup: RecoveryBackup,
) -> Result<PathBuf, SettingsRecoveryError> {
    let (sender, receiver) = mpsc::channel();
    persister.back_up_and_enable(backup, move |result| sender.send(result).unwrap());
    receiver.recv_timeout(FLUSH_WAIT).expect("recovery response")
}

pub(super) fn endpoint(name: &str) -> RemoteEndpoint {
    RemoteEndpoint::new(crate::settings::WorkerSettings {
        name: name.into(),
        address: format!("{name}.lan:7878"),
        cert_dir: format!("worker-certs/{name}"),
        ..Default::default()
    })
}

/// A temporary folder and a settings file in it that holds `bytes`.
fn folder_with(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    std::fs::write(&path, bytes).unwrap();
    (folder, path)
}

fn loaded(path: &Path) -> SettingsPersister {
    SettingsPersister::load(path.to_owned()).unwrap().0
}

/// What the writer tells from now on.
fn listened(writer: &SettingsPersister) -> mpsc::Receiver<SaveNews> {
    let (send, receive) = mpsc::channel();
    writer.set_news_handler(move |news| {
        let _ = send.send(news);
    });
    receive
}

fn told(news: &mpsc::Receiver<SaveNews>) -> Vec<SaveNews> {
    news.try_iter().collect()
}

fn rig(stone_n: f64) -> RigProfile {
    let views: Vec<ViewPose> = RigProfile::side_layout(
        150.0,
        30.0,
        Projection::Pinhole { focal_px: 4000.0 },
        [4000, 3000],
    );
    RigProfile::new("Rig 1", views, stone_n)
}

#[test]
fn a_deleted_settings_file_is_written_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    let mut file = SettingsFile::default();
    file.settings.exposure = 2.5;
    file.settings.remote = Some(endpoint("a"));
    let mut preset = file.presets[0].clone();
    preset.name = "Bench".into();
    preset.flags.built_in = false;
    file.save_user_preset(preset, Existing::Ask).unwrap();
    store::save(&path, &file).unwrap();
    let writer = loaded(&path);
    let news = listened(&writer);

    std::fs::remove_file(&path).unwrap();
    writer.update(|file| file.settings.max_bounces = 42);
    writer.try_flush().unwrap();

    let saved = store::load_or_default(&path);
    assert_eq!(saved.settings.exposure, 2.5);
    assert_eq!(saved.settings.max_bounces, 42);
    assert!(saved.find_preset("Bench").is_some());
    assert_eq!(
        saved.settings.remote.map(|remote| remote.connection.address),
        Some("a.lan:7878".to_owned())
    );
    assert_eq!(told(&news), []);
}

#[test]
fn a_path_that_is_not_there_is_an_error_and_no_absent_file() {
    let (_folder, path) = folder_with(GOOD);
    let writer = loaded(&path);
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    writer.update(|file| file.settings.max_bounces = 42);
    let answer = writer.try_flush();
    assert!(
        matches!(answer, Err(SettingsWriteError::Io(_))),
        "{answer:?}"
    );
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 0);
}

#[test]
fn a_file_that_breaks_while_running_asks_once_and_can_be_backed_up() {
    let (folder, path) = folder_with(GOOD);
    let writer = loaded(&path);
    let news = listened(&writer);
    std::fs::write(&path, BROKEN).unwrap();

    for change in [
        (|file: &mut SettingsFile| file.settings.exposure = 2.5) as fn(&mut SettingsFile),
        |file| file.settings.max_bounces = 42,
    ] {
        writer.update(change);
        let answer = writer.try_flush();
        assert!(
            matches!(answer, Err(SettingsWriteError::RecoveryRequired)),
            "{answer:?}"
        );
    }
    assert_eq!(told(&news), [SaveNews::NeedsRecovery]);
    assert_eq!(std::fs::read(&path).unwrap(), BROKEN);

    let export = folder.path().join("original.toml");
    let backup = try_backup(&writer, RecoveryBackup::Export(export.clone())).unwrap();
    assert_eq!(backup, export);
    assert_eq!(std::fs::read(&export).unwrap(), BROKEN);
    let saved = store::load_or_default(&path).settings;
    assert_eq!((saved.exposure, saved.max_bounces), (2.5, 42));
    assert_eq!(told(&news), []);

    writer.update(|file| file.settings.max_bounces = 20);
    writer.try_flush().unwrap();
}

#[test]
fn an_empty_file_can_be_left_behind_by_the_recovery() {
    let (_folder, path) = folder_with(b"");
    let (writer, outcome) = SettingsPersister::load(path.clone()).unwrap();
    let crate::settings::store::SettingsLoadOutcome::PreservedCorruption { backup } = outcome
    else {
        panic!("expected a preserved copy, got {outcome:?}");
    };
    writer.update(|file| file.settings.exposure = 2.5);
    assert!(writer.try_flush().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"");

    try_backup(&writer, RecoveryBackup::Existing(backup)).unwrap();
    writer.update(|file| file.settings.exposure = 3.0);
    writer.try_flush().unwrap();
    let saved = store::load_or_default(&path).settings;
    assert_eq!(saved.exposure.to_bits(), 3.0_f32.to_bits());
    assert_eq!(saved.ui_mode, crate::settings::model::UiMode::Advanced);
}

#[test]
fn a_repaired_file_is_saved_again_without_a_decision() {
    let (_folder, path) = folder_with(GOOD);
    let writer = loaded(&path);
    let news = listened(&writer);
    std::fs::write(&path, BROKEN).unwrap();
    writer.update(|file| file.settings.max_bounces = 42);
    assert!(writer.try_flush().is_err());
    std::fs::write(&path, b"[settings]\nexposure = 3.0\n").unwrap();
    assert!(writer.resume());
    let saved = store::load_or_default(&path).settings;
    assert_eq!((saved.exposure, saved.max_bounces), (3.0, 42));
    assert_eq!(told(&news), [SaveNews::NeedsRecovery, SaveNews::Resumed]);

    let (_folder, path) = folder_with(GOOD);
    let writer = loaded(&path);
    std::fs::write(&path, BROKEN).unwrap();
    writer.update(|file| file.rig_profiles.push(rig(1.76)));
    assert!(writer.try_flush().is_err());
    let mut theirs = SettingsFile::default();
    theirs.rig_profiles.push(rig(1.5));
    std::fs::write(&path, toml::to_string_pretty(&theirs).unwrap()).unwrap();
    assert!(writer.resume(), "a held rig is no reason to restart");
    let answer = writer.try_flush();
    assert!(
        matches!(answer, Err(SettingsWriteError::NotSaved(_))),
        "{answer:?}"
    );
    let rigs = store::load_or_default(&path).rig_profiles;
    assert_eq!(
        rigs.iter().map(|rig| rig.stone_n).collect::<Vec<_>>(),
        [1.5]
    );
}

#[test]
fn a_session_that_began_paused_stays_paused_when_the_file_is_repaired() {
    let (_folder, path) = folder_with(PAUSED);
    let writer = loaded(&path);
    let repaired = b"[settings]\nexposure = 2.5\n";
    std::fs::write(&path, repaired).unwrap();
    writer.update(|file| file.settings.max_bounces = 42);
    assert!(!writer.resume());
    assert_eq!(std::fs::read(&path).unwrap(), repaired);
}

/// A rewrite of the settings on their way to disk that panics the first time.
fn panicking_once() -> DiskOverride {
    let first = AtomicBool::new(true);
    Arc::new(move |_: &mut SettingsFile| {
        assert!(!first.swap(false, Ordering::Relaxed), "wanted");
    })
}

#[test]
fn a_panic_in_a_foreign_closure_does_not_stop_saving() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    let writer = SettingsPersister::spawn(path.clone(), SettingsFile::default());
    writer.set_disk_override(Some(panicking_once()));
    writer.update(|file| file.settings.exposure = 2.5);
    let answer = writer.try_flush();
    assert!(
        matches!(&answer, Err(SettingsWriteError::Io(error))
            if error.to_string().contains("wanted")),
        "{answer:?}"
    );
    writer.try_flush().unwrap();
    assert_eq!(store::load_or_default(&path).settings.exposure, 2.5);

    writer.commit_remote(0, Some(endpoint("new")), |_| panic!("wanted"));
    writer.update(|file| file.settings.max_bounces = 42);
    writer.try_flush().unwrap();
    assert_eq!(store::load_or_default(&path).settings.max_bounces, 42);
    assert_eq!(writer.remote_revision(), 1);

    // Two windows with a rig of one name each, so that there is news to tell.
    let (_folder, path) = folder_with(GOOD);
    let first = loaded(&path);
    let second = loaded(&path);
    first.update(|file| file.rig_profiles.push(rig(1.5)));
    first.try_flush().unwrap();
    second.set_news_handler(|_| panic!("wanted"));
    second.update(|file| {
        file.rig_profiles.push(rig(1.76));
        file.settings.max_bounces = 20;
    });
    let answer = second.try_flush();
    assert!(
        matches!(answer, Err(SettingsWriteError::NotSaved(_))),
        "{answer:?}"
    );
    assert_eq!(store::load_or_default(&path).settings.max_bounces, 20);
}

#[test]
fn a_panic_during_a_coordinator_save_or_a_recovery_is_answered() {
    let folder = tempfile::tempdir().unwrap();
    let writer = SettingsPersister::spawn(
        folder.path().join("settings.toml"),
        SettingsFile::default(),
    );
    writer.set_disk_override(Some(panicking_once()));
    let (send, receive) = mpsc::channel();
    for attempt in 0..2 {
        let send = send.clone();
        writer.commit_remote(0, Some(endpoint("new")), move |answer| {
            send.send(answer).unwrap();
        });
        let answer = receive.recv_timeout(FLUSH_WAIT).unwrap();
        if attempt == 0 {
            assert!(
                matches!(answer, Err(SettingsWriteError::Io(_))),
                "{answer:?}"
            );
        } else {
            assert!(matches!(answer, Ok(1)), "{answer:?}");
        }
    }

    let (folder, path) = folder_with(PAUSED);
    let writer = loaded(&path);
    writer.set_disk_override(Some(panicking_once()));
    let export = folder.path().join("original.toml");
    let first = recovery_answer(&writer, RecoveryBackup::Export(export.clone()));
    assert!(
        matches!(first, Err(SettingsRecoveryError::Backup(_))),
        "{first:?}"
    );
    let second = try_backup(&writer, RecoveryBackup::Export(export.clone())).unwrap();
    assert_eq!(second, export);
}

/// A mailbox whose news arrive on the returned channel.
fn heard_mailbox() -> (Arc<Mailbox>, mpsc::Receiver<SaveNews>) {
    let mailbox = Arc::new(Mailbox::new(SettingsFile::default()));
    let (send, receive) = mpsc::channel();
    *mailbox.on_news.lock().unwrap() = Some(Arc::new(move |news| {
        let _ = send.send(news);
    }));
    (mailbox, receive)
}

#[test]
fn the_end_of_the_writer_is_told_unless_the_program_closes() {
    let (mailbox, news) = heard_mailbox();
    drop(WorkerLifetime(Arc::clone(&mailbox)));
    assert_eq!(told(&news), [SaveNews::Stopped]);
    assert!(!mailbox.lock().alive);

    let (mailbox, news) = heard_mailbox();
    mailbox.close();
    drop(WorkerLifetime(Arc::clone(&mailbox)));
    assert_eq!(told(&news), []);
    assert!(!mailbox.lock().alive);

    let mailbox = Arc::new(Mailbox::new(SettingsFile::default()));
    drop(WorkerLifetime(Arc::clone(&mailbox)));
    assert!(!mailbox.lock().alive);

    let mailbox = Arc::new(Mailbox::new(SettingsFile::default()));
    *mailbox.on_news.lock().unwrap() = Some(Arc::new(|_| panic!("wanted")));
    drop(WorkerLifetime(Arc::clone(&mailbox)));
    assert!(!mailbox.lock().alive);
}

#[test]
fn a_refused_settings_writer_is_an_error_of_the_start() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    let fault = refuse_next_thread("settings-writer");
    assert!(SettingsPersister::load(path.clone()).is_err());
    assert!(fault.reached());
    assert!(SettingsPersister::load(path).is_ok());
}

#[test]
fn a_backup_may_be_named_like_an_ordinary_file() {
    #[derive(Clone, Copy)]
    enum Expected {
        Copied,
        Refused,
        NoFolder,
    }
    for (name, expected) in [
        ("settings.toml.tmp", Expected::Copied),
        ("backup.toml", Expected::Copied),
        ("settings.toml", Expected::Refused),
        ("SETTINGS.TOML", Expected::Refused),
        ("settings.toml.lock", Expected::Refused),
        ("other/settings.toml", Expected::Copied),
        ("missing/backup.toml", Expected::NoFolder),
    ] {
        let (folder, path) = folder_with(PAUSED);
        std::fs::create_dir(folder.path().join("other")).unwrap();
        let writer = loaded(&path);
        let target = folder.path().join(name);
        let result = try_backup(&writer, RecoveryBackup::Export(target.clone()));
        match expected {
            Expected::Copied => {
                assert_eq!(result.unwrap(), target, "{name}");
                assert_eq!(std::fs::read(&target).unwrap(), PAUSED, "{name}");
            }
            Expected::Refused => {
                let error = result.unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{name}");
                assert!(
                    error.to_string().contains("Choose a separate backup file"),
                    "{name}: {error}"
                );
                assert_eq!(std::fs::read(&path).unwrap(), PAUSED, "{name}");
            }
            Expected::NoFolder => {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound, "{name}");
                assert!(!folder.path().join("missing").exists(), "{name}");
            }
        }
    }
}
