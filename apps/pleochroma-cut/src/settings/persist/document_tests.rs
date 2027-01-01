//! What a save leaves in the settings file.

use super::*;
use crate::settings::model::{Backdrop, LightingPreset, built_in_presets};
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use toml::{Table, Value};

fn settings_path() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("settings directory");
    let path = folder.path().join("settings.toml");
    (folder, path)
}

fn document(path: &Path) -> Table {
    toml::from_str(&std::fs::read_to_string(path).expect("the file")).expect("a table")
}

fn list<'a>(table: &'a Table, key: &str) -> &'a [Value] {
    table
        .get(key)
        .and_then(Value::as_array)
        .expect("the list")
}

/// The records of `key` that no shipped lighting holds.
fn user_records(table: &Table) -> Vec<&Value> {
    list(table, "presets")
        .iter()
        .filter(|record| record.get("built_in").and_then(Value::as_bool) != Some(true))
        .collect()
}

fn write_rigs(path: &Path, rigs: Vec<RigProfile>, odd: Option<usize>) {
    let file = SettingsFile {
        rig_profiles: rigs,
        ..SettingsFile::default()
    };
    let mut value = Value::try_from(&file).expect("serialize");
    if let Some(index) = odd {
        value["rig_profiles"][index]
            .as_table_mut()
            .expect("a rig")
            .insert("stone_n".to_owned(), Value::String("x".to_owned()));
    }
    std::fs::write(path, toml::to_string_pretty(&value).expect("text")).expect("write");
}

#[test]
fn the_writer_accepts_the_corrections_in_its_turn() {
    let (_folder, path) = settings_path();
    std::fs::write(&path, "[settings]\nexposure = 99.0\n").unwrap();
    let (settings, _) = SettingsPersister::load(path.clone()).unwrap();
    settings.update(|file| file.settings.max_bounces = 42);
    let before = settings.snapshot();
    let (sender, receiver) = std::sync::mpsc::channel();

    settings.accept_corrections(move |answer| sender.send(answer).unwrap());
    let answer = receiver.recv().unwrap();
    assert!(answer.is_ok(), "{answer:?}");
    assert!(receiver.recv().is_err(), "the reply comes once");
    settings.try_flush().unwrap();

    let stored = document(&path);
    assert_eq!(
        stored["settings"]["exposure"].as_float(),
        Some(f64::from(crate::settings::model::EXPOSURE_RANGE.1))
    );
    assert_eq!(stored["settings"]["max_bounces"].as_integer(), Some(42));
    assert_eq!(settings.snapshot(), before);

    settings.close_without_flushing();
    let (sender, receiver) = std::sync::mpsc::channel();
    settings.accept_corrections(move |answer| sender.send(answer).unwrap());
    let answer = receiver.recv().unwrap();
    assert!(
        matches!(answer, Err(SettingsWriteError::WriterDisconnected)),
        "{answer:?}"
    );
    assert!(receiver.recv().is_err(), "the reply comes once");
}

#[test]
fn a_damaged_rig_is_not_offered_and_stays_in_the_file() {
    let (_folder, path) = settings_path();
    let rigs = vec![
        RigProfile::new("Rig 1", Vec::new(), 1.5),
        RigProfile::new("Rig 2", Vec::new(), 1.5),
    ];
    write_rigs(&path, rigs, Some(1));
    let (persister, _, corrections) =
        SettingsPersister::load_for_session(path.clone()).expect("load");
    let names: Vec<String> = persister
        .snapshot()
        .rig_profiles
        .iter()
        .map(|rig| rig.name.clone())
        .collect();
    assert_eq!(names, ["Rig 1"]);
    assert!(corrections.names().iter().any(|n| n == "rig_profiles[1]"));
    persister.update(|file| {
        file.settings.exposure = 2.5;
        file.rig_profiles
            .push(RigProfile::new("Rig 3", Vec::new(), 1.76));
    });
    persister.try_flush().expect("saved");
    let saved = document(&path);
    let rigs = list(&saved, "rig_profiles");
    assert_eq!(rigs.len(), 3);
    let damaged = rigs
        .iter()
        .find(|rig| rig.get("name").and_then(Value::as_str) == Some("Rig 2"))
        .expect("Rig 2 stays");
    assert_eq!(damaged.get("stone_n").and_then(Value::as_str), Some("x"));
}

