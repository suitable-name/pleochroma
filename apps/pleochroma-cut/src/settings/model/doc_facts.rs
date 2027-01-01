//! The settings page compared with the settings types: every key has its row, every row its
//! key, and the stated defaults are the defaults.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};
use pleochroma_cut_core::material::VariantChoice;
use pleochroma_cut_test_support::{app_source, markdown::Page};

use super::{
    ExportTransfer, ImportPreviewChoice, QualityPreset, QualityValues, RadvWorkaroundChoice,
    RemoteEndpoint, SettingsFile, built_in_presets, normalization,
};

const PAGE: &str = "docs/settings.md";

/// The headings of the tables that list the top-level keys.
const KEY_TABLES: [&str; 3] = [
    "Side Panel, Output Defaults and Stone Effects",
    "Interface Preferences",
    "Other Top-Level Keys",
];

/// The default file with a value for every key that is left out at its default.
fn file_with_every_key() -> SettingsFile {
    let mut file = SettingsFile::default();
    let settings = &mut file.settings;
    settings.custom_quality = Some(QualityValues {
        samples: 384,
        width: 1024,
        height: 768,
        bounces: 24,
    });
    settings.remote = Some(RemoteEndpoint {
        addresses: vec!["10.0.0.5:7878".to_owned()],
        enroll_port: 7879,
        fixed_name: true,
        ..RemoteEndpoint::default()
    });
    settings.tray_reflection = 0.5;
    settings.lighting_flags.stone_shadow = true;
    settings.lighting_flags.env_map_follows_camera = true;
    settings.env_map_yaw_deg = 90.0;
    settings.render_body_color_override = Some([0.1, 0.2, 0.3]);
    settings.render_body_color_bands = Some(vec![[550.0, 40.0, 0.3]]);
    let choice = VariantChoice {
        key: "sapphire.test".to_owned(),
        label: "Test".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(570.0, 40.0, 0.03)],
            vec![AbsorptionBand::new(430.0, 38.0, 0.12)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.25,
    };
    settings.set_render_view_variant(Some(("Sapphire", &choice)));
    settings.faceting_machine.arm_offset_deg = 12.5;
    settings.radv_scheduler_workaround = Some(RadvWorkaroundChoice::On);
    settings.output.still.transfer = Some(ExportTransfer::FullData);
    settings.output.tilt_video.transfer = Some(ExportTransfer::FullData);
    settings.update_check.enabled = Some(true);
    settings.update_check.skipped_version = Some("0.7.3".to_owned());

    let mut preset = built_in_presets().swap_remove(0);
    preset.flags.built_in = false;
    preset.flags.product_shot = true;
    preset.settings_identity = Some("identity".to_owned());
    preset.camera_yaw = Some(0.5);
    preset.camera_pitch = Some(1.0);
    preset.camera_roll = Some(0.25);
    preset.camera_pan = Some([0.1, 0.2]);
    preset.stone_pose = Some([10.0, 20.0, 30.0]);
    preset.env_map_path = Some("map.hdr".to_owned());
    preset.shadow_flags.stone_shadow = true;
    preset.shadow_flags.env_map_follows_camera = true;
    preset.tray_reflection = 0.5;
    preset.env_map_yaw_deg = 90.0;
    file.presets = vec![preset];
    file
}

fn every_key_table() -> toml::Table {
    toml::Table::try_from(file_with_every_key()).expect("the file serializes")
}

fn table_at<'a>(table: &'a toml::Table, path: &[&str]) -> &'a toml::Table {
    path.iter().fold(table, |found, key| {
        found
            .get(*key)
            .and_then(toml::Value::as_table)
            .unwrap_or_else(|| panic!("no table {path:?}"))
    })
}

/// The keys named in a first cell; `[settings.<key>..]` counts as `<key>`.
fn names_of(cell: &str) -> Vec<String> {
    cell.split('`')
        .skip(1)
        .step_by(2)
        .map(|name| {
            name.strip_prefix("[settings.")
                .and_then(|rest| rest.strip_suffix(']'))
                .map_or(name, |path| path.split('.').next().unwrap_or(path))
                .to_owned()
        })
        .collect()
}

/// The rows of the key tables, without their header rows.
fn key_rows() -> Vec<Vec<String>> {
    let page = Page::open(PAGE);
    KEY_TABLES
        .iter()
        .flat_map(|heading| page.table(heading).into_iter().skip(1))
        .collect()
}

