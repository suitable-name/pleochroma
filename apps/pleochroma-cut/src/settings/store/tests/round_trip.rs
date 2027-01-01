//! Round trips of single settings and of the whole file.

use super::*;

#[test]
fn the_interface_preferences_round_trip_through_save_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut file = SettingsFile::default();
    file.settings.ui_mode = UiMode::Advanced;
    file.settings.ui_flags.first_run_tour_done = true;
    file.settings.ui_scale_percent = 150;
    file.settings.ui_flags.high_contrast = true;
    file.settings.ui_flags.large_handles = true;
    file.settings.tool_flags.manipulate_snap_off = true;
    file.settings.tool_flags.slice_symmetric = false;
    file.settings.tutorials_completed.insert("slice".to_owned());
    save(&path, &file).unwrap();
    assert_eq!(load_or_default(&path), file);
}

#[test]
fn library_panel_collapsed_state_round_trips_through_save_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");

    let mut collapsed = SettingsFile::default();
    collapsed.settings.panel_flags.library_panel_collapsed = true;
    save(&path, &collapsed).unwrap();
    assert!(
        load_or_default(&path)
            .settings
            .panel_flags
            .library_panel_collapsed
    );

    let mut expanded = SettingsFile::default();
    expanded.settings.panel_flags.library_panel_collapsed = false;
    save(&path, &expanded).unwrap();
    assert!(
        !load_or_default(&path)
            .settings
            .panel_flags
            .library_panel_collapsed
    );
}

#[test]
fn missing_library_panel_collapsed_key_defaults_to_expanded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, "[settings]\nexposure = 1.0\n").unwrap();
    assert!(
        !load_or_default(&path)
            .settings
            .panel_flags
            .library_panel_collapsed
    );
}

#[test]
fn editor_layout_settings_round_trip_through_save_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");

    let mut custom = SettingsFile::default();
    custom.settings.editor_dock_width = 620.0;
    custom.settings.editor_inspector_height = 310.0;
    custom.settings.section_flags.editor_inspector_collapsed = true;
    custom.settings.section_flags.editor_tier_table_collapsed = true;
    custom.settings.layout_flags.editor_layout_touched = true;
    save(&path, &custom).unwrap();

    let loaded = load_or_default(&path);
    assert_eq!(loaded.settings.editor_dock_width, 620.0);
    assert_eq!(loaded.settings.editor_inspector_height, 310.0);
    assert!(loaded.settings.section_flags.editor_inspector_collapsed);
    assert!(loaded.settings.section_flags.editor_tier_table_collapsed);
    assert!(loaded.settings.layout_flags.editor_layout_touched);
}

#[test]
fn missing_editor_layout_keys_default_to_the_old_fixed_layout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, "[settings]\nexposure = 1.0\n").unwrap();

    let loaded = load_or_default(&path);
    assert_eq!(
        loaded.settings.editor_dock_width,
        AppSettings::default().editor_dock_width
    );
    assert_eq!(
        loaded.settings.editor_inspector_height,
        AppSettings::default().editor_inspector_height
    );
    assert!(!loaded.settings.section_flags.editor_inspector_collapsed);
    assert!(!loaded.settings.section_flags.editor_tier_table_collapsed);
    assert!(!loaded.settings.layout_flags.editor_layout_touched);
}

#[test]
fn solid_view_mode_round_trips_through_save_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");

    let mut both = SettingsFile::default();
    both.settings.solid_view_mode = 2;
    save(&path, &both).unwrap();
    assert_eq!(load_or_default(&path).settings.solid_view_mode, 2);

    both.settings.solid_view_mode = 5;
    save(&path, &both).unwrap();
    assert_eq!(load_or_default(&path).settings.solid_view_mode, 5);

    let mut solid = SettingsFile::default();
    solid.settings.solid_view_mode = 0;
    save(&path, &solid).unwrap();
    assert_eq!(load_or_default(&path).settings.solid_view_mode, 0);
}

#[test]
fn missing_solid_view_mode_key_defaults_to_solid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, "[settings]\nexposure = 1.0\n").unwrap();
    assert_eq!(load_or_default(&path).settings.solid_view_mode, 0);
}

