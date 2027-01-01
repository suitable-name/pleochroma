//! The saved lighting the tests of this module start from.

use crate::settings::{
    LightingPreset as SavedLightingPreset,
    model::{Backdrop, PresetFlags, PresetShadowFlags},
};

/// A lighting without a camera pose that names `map`; a test changes the fields it is about.
pub(super) fn preset(name: &str, map: Option<&str>, flags: PresetFlags) -> SavedLightingPreset {
    SavedLightingPreset {
        name: name.to_string(),
        settings_identity: None,
        flags,
        light_yaw_deg: 10.0,
        light_pitch_deg: 20.0,
        exposure: 0.8,
        lighting_rig: "Gem Studio Ring Lights".to_string(),
        camera_distance: 2.0,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: map.map(str::to_string),
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: Backdrop::default(),
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::OFF,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

/// The flags of a saved lighting offered for export.
pub(super) fn usable() -> PresetFlags {
    PresetFlags {
        export_usable: true,
        ..PresetFlags::USER
    }
}
