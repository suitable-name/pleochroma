use super::*;
use crate::settings::SettingsPersister;
use crate::settings::model::{UiMode, WorkerSettings, built_in_presets, user_preset};
use pleochroma_cut_core::rough_plan::locate::RigProfile;

/// The copy named by an outcome that preserved a damaged file.
fn preserved(outcome: SettingsLoadOutcome) -> PathBuf {
    match outcome {
        SettingsLoadOutcome::PreservedCorruption { backup } => backup,
        other => panic!("expected a preserved copy, got {other:?}"),
    }
}

fn entries(folder: &Path) -> usize {
    fs::read_dir(folder).expect("list the folder").count()
}

#[test]
fn a_document_of_the_wrong_shape_is_refused_with_the_reason() {
    let refused: [(&[u8], Option<&str>); 5] = [
        (b"presets = false\n", Some("`presets` is not a list")),
        (b"rig_profiles = 1\n", Some("`rig_profiles` is not a list")),
        (b"settings = 5\n", Some("`settings` is not a table")),
        (b"[settings", None),
        (b"\xff\xfe", None),
    ];
    for (bytes, expected) in refused {
        let folder = tempfile::tempdir().expect("settings directory");
        let path = folder.path().join("settings.toml");
        fs::write(&path, bytes).expect("the file");
        let outcome = load_with_outcome(&path).1;
        assert!(!outcome.permits_writes());
        assert_eq!(fs::read(&path).expect("unchanged"), bytes);
        match expected {
            Some(reason) => {
                let reason = reason.to_owned();
                assert_eq!(outcome, SettingsLoadOutcome::Incompatible { reason });
                assert_eq!(entries(folder.path()), 1);
            }
            None => {
                preserved(outcome);
            }
        }
    }
}

#[test]
fn an_empty_settings_file_is_damaged_and_not_a_new_install() {
    for bytes in [&b""[..], b" \n\n", b"\t"] {
        let folder = tempfile::tempdir().expect("settings directory");
        let path = folder.path().join("settings.toml");
        fs::write(&path, bytes).expect("the file");
        let (file, outcome) = load_with_outcome(&path);
        assert!(!outcome.permits_writes(), "{bytes:?}");
        let backup = preserved(outcome);
        assert_eq!(fs::read(&backup).expect("the copy"), bytes);
        assert_eq!(file, defaults_for_existing_install(), "{bytes:?}");
        assert_eq!(fs::read(&path).expect("unchanged"), bytes);
        assert_eq!(preserved(retry_load_outcome(&path, None)), backup);
    }
}

/// The text of a document that holds only the section `key` of `file`.
fn only_section(key: &str, file: &SettingsFile) -> toml::Table {
    let Ok(toml::Value::Table(mut whole)) = toml::Value::try_from(file) else {
        panic!("a settings file is a table");
    };
    let mut document = toml::Table::new();
    document.insert(key.to_owned(), whole.remove(key).expect("the section"));
    document
}

#[test]
fn a_file_with_only_saved_lightings_belongs_to_an_existing_install() {
    let file = SettingsFile {
        presets: vec![user_preset("Bench")],
        rig_profiles: vec![RigProfile::new("Rig 1", Vec::new(), 1.5)],
        ..SettingsFile::default()
    };
    let text = |document: &toml::Table| toml::to_string(document).expect("text");
    let lightings = only_section("presets", &file);
    let rigs = only_section("rig_profiles", &file);
    let mut odd = lightings.clone();
    odd.get_mut("presets")
        .and_then(toml::Value::as_array_mut)
        .and_then(|list| list.first_mut())
        .and_then(toml::Value::as_table_mut)
        .expect("the lighting")
        .insert("exposure".to_owned(), toml::Value::String("x".to_owned()));
    let cases: [(String, bool, &[&str]); 4] = [
        (text(&lightings), true, &[]),
        ("# mine\n".to_owned(), false, &[]),
        (text(&rigs), false, &[]),
        (text(&odd), true, &["presets[0].exposure"]),
    ];
    for (index, (document, has_bench, unread)) in cases.into_iter().enumerate() {
        let folder = tempfile::tempdir().expect("settings directory");
        let path = folder.path().join("settings.toml");
        fs::write(&path, &document).expect("the file");
        let (loaded, outcome, corrections) = load_for_session(&path);
        assert_eq!(outcome, SettingsLoadOutcome::Loaded, "{document}");
        assert_eq!(loaded.settings.ui_mode, UiMode::Advanced, "{document}");
        assert!(loaded.settings.ui_flags.first_run_tour_done, "{document}");
        assert_eq!(loaded.find_preset("Bench").is_some(), has_bench, "{document}");
        assert_eq!(corrections.unread(), unread, "{document}");
        if index == 0 {
            let (persister, _) = SettingsPersister::load(path.clone()).expect("load");
            persister.update(|file| file.settings.exposure = 2.5);
            persister.try_flush().expect("saved");
            let saved = load_with_outcome(&path).0;
            assert_eq!(saved.settings.ui_mode, UiMode::Advanced);
            assert!(saved.settings.ui_flags.first_run_tour_done);
            assert_eq!(saved.settings.exposure.to_bits(), 2.5_f32.to_bits());
        }
    }
}

