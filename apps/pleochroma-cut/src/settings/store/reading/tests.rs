use super::*;
use crate::settings::model::{
    Backdrop, DEFAULT_WORKER_CADENCE_MS, LiveTransfer, OutputSettings, PreviewScale,
    RemoteEndpoint, SettingsFile, UiMode, WorkerSettings, built_in_presets,
};
use pleochroma::optics::raytracer::DEFAULT_MAX_BOUNCES;

/// A document that reads at once: a changed exposure, a coordinator, a lighting and a rig.
fn good() -> String {
    let mut bench = built_in_presets()[0].clone();
    bench.name = "Bench".to_owned();
    bench.flags.built_in = false;
    let mut file = SettingsFile {
        settings: AppSettings::default(),
        presets: vec![bench],
        rig_profiles: vec![RigProfile::new("Rig 1", Vec::new(), 1.5)],
    };
    file.settings.exposure = 2.5;
    file.settings.remote = Some(RemoteEndpoint::new(WorkerSettings {
        address: "a.lan:7878".to_owned(),
        ..WorkerSettings::default()
    }));
    toml::to_string_pretty(&file).expect("serialize")
}

fn parsed(text: &str) -> Table {
    toml::from_str(text).expect("a table")
}

fn value_of(text: &str) -> Value {
    parsed(&format!("v = {text}"))
        .remove("v")
        .expect("the value")
}

/// `good()` with the value of the dotted `path` set to the TOML text `value`.
fn with(path: &str, value: &str) -> Vec<u8> {
    let mut document = parsed(&good());
    set(&mut document, path, value_of(value));
    toml::to_string(&document).expect("serialize").into_bytes()
}

fn set(table: &mut Table, path: &str, value: Value) {
    match path.split_once('.') {
        None => {
            table.insert(path.to_owned(), value);
        }
        Some((key, rest)) => {
            let inner = table
                .entry(key.to_owned())
                .or_insert_with(|| Value::Table(Table::new()));
            set(inner.as_table_mut().expect("a table"), rest, value);
        }
    }
}

fn paths(reading: &Reading) -> Vec<&str> {
    reading.unread.iter().map(|note| note.path.as_str()).collect()
}

/// Reads `good()` with one odd value and checks what is common to every such document.
fn read_odd(key: &str, value: &str, noted: &str) -> SettingsFile {
    let path = format!("settings.{key}");
    let reading = read_document(&with(&path, value)).expect("readable");
    assert_eq!(paths(&reading), [noted], "{key}");
    assert!(
        reading.unread[0].reason.starts_with("a value of the type "),
        "{key}: {}",
        reading.unread[0].reason
    );
    let settings = &reading.file.settings;
    assert_eq!(settings.exposure.to_bits(), 2.5_f32.to_bits(), "{key}");
    let address = settings.remote.as_ref().map(|r| r.connection.address.as_str());
    assert_eq!(address, Some("a.lan:7878"), "{key}");
    assert!(reading.file.presets.iter().any(|p| p.name == "Bench"));
    assert_eq!(reading.file.rig_profiles[0].name, "Rig 1");
    let mut raw = Some(Value::Table(reading.table.clone()));
    for part in path.split('.') {
        raw = raw.and_then(|value| value.get(part).cloned());
    }
    assert_eq!(raw, Some(value_of(value)), "{key} stays in the table");
    reading.file
}

