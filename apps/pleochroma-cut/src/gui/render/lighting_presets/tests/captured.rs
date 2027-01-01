//! What the Save button records from the live view, and what an applied lighting stores for
//! the map.

use super::{captured_preset, loaded_map};
use crate::{
    bridge::render_thread::RenderContext,
    settings::{
        LightingPreset as SavedPreset,
        model::{LightingValues, PresetFlags, PresetShadowFlags},
    },
};
use pleochroma::{
    optics::raytracer::LightingPreset,
    render_setup::{Backdrop, StonePose},
};

#[test]
fn a_saved_lighting_holds_what_the_live_view_shows() {
    let mut ctx = RenderContext {
        light_yaw: 100.0_f32.to_radians(),
        light_pitch: 40.0_f32.to_radians(),
        exposure: 1.5,
        lighting_preset: LightingPreset::RingLights,
        surface_glare: 0.25,
        backdrop: Backdrop::Black,
        head_shadow_deg: 4.0,
        tray_reflection: 0.3,
        env_map: Some(loaded_map()),
        env_map_source: Some("C:/hdr/a.hdr".into()),
        hdr_yaw: 125.0_f32.to_radians(),
        yaw: 0.1,
        pitch: 0.2,
        camera_roll: 0.3,
        camera_pan: [0.3, 0.1],
        distance: 3.0,
        stone_pose: StonePose::from_array([90.0, 30.0, 10.0]),
        ..RenderContext::default()
    };
    ctx.switches.stone_shadow = true;
    ctx.follows.hdr_follows_camera = true;

    let posed = captured_preset(&ctx, "Bench", true);
    let expected = SavedPreset {
        name: "Bench".to_string(),
        settings_identity: None,
        flags: PresetFlags::USER,
        light_yaw_deg: 100.0,
        light_pitch_deg: 40.0,
        exposure: 1.5,
        lighting_rig: LightingPreset::RingLights.label().to_string(),
        camera_distance: 3.0,
        camera_yaw: Some(0.1),
        camera_pitch: Some(0.2),
        camera_roll: Some(0.3),
        camera_pan: Some([0.3, 0.1]),
        stone_pose: Some([90.0, 30.0, 10.0]),
        env_map_path: Some("C:/hdr/a.hdr".to_string()),
        surface_glare: 0.25,
        backdrop: Backdrop::Black,
        head_shadow_deg: 4.0,
        shadow_flags: PresetShadowFlags {
            stone_shadow: true,
            env_map_follows_camera: true,
        },
        tray_reflection: 0.3,
        env_map_yaw_deg: 125.0,
    };
    assert_eq!(posed, expected);
    assert_eq!(posed.values().camera_distance, Some(3.0));

    let plain = captured_preset(&ctx, "Bench", false);
    let lighting = |preset: &SavedPreset| LightingValues {
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        camera_distance: None,
        ..preset.values()
    };
    assert_eq!(lighting(&plain), lighting(&expected));
    assert_eq!(plain.name, "Bench");
    assert_eq!(plain.flags, PresetFlags::USER);
    assert_eq!(plain.settings_identity, None);
    assert_eq!(plain.values().camera_pose(), None);
    assert_eq!(plain.camera_pan, None);
    assert_eq!(plain.stone_pose, None);
    assert_eq!(plain.values().camera_distance, None);
}

#[test]
fn a_view_without_extras_records_none() {
    // A path that was typed but never loaded: no map is in use.
    let ctx = RenderContext {
        env_map_source: Some("C:/hdr/typed.hdr".into()),
        ..RenderContext::default()
    };
    let preset = captured_preset(&ctx, "Plain", true);
    assert_eq!(preset.env_map_path, None);
    assert_eq!(preset.stone_pose, None, "the stone stands as designed");
    assert!(preset.values().camera_pose().is_some());
}

#[test]
fn applying_a_lighting_without_a_map_clears_the_stored_path_too() {
    let loaded = Ok(loaded_map());
    let failed = Err("missing".to_string());
    let rows = [
        (None, None, ""),
        (Some("C:/hdr/next.hdr"), Some(&loaded), "C:/hdr/next.hdr"),
        (Some("C:/hdr/next.hdr"), Some(&failed), "C:/hdr/last.hdr"),
    ];
    for (path, result, stored) in rows {
        let mut preset = crate::settings::model::built_in_presets().remove(0);
        preset.env_map_path = path.map(str::to_owned);
        let mut file = crate::settings::SettingsFile::default();
        file.settings.env_map_path = "C:/hdr/last.hdr".to_string();
        super::super::persist_preset_values(&mut file, &preset.values(), &preset, result);
        assert_eq!(file.settings.env_map_path, stored, "{path:?}");
    }
}
