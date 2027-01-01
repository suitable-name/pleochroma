//! Two windows of the program that save into one settings file.

use super::*;
use crate::settings::model::{Existing, LightingPreset};
use pleochroma_cut_core::rough_plan::locate::{Projection, RigProfile, ViewPose};

/// Two windows that loaded the same file; `news` is what the second one was told.
struct Windows {
    _folder: tempfile::TempDir,
    path: PathBuf,
    first: SettingsPersister,
    second: SettingsPersister,
    news: mpsc::Receiver<SaveNews>,
}

impl Windows {
    fn told(&self) -> Vec<SaveNews> {
        self.news.try_iter().collect()
    }
}

fn two_windows(initial: &SettingsFile) -> Windows {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    store::save(&path, initial).unwrap();
    let (first, _) = SettingsPersister::load(path.clone()).unwrap();
    let (second, _) = SettingsPersister::load(path.clone()).unwrap();
    let (send, news) = mpsc::channel();
    second.set_news_handler(move |told| {
        let _ = send.send(told);
    });
    Windows {
        _folder: folder,
        path,
        first,
        second,
        news,
    }
}

fn rig_views() -> Vec<ViewPose> {
    RigProfile::side_layout(
        150.0,
        30.0,
        Projection::Pinhole { focal_px: 4000.0 },
        [4000, 3000],
    )
}

fn with_bench() -> SettingsFile {
    let mut file = SettingsFile::default();
    let mut preset = file.presets[0].clone();
    preset.name = "Bench".into();
    preset.flags.built_in = false;
    file.save_user_preset(preset, Existing::Ask).unwrap();
    file
}

fn bench(file: &mut SettingsFile) -> &mut LightingPreset {
    file.presets
        .iter_mut()
        .find(|preset| preset.name == "Bench")
        .expect("the Bench lighting")
}

#[test]
fn the_later_window_wins_a_key_and_saves_everything_else() {
    let windows = two_windows(&SettingsFile::default());
    windows.first.update(|file| {
        file.settings.exposure = 2.5;
        file.settings.set_ui_scale_percent(125);
    });
    windows.first.try_flush().unwrap();
    windows.second.update(|file| {
        file.settings.exposure = 3.5;
        file.settings.max_bounces = 42;
    });
    windows.second.try_flush().unwrap();
    let saved = store::load_or_default(&windows.path).settings;
    assert_eq!(saved.exposure, 3.5);
    assert_eq!(saved.max_bounces, 42);
    assert_eq!(saved.ui_scale_percent, 125);

    windows.second.update(|file| file.settings.max_bounces = 20);
    windows.second.try_flush().unwrap();
    let saved = store::load_or_default(&windows.path).settings;
    assert_eq!(saved.max_bounces, 20);
    assert_eq!(saved.exposure, 3.5);
    assert_eq!(saved.ui_scale_percent, 125);
    assert_eq!(windows.told(), []);
}

#[test]
fn both_windows_can_orbit_and_open_files_for_the_whole_session() {
    let windows = two_windows(&SettingsFile::default());
    for n in 0..3_u8 {
        let step = f32::from(n) / 8.0;
        for (window, yaw, pitch, name) in [
            (&windows.first, 0.25, 0.5, "first"),
            (&windows.second, -0.25, -0.5, "second"),
        ] {
            window.update(|file| {
                file.settings.camera_yaw = yaw + step;
                file.settings.camera_pitch = pitch + step;
                file.settings
                    .record_recent_native_file(format!("{name}-{n}.psdd"));
            });
            window.try_flush().unwrap();
        }
    }
    let saved = store::load_or_default(&windows.path).settings;
    assert_eq!(saved.camera_yaw, 0.0);
    assert_eq!(saved.camera_pitch, -0.25);
    assert_eq!(
        saved.recent_native_files,
        [
            "second-2.psdd",
            "first-2.psdd",
            "second-1.psdd",
            "first-1.psdd",
            "second-0.psdd",
            "first-0.psdd",
        ]
    );
}

const HELD_SENTENCE: &str = "The camera rig \"Rig 1\" is not saved: another window of \
     Pleochroma Cut has stored another one under this name. Give yours another name.";