#[test]
fn retired_view_and_dock_keys_are_ignored_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(
        &path,
        "[settings]\nexposure = 1.5\nlive_view_mode = 1\nparameters_dock_open = false\nparameters_dock_tab = 2\n",
    )
    .unwrap();
    let loaded = load_or_default(&path).settings;
    assert!((loaded.exposure - 1.5).abs() < f32::EPSILON);
    assert!(
        !loaded.layout_flags.design_panel_folded,
        "the panel starts expanded"
    );
    assert_eq!(loaded.design_panel_tab, 0, "on the Tiers tab");
}

#[test]
fn the_design_panel_state_round_trips_through_save_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");

    let mut file = SettingsFile::default();
    file.settings.layout_flags.design_panel_folded = true;
    file.settings.design_panel_tab = 3;
    save(&path, &file).unwrap();
    let loaded = load_or_default(&path).settings;
    assert!(loaded.layout_flags.design_panel_folded);
    assert_eq!(loaded.design_panel_tab, 3);
}

#[test]
fn settings_with_a_lit_model_lighting_rig_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");

    let mut custom = SettingsFile::default();
    custom.settings.lighting_rig = "ISO hemisphere".to_string();
    save(&path, &custom).unwrap();

    let loaded = load_or_default(&path);
    assert_eq!(loaded.settings.lighting_rig, "ISO hemisphere");
}

#[test]
fn save_then_load_round_trips_settings_and_presets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("settings.toml");

    let mut original = SettingsFile::default();
    original.settings.exposure = 1.65;
    original.settings.max_bounces = 20;
    original.settings.selected_material = "Ruby".to_string();
    original.settings.tray_reflection = 0.04;
    original.settings.env_map_yaw_deg = 125.0;
    original.settings.lighting_flags.env_map_follows_camera = true;
    original.settings.camera_pan = [0.3, -0.2];
    let lighting = LightingPreset {
        light_yaw_deg: 88.0,
        light_pitch_deg: 33.0,
        exposure: 1.15,
        lighting_rig: "D65 Daylight (5500K)".to_string(),
        camera_distance: 2.9,
        shadow_flags: PresetShadowFlags {
            stone_shadow: false,
            env_map_follows_camera: true,
        },
        tray_reflection: 0.04,
        env_map_yaw_deg: 125.0,
        ..user_preset("Golden Hour")
    };
    // One stored key for each field written above.
    let changed = differing_keys(&lighting, &user_preset("Golden Hour"));
    assert!(changed >= 8, "{changed}");
    original
        .save_user_preset(lighting, Existing::Ask)
        .unwrap();

    save(&path, &original).expect("save should succeed, creating parent dirs");
    assert!(path.exists());

    let loaded = load_or_default(&path);
    assert_eq!(loaded, original);
}

#[test]
fn save_overwrites_existing_file_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");

    let first = SettingsFile::default();
    save(&path, &first).unwrap();

    let mut second = SettingsFile::default();
    second.settings.exposure = 2.0;
    save(&path, &second).unwrap();

    let loaded = load_or_default(&path);
    assert_eq!(loaded.settings.exposure, 2.0);
    // No leftover temp file.
    assert!(!path.with_extension("toml.tmp").exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// A file with a legacy `remote_workers` list loads its first worker as the single
/// `remote` endpoint, and the next save drops the list.
#[test]
fn an_old_file_with_two_workers_migrates_on_load_and_saves_without_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(
        &path,
        "[settings]\nexposure = 1.0\n\n\
             [[settings.remote_workers]]\nname = \"A\"\naddress = \"a.lan:7878\"\n\n\
             [[settings.remote_workers]]\nname = \"B\"\naddress = \"b.lan:7878\"\n",
    )
    .unwrap();
    let loaded = load_or_default(&path);
    let remote = loaded.settings.remote.as_ref().expect("first worker kept");
    assert_eq!(remote.connection.address, "a.lan:7878");
    assert_eq!(loaded.settings.legacy_remote_workers.len(), 0);

    save(&path, &loaded).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("remote_workers"), "{text}");
    assert!(!text.contains("b.lan"), "{text}");
    assert_eq!(
        load_or_default(&path).settings.remote,
        loaded.settings.remote
    );
}
