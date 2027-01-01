//! Two writers that change the same saved lighting.

use super::tests::preset_document;
use super::*;
use crate::settings::model::Existing;

/// Two writers that loaded the file holding the one user lighting of `preset_document`. The
/// folder comes first, so that it is dropped after the writers.
fn two_writers() -> (tempfile::TempDir, PathBuf, SettingsPersister, SettingsPersister) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let text = toml::to_string_pretty(&preset_document(false)).unwrap();
    std::fs::write(&path, text).unwrap();
    let (first, _) = SettingsPersister::load(path.clone()).unwrap();
    let (second, _) = SettingsPersister::load(path.clone()).unwrap();
    (dir, path, first, second)
}

fn set_exposure(file: &mut SettingsFile, name: &str, exposure: f32) {
    let mut preset = file.find_preset(name).unwrap().clone();
    preset.exposure = exposure;
    file.save_user_preset(preset, Existing::Replace).unwrap();
}

#[test]
fn the_later_edit_of_one_saved_lighting_wins() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut initial = SettingsFile::default();
    let mut preset = initial.presets[0].clone();
    preset.name = "Bench".into();
    preset.flags.built_in = false;
    initial.save_user_preset(preset, Existing::Ask).unwrap();
    store::save(&path, &initial).unwrap();
    let (first, _) = SettingsPersister::load(path.clone()).unwrap();
    let (second, _) = SettingsPersister::load(path.clone()).unwrap();
    first.update(|file| set_exposure(file, "Bench", 2.5));
    first.try_flush().unwrap();
    second.update(|file| set_exposure(file, "Bench", 3.5));
    second.try_flush().unwrap();
    let saved = store::load_or_default(&path);
    assert_eq!(saved.find_preset("Bench").unwrap().exposure, 3.5);
}

#[test]
fn the_later_name_of_one_saved_lighting_wins() {
    let (_dir, path, first, second) = two_writers();
    first.update(|file| {
        let key = file.key_of("Bench");
        file.rename_preset_by_id(&key, "First").unwrap();
    });
    first.try_flush().unwrap();
    second.update(|file| {
        let key = file.key_of("Bench");
        file.rename_preset_by_id(&key, "Second").unwrap();
    });
    second.try_flush().unwrap();
    let saved = store::load_or_default(&path);
    assert!(saved.find_preset("Second").is_some());
    assert!(saved.find_preset("First").is_none());
    assert!(saved.find_preset("Bench").is_none());
}

#[test]
fn an_edited_lighting_survives_a_deletion_in_the_other_window() {
    for rename_first in [true, false] {
        let (_dir, path, first, second) = two_writers();
        let rename = |file: &mut SettingsFile| {
            let key = file.key_of("Bench");
            file.rename_preset_by_id(&key, "Renamed").unwrap();
        };
        let delete = |file: &mut SettingsFile| {
            let key = file.key_of("Bench");
            file.delete_preset_by_id(&key).unwrap();
        };
        if rename_first {
            first.update(rename);
        } else {
            first.update(delete);
        }
        first.try_flush().unwrap();
        if rename_first {
            second.update(delete);
        } else {
            second.update(rename);
        }
        second.try_flush().unwrap();
        let saved = store::load_or_default(&path);
        assert!(saved.find_preset("Renamed").is_some(), "{rename_first}");
    }
}

#[test]
fn a_competing_rename_or_deletion_keeps_the_edited_lighting() {
    for competing_rename in [true, false] {
        let (_dir, path, first, second) = two_writers();
        first.update(|file| {
            let key = file.key_of("Bench");
            file.rename_preset_by_id(&key, "First").unwrap();
            set_exposure(file, "First", 2.5);
        });
        first.try_flush().unwrap();
        second.update(|file| {
            let key = file.key_of("Bench");
            if competing_rename {
                file.rename_preset_by_id(&key, "Second").unwrap();
                file.set_preset_export_usable_by_id(&key, true).unwrap();
            } else {
                file.delete_preset_by_id(&key).unwrap();
            }
        });
        second.try_flush().unwrap();
        let saved = store::load_or_default(&path);
        let kept: Vec<_> = saved
            .presets
            .iter()
            .filter(|preset| !preset.flags.built_in)
            .collect();
        assert_eq!(kept.len(), 1, "{competing_rename}");
        assert_eq!(kept[0].exposure, 2.5);
        if competing_rename {
            assert_eq!(kept[0].name, "Second");
            assert!(kept[0].flags.export_usable);
        } else {
            assert_eq!(kept[0].name, "First");
        }
    }
}
