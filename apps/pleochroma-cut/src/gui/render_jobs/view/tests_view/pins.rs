//! The one disk pin of a job view, and the settings it keeps.

use crate::{
    gui::render::design_lighting::{ViewPins, job_view_pin},
    settings::{
        SettingsFile,
        model::{AppSettings, QualityPreset, lighting_values_from_app_settings},
    },
};

/// The one disk pin writes the normal lighting and every pinned field over whatever the controls
/// wrote during the view: a camera field, the material and the whole live quality, not only the
/// lighting.
#[test]
fn the_one_disk_pin_keeps_the_lighting_the_camera_and_the_material_out_of_the_file() {
    let mut app = AppSettings {
        camera_yaw: 0.4,
        camera_pitch: 0.9,
        camera_roll: 0.1,
        camera_pan: [0.2, 0.1],
        camera_distance: 3.3,
        stone_pose: [10.0, 20.0, 30.0],
        selected_material: "Ruby".to_owned(),
        exposure: 1.5,
        light_yaw_deg: 100.0,
        ..AppSettings::default()
    };
    app.select_quality_preset(QualityPreset::Draft);
    let normal = lighting_values_from_app_settings(&app);
    let pin = job_view_pin(&normal, &ViewPins::of(&app));

    // What the controls and the handlers wrote while the job's view showed.
    let mut written_flags = app.stone_flags;
    written_flags.girdle_frosted = true;
    let mut written = AppSettings {
        camera_yaw: 2.0,
        camera_pitch: 0.2,
        camera_roll: 0.0,
        camera_pan: [0.0, 0.0],
        camera_distance: 9.0,
        stone_pose: [0.0, 0.0, 0.0],
        selected_material: "Diamond".to_owned(),
        stone_flags: written_flags,
        stone_width_mm: 11.0,
        edge_rounding_radius: 0.02,
        exposure: 3.0,
        light_yaw_deg: 10.0,
        ..app.clone()
    };
    written.select_quality_preset(QualityPreset::High);
    let mut file = SettingsFile {
        settings: written,
        ..SettingsFile::default()
    };
    pin(&mut file);
    let kept = &file.settings;
    assert_eq!(kept.camera_yaw.to_bits(), 0.4f32.to_bits());
    assert_eq!(kept.camera_distance.to_bits(), 3.3f32.to_bits());
    assert_eq!(kept.camera_pan, [0.2, 0.1]);
    assert_eq!(kept.stone_pose, [10.0, 20.0, 30.0]);
    assert_eq!(kept.selected_material, "Ruby");
    assert_eq!(kept.target_samples, 64);
    assert_eq!((kept.render_width, kept.render_height), (640, 480));
    assert_eq!(kept.max_bounces, 12);
    assert_eq!(kept.quality_preset, QualityPreset::Draft);
    assert_eq!(kept.quality_preset_shown(), QualityPreset::Draft);
    assert!(!kept.stone_flags.girdle_frosted);
    assert_eq!(kept.stone_width_mm.to_bits(), app.stone_width_mm.to_bits());
    assert_eq!(
        kept.edge_rounding_radius.to_bits(),
        app.edge_rounding_radius.to_bits()
    );
    assert_eq!(kept.exposure.to_bits(), 1.5f32.to_bits());
    assert_eq!(kept.light_yaw_deg.to_bits(), 100.0f32.to_bits());
}

/// The pins keep the settings of the first Load: a pin made later from other settings is another
/// pin, and the first one still writes the first values.
#[test]
fn a_pin_keeps_the_settings_it_was_made_from() {
    let first = AppSettings {
        camera_yaw: 0.4,
        ..AppSettings::default()
    };
    let pins = ViewPins::of(&first);
    let later = AppSettings {
        camera_yaw: 3.0,
        ..AppSettings::default()
    };
    let mut written = later;
    pins.write_into(&mut written);
    assert_eq!(written.camera_yaw.to_bits(), 0.4f32.to_bits());
}