/// A file with two exposures out of range, a value that does not fit and keys the program
/// does not know.
const OUT_OF_RANGE: &str = "future_key = \"keep\"\n[settings]\nexposure = 99.0\n\
    backdrop = \"Blue\"\nnew_word = 3\n[[presets]]\nname = \"Mine\"\nlight_yaw_deg = 0.0\n\
    light_pitch_deg = 0.5\nexposure = 99.0\nlighting_rig = \"Light Tent\"\n\
    camera_distance = 3.0\n";

fn read_table(path: &Path) -> toml::Table {
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn closing_the_note_stores_the_adjusted_values_and_keeps_unknown_keys() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    std::fs::write(&path, OUT_OF_RANGE).unwrap();

    merge::accept_corrections(&path, true).unwrap();

    let limit = f64::from(crate::settings::model::EXPOSURE_RANGE.1);
    let table = read_table(&path);
    assert_eq!(table["future_key"].as_str(), Some("keep"));
    assert_eq!(table["settings"]["exposure"].as_float(), Some(limit));
    assert_eq!(table["settings"]["backdrop"].as_str(), Some("Blue"));
    assert_eq!(table["settings"]["new_word"].as_integer(), Some(3));
    assert_eq!(table["presets"][0]["exposure"].as_float(), Some(limit));
    let (_, _, corrections) = load_for_session(&path);
    assert!(corrections.adjusted().is_empty(), "{:?}", corrections.adjusted());
    assert_eq!(corrections.unread(), ["settings.backdrop"]);
}

