//! Each stored value of the outputs, the lightings and the interface is checked once, by the
//! rule of the place that owns it, and a change is named.

use super::*;
use crate::settings::model::{
    DEFAULT_PATH_CACHE_DISK_LIMIT_GB, OutputSettings, PITCH_RANGE_RAD, built_in_presets,
    lighting_values_from_app_settings,
};
use pleochroma::optics::raytracer::surface::FacetingMachine;
use std::f32::consts::TAU;

/// The default file with `output` changed by `change`.
fn with_output(change: impl FnOnce(&mut OutputSettings)) -> SettingsFile {
    let mut file = SettingsFile::default();
    change(&mut file.settings.output);
    file
}

/// The names of `report` under `prefix`.
fn named<'a>(report: &'a Corrections, prefix: &str) -> Vec<&'a str> {
    report
        .names()
        .iter()
        .filter(|name| name.starts_with(prefix))
        .map(String::as_str)
        .collect()
}

#[test]
fn every_limited_output_value_is_corrected_and_named() {
    let mut file = with_output(|output| {
        let still = &mut output.still;
        still.engine.ray.aa_taps = 2;
        still.size_preset = i32::MAX;
        still.custom_width = 0;
        still.custom_height = u32::MAX;
        still.sample_exponent = 99;
        still.bounces = 0;
        still.color_space_index = -1;
        still.target_noise_index = 9;
        let video = &mut output.tilt_video;
        video.engine.ray.aa_taps = 99;
        video.resolution_preset = 99;
        video.custom_width = 1;
        video.custom_height = 9001;
        video.sample_exponent = 0;
        video.bounces = 999;
        video.color_space_index = 7;
        video.filename_template = "  ".to_string();
        video.start_angle_deg = -200;
        video.end_angle_deg = 400;
        video.step_millionths_deg = Some(u32::MAX);
        video.fps_index = 9;
        video.axes = vec![9, 1, 1];
        video.target_noise_index = -4;
    });
    let wild = file.settings.output.clone();
    let report = normalize(&mut file);

    let still = &file.settings.output.still;
    assert_eq!(still.engine.ray.aa_taps, 4);
    assert_eq!(
        (still.size_preset, still.custom_width, still.custom_height),
        (2, 16, 8192)
    );
    assert_eq!((still.sample_exponent, still.bounces), (15, 1));
    assert_eq!((still.color_space_index, still.target_noise_index), (0, 2));
    let video = &file.settings.output.tilt_video;
    assert_eq!(video.engine.ray.aa_taps, 16);
    assert_eq!(
        (video.resolution_preset, video.custom_width, video.custom_height),
        (12, 128, 8192)
    );
    assert_eq!((video.sample_exponent, video.bounces), (3, 128));
    assert_eq!(video.color_space_index, 2);
    assert_eq!(
        video.filename_template,
        crate::settings::model::OutputSettings::default()
            .tilt_video
            .filename_template
    );
    assert_eq!((video.start_angle_deg, video.end_angle_deg), (-90, 90));
    assert_eq!(video.step_millionths_deg, Some(5_000_000));
    assert_eq!((video.fps_index, video.target_noise_index), (2, 0));
    assert_eq!(video.axes, [1]);

    assert_eq!(file.settings.output, wild.sanitised());
    assert_eq!(named(&report, "settings.output.").len(), 22);
    assert_eq!(named(&report, "settings.output.still.").len(), 8);
    assert_eq!(named(&report, "settings.output.tilt_video.").len(), 14);
    for name in [
        "settings.output.tilt_video.filename_template",
        "settings.output.tilt_video.step_millionths_deg",
    ] {
        assert!(named(&report, name).contains(&name), "{name}");
    }
    assert_eq!(normalize(&mut file).names(), [] as [String; 0]);
}