#[test]
fn one_odd_value_costs_only_itself() {
    let plain = toml::from_str::<SettingsFile>("[settings]\n").expect("parse");
    let odd = |key: &str, value: &str| read_odd(key, value, &format!("settings.{key}")).settings;
    assert_eq!(odd("max_bounces", "-1").max_bounces, DEFAULT_MAX_BOUNCES);
    assert_eq!(odd("target_samples", "\"many\"").target_samples, 256);
    assert_eq!(odd("backdrop", "\"Blue\"").backdrop, Backdrop::default());
    assert_eq!(odd("design_panel_tab", "300").design_panel_tab, 0);
    assert_eq!(odd("stone_folds_open", "256").stone_folds_open, 0);
    assert_eq!(odd("ui_mode", "3").ui_mode, UiMode::Advanced);
    let glare = odd("surface_glare", "\"x\"").surface_glare;
    assert_eq!(glare.to_bits(), 1.0_f32.to_bits());
    assert_eq!(odd("preview_size", "160.0").preview_size, 160);
    let pan = odd("camera_pan", "[1.0]").camera_pan;
    assert_eq!(pan, [0.0, 0.0]);
    assert_eq!(
        odd("output.still.engine", "\"New\"").output.still.engine,
        OutputSettings::default().still.engine
    );
    assert_eq!(
        odd("denoise_enabled", "\"x\"").lighting_flags.denoise_enabled,
        plain.settings.lighting_flags.denoise_enabled
    );
    assert_eq!(odd("custom_quality", "{ samples = 64 }").custom_quality, None);
    let listed = read_odd(
        "recent_native_files",
        "[\"a.psdd\", 5]",
        "settings.recent_native_files[1]",
    );
    assert_eq!(listed.settings.recent_native_files, ["a.psdd"]);
}

#[test]
fn a_good_document_is_read_without_repair() {
    let good = good();
    for text in [
        good.as_str(),
        "[settings]\n",
        "future = 1\n",
        "[settings]\nfuture = 1\n",
    ] {
        let reading = read_document(text.as_bytes()).expect("readable");
        assert!(reading.unread.is_empty(), "{text}");
        assert!(reading.renamed.is_empty(), "{text}");
        let file: SettingsFile = toml::from_str(text).expect("parse");
        assert_eq!(reading.file, file, "{text}");
        assert_eq!(reading.table, parsed(text), "{text}");
    }
}

#[test]
fn a_table_whose_keys_do_not_fit_together_falls_back_as_a_whole() {
    let mut unread = Vec::new();
    let settings = settings_of(parsed("exposure = 2.5"), &mut unread);
    assert_eq!(settings.exposure.to_bits(), 2.5_f32.to_bits());
    assert!(unread.is_empty());
    let settings = settings_of(parsed("exposure = \"x\""), &mut unread);
    assert_eq!(settings, defaults_for_existing_install().settings);
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].path, "settings");
}

#[test]
fn a_coordinator_keeps_its_address_and_never_half_its_identity() {
    let read = |path: &str, value: &str| {
        read_document(&with(&format!("settings.remote.{path}"), value)).expect("readable")
    };
    for (path, value) in [
        ("connection.cadence_ms", "-1"),
        ("connection.preview_scale", "{ Custom = -5 }"),
        ("live_transfer", "\"Fast\""),
    ] {
        let reading = read(path, value);
        let remote = reading.file.settings.remote.as_ref().expect("kept");
        assert_eq!(remote.connection.address, "a.lan:7878", "{path}");
        assert_eq!(remote.connection.cadence_ms, DEFAULT_WORKER_CADENCE_MS);
        assert_eq!(remote.connection.preview_scale, PreviewScale::Quarter);
        assert_eq!(remote.live_transfer, LiveTransfer::FullData);
        assert_eq!(paths(&reading), [format!("settings.remote.{path}")]);
    }
    for (path, value) in [
        ("connection.address", "5"),
        ("connection.cert_dir", "5"),
        ("connection", "5"),
        ("addresses", "[5]"),
        ("enroll_port", "\"x\""),
        ("fixed_name", "\"yes\""),
    ] {
        let reading = read(path, value);
        assert_eq!(reading.file.settings.remote, None, "{path}");
        assert_eq!(paths(&reading), ["settings.remote"], "{path}");
    }
    let mut both = parsed(&good());
    set(&mut both, "settings.remote.connection.cert_dir", value_of("5"));
    set(&mut both, "settings.remote.connection.cadence_ms", value_of("-1"));
    let text = toml::to_string(&both).expect("serialize");
    let reading = read_document(text.as_bytes()).expect("readable");
    assert_eq!(reading.file.settings.remote, None);
    assert_eq!(paths(&reading), ["settings.remote"]);
}

