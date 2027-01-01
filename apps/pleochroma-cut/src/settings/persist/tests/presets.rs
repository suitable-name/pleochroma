//! Saved lightings that are renamed on both sides.

use super::*;

#[test]
fn a_unique_preset_rename_preserves_unknown_record_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(
        &path,
        toml::to_string_pretty(&preset_document(false)).unwrap(),
    )
    .unwrap();
    let (writer, _) = SettingsPersister::load(path.clone()).unwrap();
    writer.update(|file| {
        let key = file.key_of("Bench");
        file.rename_preset_by_id(&key, "New Bench").unwrap();
    });
    writer.try_flush().unwrap();

    let document: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let presets = document["presets"].as_array().unwrap();
    let renamed = presets
        .iter()
        .find(|preset| preset["name"].as_str() == Some("New Bench"))
        .unwrap();
    assert_eq!(renamed["future"].as_integer(), Some(99));
    assert!(
        !presets
            .iter()
            .any(|preset| preset["name"].as_str() == Some("Bench"))
    );
}

#[test]
fn identical_and_disjoint_renames_merge_without_replaying_old_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut initial = SettingsFile::default();
    let mut preset = initial.presets[0].clone();
    preset.name = "Bench".into();
    preset.flags.built_in = false;
    initial
        .save_user_preset(preset.clone(), Existing::Ask)
        .unwrap();
    preset.name = "Table".into();
    preset.exposure = 1.5;
    initial.save_user_preset(preset, Existing::Ask).unwrap();
    store::save(&path, &initial).unwrap();
    let (first, _) = SettingsPersister::load(path.clone()).unwrap();
    let (second, _) = SettingsPersister::load(path.clone()).unwrap();
    let (third, _) = SettingsPersister::load(path.clone()).unwrap();
    let rename_bench = |file: &mut SettingsFile| {
        let key = file.key_of("Bench");
        file.rename_preset_by_id(&key, "First").unwrap();
    };
    first.update(rename_bench);
    first.try_flush().unwrap();
    let written = std::fs::read(&path).unwrap();

    second.update(rename_bench);
    second.try_flush().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), written);

    third.update(|file| {
        let key = file.key_of("Table");
        file.rename_preset_by_id(&key, "Third").unwrap();
    });
    third.try_flush().unwrap();
    let saved = store::load_or_default(&path);
    assert!(saved.find_preset("First").is_some());
    assert!(saved.find_preset("Third").is_some());
    assert!(saved.find_preset("Bench").is_none());
    assert!(saved.find_preset("Table").is_none());
}

#[test]
fn legacy_rename_and_edit_keep_identity_and_external_fields_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut document = preset_document(false);
    let presets = document["presets"].as_array_mut().unwrap();
    let mut twin = presets[0].clone();
    twin["name"] = toml::Value::String("Twin".into());
    twin["future"] = toml::Value::Integer(100);
    presets.push(twin);
    std::fs::write(&path, toml::to_string_pretty(&document).unwrap()).unwrap();

    let (writer, _) = SettingsPersister::load(path.clone()).unwrap();
    let (other, _) = SettingsPersister::load(path.clone()).unwrap();
    other.update(|file| {
        let bench = file.key_of("Bench");
        file.set_preset_export_usable_by_id(&bench, true).unwrap();
        let twin = file.key_of("Twin");
        file.rename_preset_by_id(&twin, "Other Twin").unwrap();
    });
    other.try_flush().unwrap();
    writer.update(|file| {
        let key = file.key_of("Bench");
        file.rename_preset_by_id(&key, "New Bench").unwrap();
        let mut preset = file.find_preset("New Bench").unwrap().clone();
        preset.exposure = 2.5;
        file.save_user_preset(preset, Existing::Replace).unwrap();
    });
    writer.try_flush().unwrap();
    drop(writer);

    let (reopened, _) = SettingsPersister::load(path.clone()).unwrap();
    reopened.update(|file| {
        let key = file.key_of("New Bench");
        file.rename_preset_by_id(&key, "Final Bench").unwrap();
    });
    reopened.try_flush().unwrap();
    let document: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let presets = document["presets"].as_array().unwrap();
    let bench = presets
        .iter()
        .find(|preset| preset["name"].as_str() == Some("Final Bench"))
        .unwrap();
    let twin = presets
        .iter()
        .find(|preset| preset["name"].as_str() == Some("Other Twin"))
        .unwrap();
    assert_eq!(bench["pleochroma_preset_id"].as_str(), Some("legacy:Bench"));
    assert_eq!(bench["future"].as_integer(), Some(99));
    assert_eq!(bench["exposure"].as_float(), Some(2.5));
    assert_eq!(bench["export_usable"].as_bool(), Some(true));
    assert_eq!(twin["pleochroma_preset_id"].as_str(), Some("legacy:Twin"));
    assert_eq!(twin["future"].as_integer(), Some(100));
}