/// Both windows make a rig "Rig 1"; the second one is flushed once.
fn two_rigs_of_one_name() -> Windows {
    let windows = two_windows(&SettingsFile::default());
    windows.first.update(|file| {
        file.rig_profiles
            .push(RigProfile::new("Rig 1", rig_views(), 1.5));
    });
    windows.first.try_flush().unwrap();
    windows.second.update(|file| {
        file.rig_profiles
            .push(RigProfile::new("Rig 1", rig_views(), 1.76));
        file.settings.max_bounces = 42;
    });
    let answer = windows.second.try_flush();
    assert!(
        matches!(&answer, Err(SettingsWriteError::NotSaved(list)) if *list == [HELD_SENTENCE]),
        "{answer:?}"
    );
    windows
}

fn rigs_on_disk(path: &Path) -> Vec<(String, f64)> {
    store::load_or_default(path)
        .rig_profiles
        .into_iter()
        .map(|rig| (rig.name, rig.stone_n))
        .collect()
}

#[test]
fn two_rigs_of_one_name_are_both_kept_until_one_is_renamed() {
    let windows = two_rigs_of_one_name();
    let again = windows.second.try_flush();
    assert!(
        matches!(&again, Err(SettingsWriteError::NotSaved(list)) if *list == [HELD_SENTENCE]),
        "{again:?}"
    );
    assert_eq!(
        windows.told(),
        [SaveNews::NotAsAsked(HELD_SENTENCE.to_owned())]
    );
    assert_eq!(rigs_on_disk(&windows.path), [("Rig 1".to_owned(), 1.5)]);
    assert_eq!(
        store::load_or_default(&windows.path).settings.max_bounces,
        42
    );

    windows
        .second
        .update(|file| file.rig_profiles[0].name = "Macro".into());
    windows.second.try_flush().unwrap();
    assert_eq!(
        rigs_on_disk(&windows.path),
        [("Rig 1".to_owned(), 1.5), ("Macro".to_owned(), 1.76)]
    );
    assert_eq!(windows.told(), []);
}

#[test]
fn a_held_rig_that_is_taken_away_is_forgotten_and_told_again_when_it_comes_back() {
    let windows = two_rigs_of_one_name();
    windows.second.update(|file| file.rig_profiles.clear());
    windows.second.try_flush().unwrap();
    assert_eq!(rigs_on_disk(&windows.path), [("Rig 1".to_owned(), 1.5)]);

    windows.second.update(|file| {
        file.rig_profiles
            .push(RigProfile::new("Rig 1", rig_views(), 1.76));
    });
    let answer = windows.second.try_flush();
    assert!(
        matches!(answer, Err(SettingsWriteError::NotSaved(_))),
        "{answer:?}"
    );
    let told = SaveNews::NotAsAsked(HELD_SENTENCE.to_owned());
    assert_eq!(windows.told(), [told.clone(), told]);
}

#[test]
fn a_lighting_deleted_here_and_changed_there_is_told_once() {
    let windows = two_windows(&with_bench());
    windows.first.update(|file| bench(file).exposure = 2.5);
    windows.first.try_flush().unwrap();
    windows.second.update(|file| {
        let key = file.key_of("Bench");
        file.delete_preset_by_id(&key).unwrap();
    });
    windows.second.try_flush().unwrap();
    windows.second.update(|file| file.settings.max_bounces = 42);
    windows.second.try_flush().unwrap();
    assert_eq!(
        windows.told(),
        [SaveNews::NotAsAsked(
            "The saved lighting \"Bench\" was not deleted: another window of Pleochroma Cut \
             has changed it. It is back at the next start."
                .to_owned()
        )]
    );
    let saved = store::load_or_default(&windows.path);
    assert_eq!(saved.find_preset("Bench").unwrap().exposure, 2.5);
    assert_eq!(saved.settings.max_bounces, 42);
}

#[test]
fn a_lighting_changed_in_both_windows_is_the_look_of_the_later_one() {
    let windows = two_windows(&with_bench());
    windows.first.update(|file| {
        bench(file).exposure = 2.5;
        bench(file).light_yaw_deg = 90.0;
        let key = file.key_of("Bench");
        file.set_preset_export_usable_by_id(&key, true).unwrap();
    });
    windows.first.try_flush().unwrap();
    windows.second.update(|file| {
        bench(file).exposure = 3.5;
        bench(file).lighting_rig = "ISO hemisphere".into();
    });
    windows.second.try_flush().unwrap();
    let saved = store::load_or_default(&windows.path);
    let saved = saved.find_preset("Bench").unwrap();
    assert_eq!(saved.exposure, 3.5);
    assert_eq!(saved.lighting_rig, "ISO hemisphere");
    assert_eq!(saved.light_yaw_deg, 48.0);
    assert!(saved.flags.export_usable);
}
