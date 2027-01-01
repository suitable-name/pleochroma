use super::*;

#[test]
fn a_taken_name_is_not_replaced_unasked() {
    let mut file = SettingsFile::default();
    let preset = LightingPreset {
        exposure: 0.85,
        ..user_preset("Evening Glow")
    };
    assert_eq!(
        file.save_user_preset(preset.clone(), Existing::Ask),
        Ok(SaveDone::Added)
    );
    let key = file.presets[8].key();

    let changed = LightingPreset {
        exposure: 1.1,
        ..preset
    };
    assert_eq!(
        file.save_user_preset(changed.clone(), Existing::Ask),
        Err(SaveRefused::NameTaken)
    );
    let padded = LightingPreset {
        name: "  Evening Glow ".to_owned(),
        ..changed
    };
    assert_eq!(
        file.save_user_preset(padded, Existing::Ask),
        Err(SaveRefused::NameTaken)
    );

    assert_eq!(file.presets.len(), 9);
    assert_eq!(file.presets[8].exposure.to_bits(), 0.85_f32.to_bits());
    assert_eq!(file.presets[8].key(), key);
}

#[test]
fn a_replaced_lighting_keeps_its_key_and_its_export_mark() {
    let mut file = SettingsFile::default();
    for name in ["Evening Glow", "Second"] {
        assert_eq!(
            file.save_user_preset(user_preset(name), Existing::Ask),
            Ok(SaveDone::Added)
        );
    }
    let key = file.presets[8].key();
    file.set_preset_export_usable_by_id(&key, true)
        .expect("the mark is set");

    let replacement = LightingPreset {
        exposure: 1.1,
        backdrop: Backdrop::Black,
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        flags: PresetFlags::USER,
        ..user_preset("Evening Glow")
    };
    assert_eq!(
        file.save_user_preset(replacement, Existing::Replace),
        Ok(SaveDone::Replaced)
    );

    assert_eq!(file.presets.len(), 10);
    assert_eq!(file.presets[8].name, "Evening Glow");
    assert_eq!(file.presets[9].name, "Second");
    let stored = &file.presets[8];
    assert_eq!(stored.key(), key);
    assert!(stored.flags.export_usable);
    assert_eq!(stored.exposure.to_bits(), 1.1_f32.to_bits());
    assert_eq!(stored.backdrop, Backdrop::Black);
    assert_eq!(stored.camera_yaw, Some(0.6));
    assert_eq!(
        file.presets
            .iter()
            .filter(|preset| preset.name == "Evening Glow")
            .count(),
        1
    );
}

#[test]
fn a_free_name_is_added_whatever_the_answer_was() {
    for existing in [Existing::Ask, Existing::Replace] {
        let mut file = SettingsFile::default();
        assert_eq!(
            file.save_user_preset(user_preset(" Bench "), existing),
            Ok(SaveDone::Added),
            "{existing:?}"
        );
        let last = file.presets.last().expect("a record");
        assert_eq!(last.name, "Bench", "{existing:?}");
        assert!(last.settings_identity.is_some(), "{existing:?}");

        for name in ["", "   "] {
            let mut file = SettingsFile::default();
            assert_eq!(
                file.save_user_preset(user_preset(name), existing),
                Err(SaveRefused::Invalid("Type a name first.".into())),
                "{name:?} {existing:?}"
            );
            assert_eq!(file.presets.len(), 8, "{name:?} {existing:?}");
        }

        for name in ["Studio Softbox", " Studio Softbox "] {
            let mut file = SettingsFile::default();
            assert_eq!(
                file.save_user_preset(user_preset(name), existing),
                Err(SaveRefused::Invalid(
                    "'Studio Softbox' is a built-in lighting. Choose another name.".into()
                )),
                "{name:?} {existing:?}"
            );
            let shipped = file.find_preset("Studio Softbox").expect("it stays");
            assert_eq!(shipped.light_pitch_deg.to_bits(), 54.0_f32.to_bits());
        }
    }
}

#[test]
fn a_lighting_is_found_by_its_trimmed_name() {
    let mut file = SettingsFile::default();
    file.save_user_preset(user_preset("Bench"), Existing::Ask)
        .expect("saved");
    let found = |file: &SettingsFile, name: &str| file.preset_named(name).map(LightingPreset::key);
    let key = file.presets[8].key();

    assert_eq!(found(&file, "Bench"), Some(key.clone()));
    assert_eq!(found(&file, " Bench "), Some(key));
    assert_eq!(found(&file, "bench"), None);
    assert_eq!(found(&file, ""), None);

    file.presets[8].name = " Bench ".to_owned();
    assert_eq!(found(&file, "Bench"), Some(file.presets[8].key()));
}