#[test]
fn a_record_is_found_by_its_name_and_left_alone_without_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    let shipped = built_in_presets().remove(0).name;
    let look = "light_yaw_deg = 0.0, light_pitch_deg = 0.5, exposure = 99.0, \
                lighting_rig = \"Light Tent\", camera_distance = 3.0";
    let nameless = format!("{{ name = 5, {look} }}");
    let marked = format!("{{ name = \"{shipped}\", built_in = true, {look} }}");
    let mine = format!("{{ name = \"Mine\", {look} }}");
    std::fs::write(&path, format!("presets = [5, {nameless}, {marked}, {mine}]\n")).unwrap();
    let before = read_table(&path);

    merge::accept_corrections(&path, true).unwrap();

    let after = read_table(&path);
    for index in 0..3 {
        assert_eq!(after["presets"][index], before["presets"][index], "{index}");
    }
    assert_eq!(
        after["presets"][3]["exposure"].as_float(),
        Some(f64::from(crate::settings::model::EXPOSURE_RANGE.1))
    );

    let text = format!("presets = [{nameless}]\n");
    std::fs::write(&path, &text).unwrap();
    merge::accept_corrections(&path, true).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn accepting_changes_nothing_where_it_must_not() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.toml");
    for (text, writable, refused) in [
        (OUT_OF_RANGE, false, true),
        ("presets = false\n", true, true),
        ("[settings]\nexposure = 2.5\n", true, false),
    ] {
        std::fs::write(&path, text).unwrap();
        let answer = merge::accept_corrections(&path, writable);
        if refused {
            assert!(
                matches!(answer, Err(SettingsWriteError::RecoveryRequired)),
                "{text}: {answer:?}"
            );
        } else {
            assert!(answer.is_ok(), "{text}: {answer:?}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    let absent = folder.path().join("absent.toml");
    assert!(merge::accept_corrections(&absent, true).is_ok());
    assert!(!absent.exists());

    // Another writer between the read and the publish.
    let old = std::fs::read(&path).unwrap();
    std::fs::write(&path, "[settings]\nexposure = 1.5\n").unwrap();
    let answer = merge::check_revision(&path, Some(&old));
    assert!(
        matches!(&answer, Err(SettingsWriteError::Io(error))
            if error.to_string() == "The settings file changed while it was being saved."),
        "{answer:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[settings]\nexposure = 1.5\n"
    );
}

#[test]
fn a_damaged_legacy_file_is_not_taken_over() {
    for bytes in [&b"[settings"[..], b"\xff\xfe", b"presets = false\n"] {
        let folder = tempfile::tempdir().expect("settings directory");
        let old = folder.path().join("old.toml");
        let new = folder.path().join("settings.toml");
        fs::write(&old, bytes).expect("the old file");
        copy_legacy_settings_if_absent(&old, &new);
        assert_eq!(load_with_outcome(&new).1, SettingsLoadOutcome::New);
        assert!(!new.exists());
        assert_eq!(entries(folder.path()), 1);
        assert_eq!(fs::read(&old).expect("unchanged"), bytes);
    }
}

#[test]
fn a_legacy_file_with_one_odd_value_comes_across() {
    let folder = tempfile::tempdir().expect("settings directory");
    let old = folder.path().join("old.toml");
    let new = folder.path().join("settings.toml");
    let bytes = b"[settings]\nexposure = 2.5\nbackdrop = \"Blue\"\n";
    fs::write(&old, bytes).expect("the old file");
    copy_legacy_settings_if_absent(&old, &new);
    assert_eq!(fs::read(&new).expect("copied"), bytes);
    let (file, _, corrections) = load_for_session(&new);
    assert_eq!(file.settings.exposure.to_bits(), 2.5_f32.to_bits());
    assert_eq!(corrections.unread(), ["settings.backdrop"]);
}

#[test]
fn a_removed_layout_key_is_ignored_whatever_it_holds() {
    for value in ["true", "false", "\"odd\""] {
        let folder = tempfile::tempdir().expect("settings directory");
        let path = folder.path().join("settings.toml");
        let text = format!(
            "[settings]\neditor_remap_collapsed = {value}\neditor_settings_collapsed = true\n\
            editor_dock_width = 620.0\neditor_inspector_collapsed = true\n"
        );
        fs::write(&path, text).expect("the file");
        let (file, _, corrections) = load_for_session(&path);
        assert_eq!(
            file.settings.editor_dock_width.to_bits(),
            620.0_f32.to_bits(),
            "{value}"
        );
        assert!(
            file.settings.section_flags.editor_inspector_collapsed,
            "{value}"
        );
        assert_eq!(corrections.names(), [] as [String; 0], "{value}");
        let table = toml::Table::try_from(&file.settings).expect("settings must serialize");
        assert!(!table.contains_key("editor_remap_collapsed"), "{value}");
        assert!(!table.contains_key("editor_settings_collapsed"), "{value}");
    }
}

#[test]
fn an_old_worker_list_is_limited_too() {
    let folder = tempfile::tempdir().expect("settings directory");
    let path = folder.path().join("settings.toml");
    let text = "[[settings.remote_workers]]\naddress = \"a.lan:7878\"\n\
        cadence_ms = 600000\ntransfer_mode = \"DisplayOnly\"\n";
    fs::write(&path, text).expect("the file");
    let (file, _, corrections) = load_for_session(&path);
    let connection = file.settings.remote.expect("the first worker is kept").connection;
    assert_eq!(connection.cadence_ms, 5000);
    assert_eq!(
        connection.transfer_mode,
        pleochroma_net::messages::TransferMode::LiveProgressive
    );
    for name in [
        "settings.remote.connection.cadence_ms",
        "settings.remote.connection.transfer_mode",
    ] {
        assert!(corrections.names().iter().any(|field| field == name), "{name}");
    }
}

#[test]
fn only_a_shipped_lighting_is_built_in() {
    const SOFT: &str = "Studio Softbox";
    const PADDED: &str = " Studio Softbox ";
    const SECOND: &str = "Studio Softbox (2)";
    type Records = &'static [(&'static str, bool)];
    let cases: [(Records, Records); 7] = [
        (&[("Shop", true)], &[("Shop", false)]),
        (&[(PADDED, true)], &[(SOFT, true)]),
        (&[(SOFT, true), (PADDED, true)], &[(SOFT, true), (SECOND, false)]),
        (&[(PADDED, true), (SOFT, true)], &[(SECOND, false), (SOFT, true)]),
        (&[(SOFT, false)], &[(SECOND, false)]),
        (&[("studio softbox", true)], &[("studio softbox", false)]),
        (&[(PADDED, true), (PADDED, true)], &[(SOFT, true), (SECOND, false)]),
    ];
    let shipped: Vec<String> = built_in_presets().into_iter().map(|p| p.name).collect();
    for (stored, expected) in cases {
        let presets = stored
            .iter()
            .map(|&(name, marked)| {
                let mut preset = built_in_presets().remove(0);
                preset.name = name.to_owned();
                preset.flags.built_in = marked;
                preset
            })
            .collect();
        let file = SettingsFile {
            presets,
            ..SettingsFile::default()
        };
        let folder = tempfile::tempdir().expect("settings directory");
        let path = folder.path().join("settings.toml");
        fs::write(&path, toml::to_string_pretty(&file).expect("text")).expect("the file");
        let loaded = load_with_outcome(&path).0;
        let read: Vec<(&str, bool)> = loaded
            .presets
            .iter()
            .take(expected.len())
            .map(|preset| (preset.name.as_str(), preset.flags.built_in))
            .collect();
        assert_eq!(read, expected, "{stored:?}");
        let users = expected.iter().filter(|(_, built_in)| !built_in).count();
        assert_eq!(loaded.presets.len(), shipped.len() + users, "{stored:?}");
        assert!(
            loaded
                .presets
                .iter()
                .filter(|preset| preset.flags.built_in)
                .all(|preset| shipped.contains(&preset.name)),
            "{stored:?}"
        );
    }
}