#[test]
fn values_inside_their_limits_are_neither_changed_nor_named() {
    let lower = with_output(|output| {
        let still = &mut output.still;
        still.engine.ray.aa_taps = 1;
        still.size_preset = 0;
        still.custom_width = 16;
        still.sample_exponent = 3;
        still.bounces = 1;
        still.color_space_index = 0;
        still.target_noise_index = 0;
        let video = &mut output.tilt_video;
        video.engine.ray.aa_taps = 1;
        video.resolution_preset = 0;
        video.custom_width = 128;
        video.sample_exponent = 3;
        video.bounces = 1;
        video.color_space_index = 0;
        video.start_angle_deg = -90;
        video.end_angle_deg = -90;
        video.step_millionths_deg = Some(10_000);
        video.fps_index = 0;
        video.target_noise_index = 0;
    });
    let upper = with_output(|output| {
        let still = &mut output.still;
        still.engine.ray.aa_taps = 16;
        still.size_preset = 2;
        still.custom_width = 8192;
        still.custom_height = 8192;
        still.sample_exponent = 15;
        still.bounces = 128;
        still.color_space_index = 2;
        still.target_noise_index = 2;
        let video = &mut output.tilt_video;
        video.engine.ray.aa_taps = 16;
        video.resolution_preset = 12;
        video.custom_width = 8192;
        video.custom_height = 8192;
        video.sample_exponent = 15;
        video.bounces = 128;
        video.color_space_index = 2;
        video.start_angle_deg = 90;
        video.end_angle_deg = 90;
        video.step_millionths_deg = Some(5_000_000);
        video.fps_index = 2;
        video.axes = vec![0, 1, 2, 3];
        video.target_noise_index = 2;
    });
    // A step that only the key in hundredths holds is read, never corrected.
    let old_step = with_output(|output| {
        output.tilt_video.step_millionths_deg = None;
        output.tilt_video.step_in_hundredths = Some(900);
    });
    assert_eq!(
        old_step.settings.output.tilt_video.step_millionths(),
        5_000_000
    );
    for mut file in [lower, upper, old_step] {
        let before = file.settings.output.clone();
        let report = normalize(&mut file);
        assert_eq!(file.settings.output, before);
        assert_eq!(named(&report, "settings.output."), [] as [&str; 0]);
    }
}

/// A value changed past a limit, how to read it, the limit and the name it is reported by.
type PastLimit = (
    fn(&mut OutputSettings),
    fn(&OutputSettings) -> i64,
    i64,
    &'static str,
);

fn assert_limited(rows: &[PastLimit]) {
    for &(change, read, limited, name) in rows {
        let mut file = with_output(change);
        let report = normalize(&mut file);
        assert_eq!(read(&file.settings.output), limited, "{name}");
        assert_eq!(report.names(), [format!("settings.output.{name}")], "{name}");
    }
}

#[test]
fn just_past_a_limit_of_the_still_comes_back_to_it() {
    assert_limited(&[
        (
            |o| o.still.sample_exponent = 2,
            |o| o.still.sample_exponent.into(),
            3,
            "still.sample_exponent",
        ),
        (
            |o| o.still.sample_exponent = 16,
            |o| o.still.sample_exponent.into(),
            15,
            "still.sample_exponent",
        ),
        (
            |o| o.still.custom_width = 15,
            |o| o.still.custom_width.into(),
            16,
            "still.custom_width",
        ),
        (
            |o| o.still.custom_width = 8193,
            |o| o.still.custom_width.into(),
            8192,
            "still.custom_width",
        ),
        (
            |o| o.still.size_preset = 3,
            |o| o.still.size_preset.into(),
            2,
            "still.size_preset",
        ),
        (
            |o| o.still.bounces = 129,
            |o| o.still.bounces.into(),
            128,
            "still.bounces",
        ),
    ]);
}

