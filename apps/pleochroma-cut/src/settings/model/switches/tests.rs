//! Grouping the switches into structs does not change the keys in the file, the values read
//! from a file without them or the defaults.

use crate::settings::model::{AppSettings, SettingsFile};
use toml::Table;

/// Every switch of `AppSettings` as a flat key of the stored file: `(key, value when the file lacks the key, value of a brand-new install, left out of
/// the file while `false`)`.
const OLD_SWITCHES: [(&str, bool, bool, bool); 26] = [
    ("denoise_enabled", true, true, false),
    ("stone_shadow", false, false, true),
    ("c_axis_override_enabled", false, false, false),
    ("girdle_frosted", false, false, false),
    ("contribute_to_final_picture", true, true, false),
    ("remote_batch_lanes_user_set", false, false, false),
    ("env_map_follows_camera", false, false, true),
    ("library_panel_collapsed", false, false, false),
    ("gestures_seen", false, false, false),
    ("figures_folded", false, false, false),
    ("editor_inspector_collapsed", false, false, false),
    ("editor_tier_table_collapsed", false, false, false),
    ("editor_layout_touched", false, false, false),
    ("first_run_tour_done", true, false, false),
    ("high_contrast", false, false, false),
    ("large_handles", false, false, false),
    ("adaptive_viewport", false, false, false),
    ("path_cache_viewport", false, false, false),
    ("instant_lighting", false, false, false),
    ("manipulate_snap_off", false, false, false),
    ("slice_symmetric", true, true, false),
    ("material_reference_sort_descending", false, false, false),
    ("material_reference_dispersion_bg", true, true, false),
    ("show_crystal_axis", false, false, false),
    ("migrated_stone_effects", false, true, false),
    ("design_panel_folded", false, false, false),
];

fn table_of(settings: &AppSettings) -> Table {
    Table::try_from(settings).expect("the settings serialize")
}

/// The stored value of `key`: a key left out while `false` reads `false`.
fn stored(table: &Table, key: &str) -> bool {
    table
        .get(key)
        .is_some_and(|value| value.as_bool() == Some(true))
}

fn assert_flat_and_complete(table: &Table, expected: impl Fn(&(&str, bool, bool, bool)) -> bool) {
    for switch in &OLD_SWITCHES {
        let (key, _, _, skipped_when_false) = *switch;
        let value = expected(switch);
        assert_eq!(stored(table, key), value, "{key}");
        if !skipped_when_false || value {
            assert!(
                table.contains_key(key),
                "{key} is still written as a flat key"
            );
        } else {
            assert!(
                !table.contains_key(key),
                "{key} is still left out while false"
            );
        }
    }
    assert!(
        table.keys().all(|key| !key.ends_with("_flags")),
        "no group appears as a key: {:?}",
        table.keys().collect::<Vec<_>>()
    );
}

/// A file that still holds a removed key loads, and the key is no setting.
#[test]
fn the_retired_key_is_ignored() {
    let settings: AppSettings =
        toml::from_str("editor_settings_collapsed = true\nexposure = 1.5\n").expect("parses");
    assert_eq!(settings.exposure.to_bits(), 1.5_f32.to_bits());
    assert!(!table_of(&settings).contains_key("editor_settings_collapsed"));
}

/// A file that lacks the switch keys loads every switch with its value for a missing key.
#[test]
fn a_file_without_the_switch_keys_loads_each_switch_with_its_missing_key_value() {
    let settings: AppSettings = toml::from_str("exposure = 1.25\n").expect("parses");
    assert_flat_and_complete(&table_of(&settings), |&(_, missing, _, _)| missing);
}

/// A brand-new install starts every switch with its value for a new install (the tour pending,
/// the stone effects marked as migrated).
#[test]
fn a_new_install_starts_each_switch_with_its_new_install_value() {
    assert_flat_and_complete(
        &table_of(&AppSettings::default()),
        |&(_, _, new_install, _)| new_install,
    );
}

/// A file that holds every switch key loads each value and writes back the same keys with
/// the same values; reading that output gives the same settings.
#[test]
fn a_file_with_every_switch_key_loads_and_writes_back_the_same_keys_and_values() {
    use std::fmt::Write as _;
    let mut text = String::new();
    for (key, missing, _, _) in &OLD_SWITCHES {
        let _ = writeln!(text, "{key} = {}", !missing);
    }
    let settings: AppSettings = toml::from_str(&text).expect("parses");
    assert_flat_and_complete(&table_of(&settings), |&(_, missing, _, _)| !missing);
    let again: AppSettings =
        toml::from_str(&toml::to_string(&settings).expect("writes")).expect("reads back");
    assert_eq!(again, settings);
}

/// Inside the whole settings document the switches stay keys of `[settings]`.
#[test]
fn the_switches_stay_keys_of_the_settings_table_in_the_whole_document() {
    let text = toml::to_string_pretty(&SettingsFile::default()).expect("writes");
    let document: Table = toml::from_str(&text).expect("parses");
    let settings = document
        .get("settings")
        .and_then(|value| value.as_table())
        .expect("a [settings] table");
    for (key, _, _, skipped_when_false) in OLD_SWITCHES {
        if !skipped_when_false {
            assert!(settings.contains_key(key), "{key}");
        }
    }
    assert!(settings.keys().all(|key| !key.ends_with("_flags")));
}