#[test]
fn each_action_hits_the_lighting_it_was_pressed_on() {
    let made = |name: &str, exposure: f32, id: Option<&str>| LightingPreset {
        exposure,
        settings_identity: id.map(str::to_owned),
        ..user_preset(name)
    };
    let cases = [
        vec![made("Bench", 1.25, None), made("Bench", 2.5, None)],
        vec![
            made("Bench", 1.25, Some("preset:x")),
            made("Bench B", 2.5, Some("preset:x")),
        ],
        vec![made("Grading tray", 2.5, None)],
    ];
    for records in cases {
        let pair = records.len() == 2;
        let mut written = SettingsFile::default();
        written.presets.extend(records);
        let folder = tempfile::tempdir().expect("settings directory");
        let path = folder.path().join("settings.toml");
        let text = toml::to_string_pretty(&written).expect("serialize");
        std::fs::write(&path, text).expect("write");
        let mut file = crate::settings::store::load_with_outcome(&path).0;

        // The record that no action is aimed at.
        let other = |file: &SettingsFile| {
            if pair {
                file.presets
                    .iter()
                    .find(|p| !p.flags.built_in && p.exposure.to_bits() == 1.25_f32.to_bits())
                    .cloned()
            } else {
                file.find_preset("Grading tray").cloned()
            }
        };
        let before = other(&file);
        assert!(before.is_some());
        let key = file
            .presets
            .iter()
            .find(|p| !p.flags.built_in && p.exposure.to_bits() == 2.5_f32.to_bits())
            .map(LightingPreset::key)
            .expect("the second record");

        assert_eq!(file.set_preset_export_usable_by_id(&key, true), Ok(()));
        assert_eq!(other(&file), before);
        assert_eq!(file.rename_preset_by_id(&key, "Mine"), Ok(()));
        assert_eq!(other(&file), before);
        assert_eq!(file.delete_preset_by_id(&key), Ok(()));
        assert_eq!(other(&file), before);
        assert!(file.find_preset("Mine").is_none());
    }
}

#[test]
fn a_name_is_looked_up_without_its_blanks() {
    let mut file = SettingsFile::default();
    file.save_user_preset(user_preset("Bench"), Existing::Ask)
        .expect("saved");
    assert_eq!(file.position_of_name("Bench"), Some(8));
    assert_eq!(file.position_of_name("Studio Softbox"), Some(0));
    assert_eq!(file.position_of_name("Nobody"), None);
    file.presets[8].name = " Bench ".to_owned();
    assert_eq!(file.position_of_name("Bench"), Some(8));
}

#[test]
fn a_shipped_lighting_is_neither_renamed_nor_deleted() {
    let mut file = SettingsFile::default();
    let key = file.key_of("Studio Softbox");
    for refused in [
        file.rename_preset_by_id(&key, "Mine"),
        file.delete_preset_by_id(&key),
    ] {
        let sentence = refused.expect_err("a shipped lighting");
        assert!(sentence.contains("built-in"), "{sentence}");
    }
    for usable in [true, false] {
        assert_eq!(file.set_preset_export_usable_by_id(&key, usable), Ok(()));
        let shipped = file.find_preset("Studio Softbox").expect("it stays");
        assert_eq!(shipped.flags.export_usable, usable);
    }

    file.save_user_preset(user_preset("Temp"), Existing::Ask)
        .expect("saved");
    let key = file.key_of("Temp");
    assert_eq!(file.rename_preset_by_id(&key, "Final"), Ok(()));
    assert_eq!(file.delete_preset_by_id(&key), Ok(()));
    assert!(file.find_preset("Temp").is_none());
    assert!(file.find_preset("Final").is_none());
}

#[test]
fn a_rename_refuses_an_empty_and_a_taken_name() {
    let mut file = SettingsFile::default();
    for name in ["Bench", "Second"] {
        file.save_user_preset(user_preset(name), Existing::Ask)
            .expect("saved");
    }
    let key = file.key_of("Bench");
    let identity = file.presets[8].settings_identity.clone();
    for name in ["", "  ", "Second", " Second ", "Studio Softbox"] {
        assert!(file.rename_preset_by_id(&key, name).is_err(), "{name:?}");
        assert_eq!(file.presets[8].name, "Bench", "{name:?}");
    }
    assert_eq!(file.rename_preset_by_id(&key, " Bench "), Ok(()));
    assert_eq!(file.presets[8].name, "Bench");
    assert_eq!(file.presets[8].settings_identity, identity);
    assert_eq!(file.rename_preset_by_id(&key, "New"), Ok(()));
    assert_eq!(file.presets[8].name, "New");
    assert_eq!(file.presets[8].key(), key);
}

#[test]
fn an_unknown_key_changes_nothing() {
    let mut file = SettingsFile::default();
    let before = file.clone();
    let gone = Err("That saved lighting no longer exists.".to_owned());
    assert_eq!(file.rename_preset_by_id("preset:none", "Mine"), gone);
    assert_eq!(file.set_preset_export_usable_by_id("preset:none", true), gone);
    assert_eq!(file.delete_preset_by_id("preset:none"), gone);
    assert_eq!(file, before);
    assert!(file.preset_by_id("preset:none").is_none());
}

#[test]
fn the_test_lighting_is_a_users_and_has_no_pose() {
    let preset = user_preset("X");
    assert_eq!(preset.name, "X");
    assert_eq!(preset.flags, PresetFlags::USER);
    assert_eq!(preset.settings_identity, None);
    assert!(preset.values().camera_pose().is_none());
    assert_eq!(preset.values(), LightingValues::default());
    assert_eq!(
        SettingsFile::default().save_user_preset(preset, Existing::Ask),
        Ok(SaveDone::Added)
    );
}