#[test]
fn just_past_a_limit_of_the_video_comes_back_to_it() {
    assert_limited(&[
        (
            |o| o.tilt_video.bounces = 129,
            |o| o.tilt_video.bounces.into(),
            128,
            "tilt_video.bounces",
        ),
        (
            |o| o.tilt_video.custom_width = 127,
            |o| o.tilt_video.custom_width.into(),
            128,
            "tilt_video.custom_width",
        ),
        (
            |o| o.tilt_video.custom_width = 8193,
            |o| o.tilt_video.custom_width.into(),
            8192,
            "tilt_video.custom_width",
        ),
        (
            |o| o.tilt_video.start_angle_deg = -91,
            |o| o.tilt_video.start_angle_deg.into(),
            -90,
            "tilt_video.start_angle_deg",
        ),
        (
            |o| o.tilt_video.start_angle_deg = 91,
            |o| o.tilt_video.start_angle_deg.into(),
            90,
            "tilt_video.start_angle_deg",
        ),
        (
            |o| o.tilt_video.step_millionths_deg = Some(9_999),
            |o| o.tilt_video.step_millionths().into(),
            10_000,
            "tilt_video.step_millionths_deg",
        ),
        (
            |o| o.tilt_video.step_millionths_deg = Some(5_000_001),
            |o| o.tilt_video.step_millionths().into(),
            5_000_000,
            "tilt_video.step_millionths_deg",
        ),
        (
            |o| o.tilt_video.resolution_preset = 13,
            |o| o.tilt_video.resolution_preset.into(),
            12,
            "tilt_video.resolution_preset",
        ),
        (
            |o| o.tilt_video.sample_exponent = 2,
            |o| o.tilt_video.sample_exponent.into(),
            3,
            "tilt_video.sample_exponent",
        ),
        (
            |o| o.tilt_video.end_angle_deg = 91,
            |o| o.tilt_video.end_angle_deg.into(),
            90,
            "tilt_video.end_angle_deg",
        ),
    ]);
}

/// A user's copy of the first shipped lighting, called `name`.
fn user_lighting(name: &str) -> LightingPreset {
    let mut preset = built_in_presets().remove(0);
    preset.name = name.to_string();
    preset.flags.built_in = false;
    preset
}

/// The default file with `preset` as the lighting behind the shipped ones, and its index.
fn with_lighting(preset: LightingPreset) -> (SettingsFile, usize) {
    let mut file = SettingsFile::default();
    let index = file.presets.len();
    file.presets.push(preset);
    (file, index)
}

#[test]
fn a_saved_lighting_with_a_blank_map_path_has_no_map() {
    let mut file = SettingsFile::default();
    let first = file.presets.len();
    for (name, path) in [("A", " "), ("B", ""), ("C", "C:/hdr/a.hdr")] {
        let mut preset = user_lighting(name);
        preset.env_map_path = Some(path.to_string());
        file.presets.push(preset);
    }
    file.settings.env_map_path = " ".to_string();
    let report = normalize(&mut file);
    let paths: Vec<Option<&str>> = file.presets[first..]
        .iter()
        .map(|preset| preset.env_map_path.as_deref())
        .collect();
    assert_eq!(paths, [None, None, Some("C:/hdr/a.hdr")]);
    for (offset, changed) in [(0, true), (1, true), (2, false)] {
        let name = format!("presets[{}].env_map_path", first + offset);
        assert_eq!(report.names().contains(&name), changed, "{name}");
    }
    assert_eq!(file.settings.env_map_path, "");
    assert!(report.names().iter().any(|name| name == "settings.env_map_path"));

    let mut file = SettingsFile::default();
    file.settings.env_map_path = "C:/hdr/b.hdr".to_string();
    let report = normalize(&mut file);
    assert_eq!(file.settings.env_map_path, "C:/hdr/b.hdr");
    assert_eq!(report.names(), [] as [String; 0]);
}