#[test]
fn dropped_coordinators_are_named_at_the_start() {
    let folder = tempfile::tempdir().expect("settings directory");
    let path = folder.path().join("settings.toml");
    let text = "[settings]\nexposure = 1.0\n\n\
        [[settings.remote_workers]]\nname = \"A\"\naddress = \"a.lan:7878\"\n\n\
        [[settings.remote_workers]]\nname = \"B\"\naddress = \"b.lan:7878\"\n";
    fs::write(&path, text).expect("the file");
    let (file, _, corrections) = load_for_session(&path);
    assert_eq!(
        corrections.sentences(),
        ["The program renders on one coordinator. It uses a.lan:7878; b.lan:7878 was left out."]
    );
    assert_eq!(corrections.names(), [] as [String; 0]);
    save(&path, &file).expect("saved");
    let (_, _, corrections) = load_for_session(&path);
    assert_eq!(corrections.sentences(), [] as [String; 0]);
}

#[test]
fn the_session_loader_migrates_and_normalizes() {
    let folder = tempfile::tempdir().expect("settings directory");
    let path = folder.path().join("settings.toml");
    let text = "[settings]\nexposure = 99.0\n\n\
        [[settings.remote_workers]]\nname = \"A\"\naddress = \"a.lan:7878\"\n";
    fs::write(&path, text).expect("the file");
    let (file, outcome, corrections) = load_for_session(&path);
    assert_eq!(outcome, SettingsLoadOutcome::Loaded);
    assert_eq!(
        file.settings.exposure.to_bits(),
        crate::settings::model::EXPOSURE_RANGE.1.to_bits()
    );
    assert_eq!(file.settings.legacy_remote_workers, [] as [WorkerSettings; 0]);
    let connection = file.settings.remote.expect("the worker is kept").connection;
    assert_eq!(connection.address, "a.lan:7878");
    assert!(
        corrections
            .names()
            .iter()
            .any(|field| field == "settings.exposure")
    );
}

#[test]
fn the_same_damaged_file_is_copied_once() {
    let folder = tempfile::tempdir().expect("settings directory");
    let path = folder.path().join("settings.toml");
    fs::write(&path, b"[settings\n").expect("damaged file");

    let backup = preserved(load_with_outcome(&path).1);
    for _ in 0..2 {
        assert_eq!(preserved(load_with_outcome(&path).1), backup);
    }
    assert_eq!(preserved(retry_load_outcome(&path, None)), backup);
    assert_eq!(preserved(retry_load_outcome(&path, Some(&backup))), backup);
    assert_eq!(entries(folder.path()), 2);

    fs::write(&path, b"[broken\n").expect("another damaged file");
    let second = preserved(load_with_outcome(&path).1);
    assert_ne!(second, backup);
    // A known copy with other bytes is not named for this file.
    assert_eq!(preserved(retry_load_outcome(&path, Some(&backup))), second);
    assert_eq!(fs::read(&backup).expect("first copy"), b"[settings\n");
    assert_eq!(fs::read(&second).expect("second copy"), b"[broken\n");
    assert_eq!(entries(folder.path()), 3);
}

#[test]
fn a_changed_copy_is_not_reused() {
    let folder = tempfile::tempdir().expect("settings directory");
    let path = folder.path().join("settings.toml");
    fs::write(&path, b"[settings\n").expect("damaged file");
    let load_again = |spoiled: &Path| {
        let backup = preserved(load_with_outcome(&path).1);
        assert_ne!(backup, spoiled);
        assert_eq!(fs::read(&backup).expect("new copy"), b"[settings\n");
        backup
    };

    let first = preserved(load_with_outcome(&path).1);
    fs::write(&first, b"[settingz\n").expect("same length, other bytes");
    let second = load_again(&first);
    fs::write(&second, b"[s\n").expect("another length");
    let third = load_again(&second);
    fs::remove_file(&third).expect("remove the copy");
    fs::create_dir(&third).expect("a folder of the same name");
    load_again(&third);
}