#[test]
fn an_unread_value_stays_in_the_file_until_its_setting_changes() {
    let (_folder, path) = settings_path();
    let original = b"[settings]\nexposure = 1.0\nbackdrop = \"Blue\"\n";
    std::fs::write(&path, original).expect("write");
    let (persister, _, corrections) =
        SettingsPersister::load_for_session(path.clone()).expect("load");
    let stored = |path: &Path| {
        let saved = document(path);
        saved["settings"]["backdrop"].as_str().map(str::to_owned)
    };
    persister.update(|file| file.settings.exposure = 2.5);
    persister.try_flush().expect("saved");
    assert_eq!(stored(&path).as_deref(), Some("Blue"));
    assert_eq!(document(&path)["settings"]["exposure"].as_float(), Some(2.5));
    persister.update(|file| file.settings.backdrop = Backdrop::Black);
    persister.try_flush().expect("saved");
    assert_eq!(stored(&path).as_deref(), Some("Black"));
    let copy = corrections.original().expect("a copy of the original");
    assert_eq!(std::fs::read(copy).expect("the copy"), original);
    assert_eq!(corrections.unread(), ["settings.backdrop"]);
}

#[test]
fn a_retired_key_stays_in_the_file_when_another_setting_is_saved() {
    let (_folder, path) = settings_path();
    let original = "[settings]\ntarget_samples = 128\nremote_render_samples = 4096\nexposure = 1.5\n";
    std::fs::write(&path, original).expect("write");
    let (persister, _) = SettingsPersister::load(path.clone()).expect("load");
    persister.update(|file| file.settings.exposure = 2.5);
    persister.try_flush().expect("saved");
    let saved = document(&path);
    let settings = &saved["settings"];
    assert_eq!(settings["remote_render_samples"].as_integer(), Some(4096));
    assert_eq!(settings["target_samples"].as_integer(), Some(128));
    assert_eq!(settings["exposure"].as_float(), Some(2.5));

    let bytes = std::fs::read(&path).expect("the file");
    persister.try_flush().expect("saved");
    assert_eq!(std::fs::read(&path).expect("the file"), bytes);
}

#[test]
fn another_version_running_beside_does_not_stop_saving() {
    let (_folder, path) = settings_path();
    store::save(&path, &SettingsFile::default()).expect("saved");
    let (persister, _) = SettingsPersister::load(path.clone()).expect("load");
    let mut other = document(&path);
    other
        .get_mut("settings")
        .and_then(Value::as_table_mut)
        .expect("the settings")
        .insert(
            "live_compute_target".to_owned(),
            Value::String("Auto".to_owned()),
        );
    std::fs::write(&path, toml::to_string_pretty(&other).expect("text")).expect("write");
    persister.update(|file| file.settings.exposure = 2.5);
    persister.try_flush().expect("saved");
    let saved = document(&path);
    assert_eq!(
        saved["settings"]["live_compute_target"].as_str(),
        Some("Auto")
    );
    assert_eq!(saved["settings"]["exposure"].as_float(), Some(2.5));
}

#[test]
fn a_double_lighting_can_be_removed_and_later_settings_are_saved() {
    let (_folder, path) = settings_path();
    let text = toml::to_string_pretty(&super::tests::preset_document(true)).expect("text");
    std::fs::write(&path, text).expect("write");
    let (persister, _, corrections) =
        SettingsPersister::load_for_session(path.clone()).expect("load");
    let user: Vec<(String, String)> = persister
        .snapshot()
        .presets
        .iter()
        .filter(|preset| !preset.flags.built_in)
        .map(|preset| (preset.name.clone(), preset.key()))
        .collect();
    let names: Vec<&str> = user.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Bench", "Bench (2)"]);
    assert!(corrections.names().iter().any(|n| n == "presets[1].name"));

    persister.update(|file| file.settings.exposure = 2.5);
    persister.try_flush().expect("saved");
    let saved = document(&path);
    let records = user_records(&saved);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].get("future").and_then(Value::as_integer), Some(99));

    let key = user[1].1.clone();
    persister.update(move |file| file.delete_preset_by_id(&key).expect("deleted"));
    persister.try_flush().expect("saved");
    let saved = document(&path);
    let records = user_records(&saved);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].get("name").and_then(Value::as_str), Some("Bench"));
    assert_eq!(records[0].get("future").and_then(Value::as_integer), Some(99));

    persister.update(|file| file.settings.max_bounces = 42);
    persister.try_flush().expect("saved");
    drop(persister);
    let (_again, _, corrections) =
        SettingsPersister::load_for_session(path).expect("load");
    assert_eq!(corrections.names(), [] as [String; 0]);
}