#[test]
fn after_loading_a_saved_lighting_is_what_the_shared_rule_makes_of_it() {
    let mut preset = user_lighting("Wild");
    preset.light_yaw_deg = 725.0;
    preset.light_pitch_deg = 500.0;
    preset.exposure = f32::NAN;
    preset.surface_glare = 7.0;
    preset.head_shadow_deg = 90.0;
    preset.tray_reflection = -1.0;
    preset.env_map_yaw_deg = -30.0;
    preset.camera_yaw = Some(0.1);
    preset.camera_pitch = Some(0.2);
    preset.camera_pan = Some([f32::NAN, 0.5]);
    preset.stone_pose = Some([f32::INFINITY, 0.0, 0.0]);
    let (mut file, index) = with_lighting(preset);
    let report = normalize(&mut file);
    let preset = &file.presets[index];
    assert!((preset.light_yaw_deg - 5.0).abs() < 1e-3);
    assert_eq!(preset.light_pitch_deg, PITCH_RANGE_RAD.1.to_degrees());
    assert_eq!(preset.exposure, 1.0);
    assert_eq!(preset.surface_glare, 1.0);
    assert_eq!(preset.head_shadow_deg, 30.0);
    assert_eq!(preset.tray_reflection, 0.0);
    assert!((preset.env_map_yaw_deg - 330.0).abs() < 1e-3);
    assert_eq!(preset.camera_pan, None);
    assert_eq!(preset.stone_pose, None);
    assert_eq!(preset.values(), preset.values().sanitised());
    for field in [
        "light_yaw_deg",
        "light_pitch_deg",
        "exposure",
        "surface_glare",
        "head_shadow_deg",
        "tray_reflection",
        "env_map_yaw_deg",
        "camera_pan",
        "stone_pose",
    ] {
        let name = format!("presets[{index}].{field}");
        assert!(report.names().contains(&name), "{name}");
    }
}

#[test]
fn the_camera_of_a_saved_lighting_keeps_its_own_rules() {
    let good = DEFAULT_CAMERA_DISTANCE;
    for (yaw, distance, read_yaw, read_distance) in [
        (Some(7.0), 2.4, Some(7.0 - TAU), 2.4),
        (Some(f32::NAN), 2.4, None, 2.4),
        (None, 0.0, None, good),
        (None, f32::MAX, None, good),
        (None, -1.0, None, good),
        (None, 3.3, None, 3.3),
        (Some(3.0), f32::NAN, Some(3.0), good),
    ] {
        let mut preset = user_lighting("Camera");
        preset.camera_yaw = yaw;
        preset.camera_distance = distance;
        let (mut file, index) = with_lighting(preset);
        normalize(&mut file);
        let preset = &file.presets[index];
        match (preset.camera_yaw, read_yaw) {
            (Some(got), Some(want)) => assert!((got - want).abs() < 1e-5, "{yaw:?}: {got}"),
            (got, want) => assert_eq!(got, want, "{yaw:?}"),
        }
        assert_eq!(preset.camera_distance, read_distance, "{distance}");
    }
}

#[test]
fn the_lighting_of_the_program_takes_the_same_rule() {
    let mut file = SettingsFile::default();
    let s = &mut file.settings;
    s.light_yaw_deg = 725.0;
    s.light_pitch_deg = 500.0;
    s.exposure = f32::NAN;
    s.surface_glare = 7.0;
    s.head_shadow_deg = 90.0;
    s.tray_reflection = -1.0;
    s.env_map_yaw_deg = -30.0;
    s.env_map_path = " ".to_string();
    s.camera_pan = [f32::NAN, 0.5];
    s.camera_distance = f32::INFINITY;
    let before = lighting_values_from_app_settings(&file.settings);
    let report = normalize(&mut file);
    let s = &file.settings;
    assert_eq!(s.light_yaw_deg, before.light_yaw_deg);
    assert_eq!(s.light_pitch_deg, before.light_pitch_deg);
    assert_eq!(s.exposure, before.exposure);
    assert_eq!(s.surface_glare, before.surface_glare);
    assert_eq!(s.head_shadow_deg, before.head_shadow_deg);
    assert_eq!(s.tray_reflection, before.tray_reflection);
    assert_eq!(s.env_map_yaw_deg, before.env_map_yaw_deg);
    assert_eq!(s.env_map_path, before.env_map_path.unwrap_or_default());
    assert_eq!(s.camera_pan, [0.0, 0.5]);
    let bounds = orbit_distance_bounds(DEFAULT_MESH_BOUNDING_RADIUS);
    assert!((bounds.0..=bounds.1).contains(&s.camera_distance));
    assert!(report.names().iter().all(|name| name.starts_with("settings.")));
}