#[test]
fn an_old_worker_list_never_gives_half_a_coordinator() {
    let list = |base: &str, first: &str, second: &str| {
        let mut document = parsed(base);
        let text = format!(
            "[{{ address = \"a.lan:7878\"{first} }}, {{ address = \"b.lan:7878\"{second} }}]"
        );
        set(&mut document, "settings.remote_workers", value_of(&text));
        let text = toml::to_string(&document).expect("serialize");
        read_document(text.as_bytes()).expect("readable")
    };
    let bare = "[settings]\n";
    let reading = list(bare, ", cert_dir = 5", "");
    assert_eq!(reading.file.settings.legacy_remote_workers, [] as [WorkerSettings; 0]);
    assert_eq!(reading.file.settings.remote, None);
    assert_eq!(paths(&reading), ["settings.remote"]);

    let reading = list(bare, ", cadence_ms = -1", "");
    let workers = &reading.file.settings.legacy_remote_workers;
    assert_eq!(workers.len(), 2);
    assert_eq!(workers[0].cadence_ms, DEFAULT_WORKER_CADENCE_MS);
    assert_eq!(workers[0].address, "a.lan:7878");
    assert_eq!(paths(&reading), ["settings.remote_workers[0].cadence_ms"]);

    let mut document = parsed(bare);
    let text = "[{ address = \"a.lan:7878\" }, { address = 5 }]";
    set(&mut document, "settings.remote_workers", value_of(text));
    let text = toml::to_string(&document).expect("serialize");
    let reading = read_document(text.as_bytes()).expect("readable");
    assert_eq!(reading.file.settings.legacy_remote_workers.len(), 2);
    assert_eq!(paths(&reading), ["settings.remote_workers[1].address"]);

    let mut document = parsed(&good());
    let text = "[{ address = 5 }, { address = \"b.lan:7878\" }]";
    set(&mut document, "settings.remote_workers", value_of(text));
    let text = toml::to_string(&document).expect("serialize");
    let reading = read_document(text.as_bytes()).expect("readable");
    assert!(reading.file.settings.remote.is_some());
    assert_eq!(paths(&reading), ["settings.remote_workers[0].address"]);
}

#[test]
fn a_saved_lighting_with_an_odd_or_missing_key_stays() {
    let rig = "lighting_rig = \"Light tent + black cards\", camera_distance = 2.4";
    let angles = "light_yaw_deg = 10.0, light_pitch_deg = 20.0";
    let text = format!(
        "presets = [{{ name = \"Bench\", {angles}, {rig} }}, \
         {{ name = \"Night\", {angles}, exposure = 1.5, backdrop = \"Blue\", {rig} }}, \
         {{ {angles}, exposure = 1.5, {rig} }}, 5]\n"
    );
    let reading = read_document(text.as_bytes()).expect("readable");
    let presets = &reading.file.presets;
    assert_eq!(presets.len(), 3);
    assert_eq!(presets[0].name, "Bench");
    assert_eq!(presets[0].exposure.to_bits(), 1.0_f32.to_bits());
    assert_eq!(presets[0].light_yaw_deg.to_bits(), 10.0_f32.to_bits());
    assert_eq!(presets[1].name, "Night");
    assert_eq!(presets[1].backdrop, Backdrop::default());
    assert_eq!(presets[1].exposure.to_bits(), 1.5_f32.to_bits());
    assert_eq!(presets[2].name, "Recovered preset");
    assert_eq!(
        paths(&reading),
        ["presets[0].exposure", "presets[1].backdrop", "presets[3]"]
    );
    assert_eq!(reading.renamed, ["presets[2].name"]);
    let raw = reading
        .table
        .get("presets")
        .and_then(Value::as_array)
        .expect("the list");
    assert_eq!(raw.len(), 4);
    assert!(raw[0].get("exposure").is_none());
    assert_eq!(raw[1].get("backdrop").and_then(Value::as_str), Some("Blue"));
    assert_eq!(
        raw[2].get("name").and_then(Value::as_str),
        Some("Recovered preset")
    );
    assert_eq!(raw[3], Value::Integer(5));
}