#[test]
fn every_settings_key_has_one_row_and_every_row_a_key() {
    let file = every_key_table();
    let keys: BTreeSet<String> = table_at(&file, &["settings"]).keys().cloned().collect();
    let mut rows: BTreeMap<String, usize> = BTreeMap::new();
    for row in key_rows() {
        for name in names_of(&row[0]) {
            *rows.entry(name).or_default() += 1;
        }
    }
    let without_row: Vec<&String> = keys.iter().filter(|key| !rows.contains_key(*key)).collect();
    let without_key: Vec<&String> = rows.keys().filter(|name| !keys.contains(*name)).collect();
    assert_eq!(without_row, [] as [&String; 0], "without a row");
    assert_eq!(without_key, [] as [&String; 0], "without a key");
    let doubled: Vec<&String> = rows
        .iter()
        .filter(|(name, count)| **count > 1 && name.as_str() != "output")
        .map(|(name, _)| name)
        .collect();
    assert_eq!(doubled, [] as [&String; 0], "two rows");
}

/// The names of the `pub <name>: <type>,` lines of `source`, without the switch groups.
fn declared_fields(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub ")?.strip_suffix(','))
        .filter_map(|field| field.split_once(": "))
        .filter(|(name, kind)| !kind.ends_with("Switches") && *name != "legacy_remote_workers")
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[test]
fn the_file_with_every_key_leaves_none_out() {
    let (_, body) = include_str!("app_settings.rs")
        .split_once("pub struct AppSettings {")
        .expect("the struct");
    let (body, _) = body.split_once("\n}").expect("the end of the struct");
    let mut declared = declared_fields(body);
    declared.extend(declared_fields(include_str!("switches.rs")));
    let file = every_key_table();
    let written: BTreeSet<String> = table_at(&file, &["settings"]).keys().cloned().collect();
    assert_eq!(declared, written);
}

/// The words in the code spans and in the `rust` blocks of the page.
fn code_words(page: &str) -> BTreeSet<String> {
    let mut prose = String::new();
    let mut code = Vec::new();
    let mut fence: Option<bool> = None;
    for line in page.lines() {
        if let Some(language) = line.trim_start().strip_prefix("```") {
            fence = match fence {
                None => Some(language == "rust"),
                Some(_) => None,
            };
        } else if fence == Some(true) {
            code.push(line.to_owned());
        } else if fence.is_none() {
            prose.push_str(line);
            prose.push('\n');
        }
    }
    code.extend(prose.split('`').skip(1).step_by(2).map(str::to_owned));
    code.iter()
        .flat_map(|span| span.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_nested_tables_are_listed_in_full() {
    let file = every_key_table();
    let settings = table_at(&file, &["settings"]);
    let mut keys: Vec<String> = Vec::new();
    let paths: [&[&str]; 8] = [
        &["output", "still"],
        &["output", "tilt_video"],
        &["update_check"],
        &["custom_quality"],
        &["ray_trace"],
        &["faceting_machine"],
        &["remote"],
        &["remote", "connection"],
    ];
    for path in paths {
        keys.extend(table_at(settings, path).keys().cloned());
    }
    let preset = file
        .get("presets")
        .and_then(toml::Value::as_array)
        .and_then(|presets| presets.first())
        .and_then(toml::Value::as_table)
        .expect("the one preset");
    keys.extend(preset.keys().cloned());
    for wanted in [
        "product_shot",
        "pleochroma_preset_id",
        "built_in",
        "export_usable",
    ] {
        assert!(keys.iter().any(|key| key == wanted), "{wanted}");
    }
    let words = code_words(&app_source::read(PAGE));
    let missing: Vec<&String> = keys.iter().filter(|key| !words.contains(*key)).collect();
    assert_eq!(missing, [] as [&String; 0]);

    let outputs: Vec<Vec<String>> = key_rows()
        .into_iter()
        .filter(|row| row[0].contains("settings.output."))
        .collect();
    assert_eq!(outputs.len(), 2);
    for row in outputs {
        assert!(row[1].contains("`engine`"), "{}", row[0]);
    }
}

fn number(value: &toml::Value) -> Option<f64> {
    value.as_float().or_else(|| {
        value
            .as_integer()
            .and_then(|whole| i32::try_from(whole).ok())
            .map(f64::from)
    })
}

/// Equal values, numbers within `1e-6` and lists entry by entry.
fn same(stated: &toml::Value, loaded: &toml::Value) -> bool {
    match (stated, loaded) {
        (toml::Value::Array(stated), toml::Value::Array(loaded)) => {
            stated.len() == loaded.len() && stated.iter().zip(loaded).all(|(a, b)| same(a, b))
        }
        _ => match (number(stated), number(loaded)) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-6,
            _ => stated == loaded,
        },
    }
}

#[test]
fn the_defaults_in_the_tables_are_the_defaults_of_a_missing_key() {
    let file: SettingsFile = toml::from_str("[settings]\n").expect("an empty table");
    let file = toml::Table::try_from(file).expect("the file serializes");
    let loaded = table_at(&file, &["settings"]);
    let mut compared = BTreeSet::new();
    for row in key_rows() {
        let names = names_of(&row[0]);
        let [name] = names.as_slice() else {
            continue;
        };
        let Some(cell) = row
            .get(2)
            .and_then(|cell| cell.strip_prefix('`')?.strip_suffix('`'))
            .filter(|cell| !cell.contains('`'))
        else {
            continue;
        };
        let Ok(parsed) = toml::from_str::<toml::Table>(&format!("v = {cell}")) else {
            continue;
        };
        match loaded.get(name) {
            Some(value) => assert!(same(&parsed["v"], value), "{name}: {cell} against {value}"),
            None => assert!(matches!(cell, "false" | "0" | "0.0"), "{name}: {cell}"),
        }
        compared.insert(name.clone());
    }
    assert!(compared.len() >= 50, "{}: {compared:?}", compared.len());
    for name in [
        "target_samples",
        "max_bounces",
        "selected_material",
        "import_preview_choice",
    ] {
        assert!(compared.contains(name), "{name}");
    }
}

#[test]
fn the_example_file_on_the_page_loads() {
    let page = app_source::read(PAGE);
    let (_, block) = page.split_once("\n```toml\n").expect("the example");
    let (block, _) = block.split_once("\n```").expect("the end of the example");
    let mut file: SettingsFile = toml::from_str(block).expect("the example parses");
    let corrections = normalization::normalize(&mut file);
    assert_eq!(corrections.names(), [] as [String; 0]);
    assert_eq!(
        file.settings.import_preview_choice,
        ImportPreviewChoice::Ask
    );
}

#[test]
fn the_sample_count_is_limited_and_otherwise_used_as_written() {
    for (written, used) in [
        (7, 8),
        (8, 8),
        (9, 9),
        (384, 384),
        (1023, 1023),
        (1024, 1024),
        (1025, 1024),
    ] {
        assert_eq!(normalization::live_sample_count(written), used, "{written}");
    }
}

#[test]
fn the_page_says_what_happens_to_quality_and_unknown_keys() {
    let page = Page::open(PAGE);
    let rows: Vec<Vec<String>> = page
        .table("Live View Quality")
        .into_iter()
        .skip(1)
        .collect();
    let presets = [
        QualityPreset::Draft,
        QualityPreset::Balanced,
        QualityPreset::High,
    ];
    let expected: Vec<Vec<String>> = presets
        .into_iter()
        .map(|preset| {
            let values = preset.fixed_values().expect("a fixed preset");
            vec![
                preset.label().to_owned(),
                values.samples.to_string(),
                values.width.to_string(),
                values.height.to_string(),
                values.bounces.to_string(),
            ]
        })
        .collect();
    assert_eq!(rows, expected);

    let section = page.section("Settings File");
    for said in [
        "A key the app does not know is ignored and stays in the file.",
        "`remote_workers`, whose first entry becomes `[settings.remote]`",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    let quality = page.section("Live View Quality");
    for explained in [
        "The old value `\"High / Quality\"` reads as High.",
        "`target_samples` is also the one target for a live image rendered with a coordinator: \
         local and remote samples count toward it together.",
        "The old `remote_render_samples` key is ignored and stays in the file on save.",
    ] {
        assert!(quality.contains(explained), "{explained}: {quality}");
    }
    for legacy in ["High / Quality", "remote_render_samples"] {
        assert_eq!(page.flat().matches(legacy).count(), 1, "{legacy}");
    }
    assert!(!page.flat().contains("### Target Samples"));
}