#[test]
fn a_record_that_only_claims_to_be_built_in_is_checked() {
    let mut preset = user_lighting("Shop");
    preset.flags.built_in = true;
    preset.exposure = f32::NAN;
    preset.light_pitch_deg = 500.0;
    let (mut file, index) = with_lighting(preset);
    let report = normalize(&mut file);
    let preset = &file.presets[index];
    assert_eq!(preset.exposure, 1.0);
    assert_eq!(preset.light_pitch_deg, PITCH_RANGE_RAD.1.to_degrees());
    assert!(!preset.flags.built_in);
    assert_eq!(
        named(&report, "presets["),
        [
            format!("presets[{index}].exposure"),
            format!("presets[{index}].light_pitch_deg"),
        ]
    );
}

#[test]
fn the_shipped_lightings_are_left_to_the_table() {
    let mut file = SettingsFile::default();
    let shipped = |file: &SettingsFile| {
        let preset = file.presets.iter().find(|preset| preset.name == "Light Tent");
        preset.map(|preset| (preset.exposure, preset.flags.built_in))
    };
    for preset in &mut file.presets {
        if preset.name == "Light Tent" {
            preset.exposure = 99.0;
        }
    }
    let report = normalize(&mut file);
    assert_eq!(shipped(&file), Some((99.0, true)));
    assert_eq!(named(&report, "presets["), [] as [&str; 0]);
    file.ensure_built_in_presets();
    assert_eq!(shipped(&file), Some((1.0, true)));
}

#[test]
fn an_ordinary_user_lighting_is_checked_too() {
    let mut file = SettingsFile::default();
    let first = file.presets.len();
    for name in ["Mine", "Light Tent"] {
        let mut preset = user_lighting(name);
        preset.exposure = 9.0;
        file.presets.push(preset);
    }
    let report = normalize(&mut file);
    for index in [first, first + 1] {
        let preset = &file.presets[index];
        assert_eq!(preset.exposure, EXPOSURE_RANGE.1);
        assert!(!preset.flags.built_in);
        let name = format!("presets[{index}].exposure");
        assert!(report.names().contains(&name), "{name}");
    }
}

#[test]
fn every_stored_interface_value_is_checked_when_it_is_read() {
    let mut file = SettingsFile::default();
    let s = &mut file.settings;
    s.faceting_machine.lap_radius_mm = -3.0;
    s.path_cache_disk_limit_gb = 0;
    s.editor_dock_width = f32::NAN;
    s.editor_inspector_height = -5.0;
    s.stone_folds_open = 0b1_0010;
    s.recent_native_files = (1..=11).map(|n| format!("/d/{n}.psdd")).collect();
    s.recent_native_files.push("/d//1.psdd".to_string());
    let report = normalize(&mut file);
    let s = &file.settings;
    assert_eq!(
        s.faceting_machine.lap_radius_mm,
        FacetingMachine::DEFAULT.lap_radius_mm
    );
    assert_eq!(s.path_cache_disk_limit_gb, 1);
    assert_eq!(s.editor_dock_width, DEFAULT_EDITOR_DOCK_WIDTH);
    assert_eq!(s.editor_inspector_height, DEFAULT_EDITOR_INSPECTOR_HEIGHT);
    assert_eq!(s.stone_folds_open, 0b0010);
    assert_eq!(s.recent_native_files.len(), 10);
    assert_eq!(s.recent_native_files[0], "/d/1.psdd");
    for field in [
        "faceting_machine",
        "path_cache_disk_limit_gb",
        "editor_dock_width",
        "editor_inspector_height",
        "recent_native_files",
    ] {
        let name = format!("settings.{field}");
        assert!(report.names().contains(&name), "{name}");
    }
    assert!(
        report
            .names()
            .iter()
            .all(|name| !name.contains("stone_folds_open"))
    );
    assert_eq!(normalize(&mut file).names(), [] as [String; 0]);
}