#[test]
fn the_flushed_text_holds_a_change_made_just_before() {
    let (folder, path) = settings_path();
    let persister = SettingsPersister::spawn(path.clone(), SettingsFile::default());
    persister.update(|file| file.settings.exposure = 2.5);
    let text = persister.flushed_text(&path).expect("written and read");
    assert!(text.contains("exposure = 2.5"), "{text}");

    persister.update(|file| file.settings.exposure = 3.5);
    let text = persister.flushed_text(&path).expect("written and read");
    assert!(text.contains("exposure = 3.5"), "{text}");
    assert!(!text.contains("exposure = 2.5"), "{text}");

    let refused = persister.flushed_text(&path.with_file_name("other.toml"));
    assert!(
        refused
            .as_ref()
            .is_err_and(|why| why.starts_with("cannot read ") && why.contains("other.toml")),
        "{refused:?}"
    );

    let blocker = folder.path().join("blocker");
    std::fs::write(&blocker, b"").expect("a regular file");
    let under_file = blocker.join("settings.toml");
    let persister = SettingsPersister::spawn(under_file.clone(), SettingsFile::default());
    persister.update(|file| file.settings.exposure = 2.5);
    let refused = persister.flushed_text(&under_file);
    assert!(
        refused
            .as_ref()
            .is_err_and(|why| why.starts_with("the settings could not be written: ")),
        "{refused:?}"
    );
}

/// The first shipped lighting under another name; it keeps the built-in mark.
fn marked(name: &str) -> LightingPreset {
    let mut preset = built_in_presets().remove(0);
    preset.name = name.to_owned();
    preset
}

/// A settings file that holds `record` as its only saved lighting.
fn lighting_file(record: LightingPreset) -> (tempfile::TempDir, PathBuf) {
    let (folder, path) = settings_path();
    let file = SettingsFile {
        presets: vec![record],
        ..SettingsFile::default()
    };
    std::fs::write(&path, toml::to_string_pretty(&file).expect("text")).expect("write");
    (folder, path)
}

/// The records of the document called `name`.
fn lightings<'a>(table: &'a Table, name: &str) -> Vec<&'a Value> {
    list(table, "presets")
        .iter()
        .filter(|record| record.get("name").and_then(Value::as_str) == Some(name))
        .collect()
}

/// The built-in mark of the one record called `name`.
fn mark(table: &Table, name: &str) -> Option<bool> {
    let records = lightings(table, name);
    assert_eq!(records.len(), 1, "{name}");
    records[0].get("built_in").and_then(Value::as_bool)
}

#[test]
fn the_mark_in_the_file_stays_until_the_record_is_changed() {
    for rename in [true, false] {
        let (_folder, path) = lighting_file(marked("Shop"));
        let (persister, _) = SettingsPersister::load(path.clone()).expect("load");
        persister.update(|file| file.settings.exposure = 2.5);
        persister.try_flush().expect("saved");
        assert_eq!(mark(&document(&path), "Shop"), Some(true));

        if rename {
            let key = persister.snapshot().key_of("Shop");
            persister.update(move |file| {
                file.rename_preset_by_id(&key, "Mine").expect("renamed");
            });
            persister.try_flush().expect("saved");
            let saved = document(&path);
            assert_eq!(mark(&saved, "Mine"), Some(false));
            assert_eq!(lightings(&saved, "Shop"), [] as [&Value; 0]);
        } else {
            let key = persister.snapshot().key_of("Light Tent");
            persister.update(move |file| {
                file.set_preset_export_usable_by_id(&key, true)
                    .expect("marked");
            });
            persister.try_flush().expect("saved");
            let saved = document(&path);
            assert_eq!(mark(&saved, "Light Tent"), Some(true));
            let tent = lightings(&saved, "Light Tent")[0];
            assert_eq!(tent.get("export_usable").and_then(Value::as_bool), Some(true));
            assert_eq!(mark(&saved, "Shop"), Some(true));
        }
    }
}

