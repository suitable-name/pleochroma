//! [`LightingValues`]: the one struct that carries every scene/lighting field.
//!
//! The struct, its JSON (`to_json` / `from_json`), its limits and its summary live in
//! `pleochroma_vault::model::design_lighting::values`, the record both apps share; this
//! module re-exports them and keeps the two conversions to and from the desktop's
//! [`AppSettings`].
//!
//! No dependency on Slint, the render thread or the GUI: pure data plus pure logic. The
//! pieces that need the render context or the GUI (`from_live`, the rig lookup, the disk
//! pin) are free functions in `gui::render::design_lighting::stored`.

pub use pleochroma_vault::model::design_lighting::values::*;

use super::app_settings::AppSettings;

/// The app's normal lighting, as the settings file holds it. No camera pose.
#[must_use]
pub fn lighting_values_from_app_settings(app: &AppSettings) -> LightingValues {
    LightingValues {
        version: FORMAT_VERSION,
        lighting_rig: app.lighting_rig.clone(),
        light_yaw_deg: app.light_yaw_deg,
        light_pitch_deg: app.light_pitch_deg,
        exposure: app.exposure,
        surface_glare: app.surface_glare,
        backdrop: app.backdrop,
        head_shadow_deg: app.head_shadow_deg,
        stone_shadow: app.lighting_flags.stone_shadow,
        tray_reflection: app.tray_reflection,
        env_map_path: (!app.env_map_path.is_empty()).then(|| app.env_map_path.clone()),
        env_map_yaw_deg: app.env_map_yaw_deg,
        env_map_follows_camera: app.lighting_flags.env_map_follows_camera,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        camera_distance: None,
    }
    .sanitised()
}

/// Writes `values` into the lighting fields of `app`.
///
/// The camera is not written: the persisted camera pose is the window's own state, not part
/// of the lighting, and the Stone Pose, which is stored with it, is left alone too.
pub fn write_lighting_into(values: &LightingValues, app: &mut AppSettings) {
    app.lighting_rig.clone_from(&values.lighting_rig);
    app.light_yaw_deg = values.light_yaw_deg;
    app.light_pitch_deg = values.light_pitch_deg;
    app.exposure = values.exposure;
    app.surface_glare = values.surface_glare;
    app.backdrop = values.backdrop;
    app.head_shadow_deg = values.head_shadow_deg;
    app.lighting_flags.stone_shadow = values.stone_shadow;
    app.tray_reflection = values.tray_reflection;
    app.env_map_path = values.env_map_path.clone().unwrap_or_default();
    app.env_map_yaw_deg = values.env_map_yaw_deg;
    app.lighting_flags.env_map_follows_camera = values.env_map_follows_camera;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{LightingPreset, PresetFlags};

    /// The shared record's built-in defaults hold the values the desktop's settings start
    /// from: both apps open with one set of lighting values.
    #[test]
    fn the_vault_default_is_the_app_default() {
        assert_eq!(
            LightingValues::default(),
            lighting_values_from_app_settings(&AppSettings::default())
        );
    }

    /// The Stone Shadow toggle survives the settings file, a saved lighting and a per-design
    /// lighting row, and writes back into the settings.
    #[test]
    fn stone_shadow_survives_global_saved_and_per_design_lighting() {
        let app = AppSettings {
            lighting_flags: crate::settings::model::switches::LightingSwitches {
                stone_shadow: true,
                ..Default::default()
            },
            ..AppSettings::default()
        };
        let restored: AppSettings =
            toml::from_str(&toml::to_string(&app).expect("write settings")).expect("read settings");
        let preset = LightingPreset::from_values(
            "Bench",
            &lighting_values_from_app_settings(&restored),
            PresetFlags::USER,
        );
        let row =
            LightingValues::from_json(&preset.values().to_json().expect("write design lighting"))
                .expect("read design lighting");
        let mut applied = AppSettings::default();
        write_lighting_into(&row, &mut applied);
        assert!(applied.lighting_flags.stone_shadow);
    }

    /// The Tray Reflection survives the settings file, a saved lighting and a per-design
    /// lighting row, writes back into the settings, and an off value adds no key to the row's
    /// JSON.
    #[test]
    fn tray_reflection_survives_global_saved_and_per_design_lighting() {
        let app = AppSettings {
            tray_reflection: 0.04,
            ..AppSettings::default()
        };
        let restored: AppSettings =
            toml::from_str(&toml::to_string(&app).expect("write settings")).expect("read settings");
        let preset = LightingPreset::from_values(
            "Bench",
            &lighting_values_from_app_settings(&restored),
            PresetFlags::USER,
        );
        let json = preset.values().to_json().expect("write design lighting");
        let row = LightingValues::from_json(&json).expect("read design lighting");
        let mut applied = AppSettings::default();
        write_lighting_into(&row, &mut applied);
        assert_eq!(applied.tray_reflection.to_bits(), 0.04f32.to_bits());
        let off = LightingValues::default().to_json().expect("serializes");
        assert!(!off.contains("tray_reflection"), "{off}");
    }

    /// The camera fields are not lighting: neither the app's own values nor writing values back
    /// touch the Stone Pose.
    #[test]
    fn the_stone_pose_is_not_lighting() {
        let mut app = AppSettings {
            stone_pose: [90.0, 30.0, 10.0],
            ..AppSettings::default()
        };
        assert_eq!(lighting_values_from_app_settings(&app).stone_pose, None);
        let values = LightingValues {
            camera_yaw: Some(0.25),
            camera_pitch: Some(0.75),
            stone_pose: Some([10.0, 20.0, 30.0]),
            ..LightingValues::default()
        };
        write_lighting_into(&values, &mut app);
        assert_eq!(app.stone_pose, [90.0, 30.0, 10.0]);
    }

    /// The map rotation and its camera switch survive the settings file, a saved lighting
    /// and a per-design row, write back, and the unturned default adds no key to the JSON.
    #[test]
    fn env_map_rotation_survives_global_saved_and_per_design_lighting() {
        let app = AppSettings {
            env_map_yaw_deg: 125.0,
            lighting_flags: crate::settings::model::switches::LightingSwitches {
                env_map_follows_camera: true,
                ..Default::default()
            },
            ..AppSettings::default()
        };
        let restored: AppSettings =
            toml::from_str(&toml::to_string(&app).expect("write settings")).expect("read settings");
        let preset = LightingPreset::from_values(
            "Bench",
            &lighting_values_from_app_settings(&restored),
            PresetFlags::USER,
        );
        let json = preset.values().to_json().expect("write design lighting");
        let row = LightingValues::from_json(&json).expect("read design lighting");
        let mut applied = AppSettings::default();
        write_lighting_into(&row, &mut applied);
        assert_eq!(applied.env_map_yaw_deg.to_bits(), 125.0f32.to_bits());
        assert!(applied.lighting_flags.env_map_follows_camera);
        let off = LightingValues::default().to_json().expect("serializes");
        assert!(!off.contains("env_map_yaw_deg"), "{off}");
        assert!(!off.contains("env_map_follows_camera"), "{off}");
    }
}