#[test]
fn usable_values_of_the_interface_are_left_alone() {
    for (value, read) in [
        (320.0, 320.0),
        (0.0, 640.0),
        (-0.0, 640.0),
        (f32::MIN_POSITIVE, f32::MIN_POSITIVE),
        (f32::INFINITY, 640.0),
        (f32::NAN, 640.0),
    ] {
        assert_eq!(usable_length(value, 640.0), read, "{value}");
    }
    let machine = FacetingMachineSetting {
        arm_offset_deg: 12.5,
        lap_radius_mm: 120.0,
        mast_distance_mm: 35.0,
        sweep_inner_mm: 50.0,
        sweep_outer_mm: 100.0,
    };
    let files = vec!["/a".to_string(), "/b".to_string(), "/c".to_string()];
    for (limit, read) in [(1, 1), (100_000, 100_000), (100_001, 100_000)] {
        let mut file = SettingsFile::default();
        assert_eq!(
            file.settings.path_cache_disk_limit_gb,
            DEFAULT_PATH_CACHE_DISK_LIMIT_GB
        );
        file.settings.path_cache_disk_limit_gb = limit;
        file.settings.stone_folds_open = 0b1111;
        file.settings.faceting_machine = machine;
        file.settings.recent_native_files.clone_from(&files);
        let report = normalize(&mut file);
        assert_eq!(file.settings.path_cache_disk_limit_gb, read);
        assert_eq!(file.settings.stone_folds_open, 0b1111);
        assert_eq!(file.settings.faceting_machine, machine);
        assert_eq!(file.settings.recent_native_files, files);
        let expected: &[&str] = if limit == read {
            &[]
        } else {
            &["settings.path_cache_disk_limit_gb"]
        };
        assert_eq!(report.names(), expected, "{limit}");
    }
}

#[test]
fn the_preferences_show_the_machine_in_force() {
    type Change = fn(&mut FacetingMachineSetting);
    type Read = fn(&FacetingMachineSetting) -> (f32, f32);
    let default_lap = FacetingMachine::DEFAULT.lap_radius_mm;
    let rows: [(Change, Read, (f32, f32)); 7] = [
        (
            |m| m.arm_offset_deg = f32::NAN,
            |m| (m.arm_offset_deg, 0.0),
            (0.0, 0.0),
        ),
        (
            |m| m.arm_offset_deg = 900.0,
            |m| (m.arm_offset_deg, 0.0),
            (360.0, 0.0),
        ),
        (
            |m| m.lap_radius_mm = -3.0,
            |m| (m.lap_radius_mm, 0.0),
            (default_lap, 0.0),
        ),
        (
            |m| m.lap_radius_mm = 0.0,
            |m| (m.lap_radius_mm, 0.0),
            (default_lap, 0.0),
        ),
        (
            |m| m.mast_distance_mm = f32::INFINITY,
            |m| (m.mast_distance_mm, 0.0),
            (0.0, 0.0),
        ),
        (
            |m| {
                m.sweep_inner_mm = 90.0;
                m.sweep_outer_mm = 10.0;
            },
            |m| (m.sweep_inner_mm, m.sweep_outer_mm),
            (10.0, 90.0),
        ),
        (
            |m| m.sweep_inner_mm = -5.0,
            |m| (m.sweep_inner_mm, 0.0),
            (0.0, 0.0),
        ),
    ];
    for (row, (change, read, expected)) in rows.into_iter().enumerate() {
        let mut file = SettingsFile::default();
        change(&mut file.settings.faceting_machine);
        normalize(&mut file);
        let stored = file.settings.faceting_machine;
        assert_eq!(
            stored,
            FacetingMachineSetting::from_machine(&stored.to_machine()),
            "row {row}"
        );
        assert_eq!(read(&stored), expected, "row {row}");
    }
}