#[test]
fn a_lighting_that_only_claims_to_be_built_in_can_be_deleted() {
    let mut shop = marked("Shop");
    shop.settings_identity = Some("preset:x".to_owned());
    let (_folder, path) = lighting_file(shop);
    let load = || SettingsPersister::load(path.clone()).expect("load").0;

    let persister = load();
    let key = persister.snapshot().key_of("Shop");
    persister.update(move |file| {
        file.rename_preset_by_id(&key, "Mine").expect("renamed");
    });
    persister.try_flush().expect("saved");
    drop(persister);
    let saved = document(&path);
    let renamed = lightings(&saved, "Mine");
    assert_eq!(renamed.len(), 1);
    assert_eq!(
        renamed[0].get("pleochroma_preset_id").and_then(Value::as_str),
        Some("preset:x")
    );
    assert_eq!(lightings(&saved, "Shop"), [] as [&Value; 0]);

    let persister = load();
    let key = persister.snapshot().key_of("Mine");
    persister.update(move |file| file.delete_preset_by_id(&key).expect("deleted"));
    persister.try_flush().expect("saved");
    drop(persister);
    assert_eq!(user_records(&document(&path)), [] as [&Value; 0]);
    let after = load().snapshot();
    assert_eq!(after.presets.len(), built_in_presets().len());
    assert!(after.presets.iter().all(|preset| preset.flags.built_in));
}

#[test]
fn a_padded_shipped_name_keeps_its_export_mark() {
    let mut padded = marked(" Studio Softbox ");
    padded.flags.export_usable = true;
    padded.exposure = 3.0;
    let (_folder, path) = lighting_file(padded);
    let (persister, _) = SettingsPersister::load(path).expect("load");
    let file = persister.snapshot();
    assert_eq!(file.presets.len(), built_in_presets().len());
    let shipped = file.preset_named("Studio Softbox").expect("shipped");
    assert_eq!(shipped.name, "Studio Softbox");
    assert!(shipped.flags.export_usable);
    assert_eq!(shipped.exposure.to_bits(), 1.0_f32.to_bits());
}

#[test]
fn an_odd_sample_count_stays() {
    let (_folder, path) = settings_path();
    std::fs::write(&path, "[settings]\ntarget_samples = 384\n").expect("write");
    let (persister, _) = SettingsPersister::load(path.clone()).expect("load");
    persister.update(|file| file.settings.exposure = 1.5);
    persister.try_flush().expect("saved");
    assert_eq!(persister.snapshot().settings.target_samples, 384);
    assert_eq!(
        document(&path)["settings"]["target_samples"].as_integer(),
        Some(384)
    );
}

#[test]
fn a_double_rig_does_not_stop_saving() {
    let (_folder, path) = settings_path();
    let rigs = vec![
        RigProfile::new("Rig 1", Vec::new(), 1.5),
        RigProfile::new("Rig 1", Vec::new(), 1.76),
    ];
    write_rigs(&path, rigs, None);
    let (persister, _) = SettingsPersister::load(path.clone()).expect("load");
    persister.update(|file| file.rig_profiles.retain(|rig| rig.name != "Rig 1 (2)"));
    persister.try_flush().expect("saved");
    persister.update(|file| file.settings.max_bounces = 42);
    persister.try_flush().expect("saved");
    let saved = document(&path);
    let rigs = list(&saved, "rig_profiles");
    assert_eq!(rigs.len(), 1);
    assert_eq!(rigs[0].get("name").and_then(Value::as_str), Some("Rig 1"));
    assert_eq!(rigs[0].get("stone_n").and_then(Value::as_float), Some(1.5));
}
