//! What is stored for a design's lighting and the pure helpers around it.
//!
//! The stored value is the shared [`LightingValues`]
//! (`pleochroma_vault::model::design_lighting::values`, re-exported by
//! `settings::model::lighting_values`), the one struct every lighting surface uses. Its JSON,
//! its sanitising, its summary and the opening rules live in the vault; the parts that need
//! the render context or the GUI (reading the live view, the rig lookup, the settings-file
//! pin) are free functions here.

use crate::{
    bridge::render_thread::RenderContext,
    settings::{SettingsFile, model::lighting_values::write_lighting_into, persist::DiskOverride},
};
use pleochroma::optics::LightingPreset;
use pleochroma_vault::model::design_lighting::values::BROWSER_HDR_PREFIX;
use std::sync::Arc;

#[cfg(test)]
pub(super) use crate::settings::model::EXPOSURE_RANGE;
pub(super) use crate::settings::model::{FORMAT_VERSION, LightingValues, PITCH_RANGE_RAD};

// ---------------------------------------------------------------------------------------
// The stored values.
// ---------------------------------------------------------------------------------------

/// The lighting the live view shows right now. `env_map_path` is the HDR map in use,
/// which the render context holds only as decoded pixels (see [`env_path_for_capture`]).
/// The camera pose and the Stone Pose are not part of a design's lighting; a saved lighting
/// with a camera pose adds them.
pub(in crate::gui::render) fn from_live(
    ctx: &RenderContext,
    env_map_path: Option<String>,
) -> LightingValues {
    LightingValues {
        version: FORMAT_VERSION,
        lighting_rig: ctx.lighting_preset.label().to_string(),
        light_yaw_deg: round2(ctx.light_yaw.to_degrees()),
        light_pitch_deg: round2(ctx.light_pitch.to_degrees()),
        exposure: round2(ctx.exposure),
        surface_glare: ctx.surface_glare,
        backdrop: ctx.backdrop,
        head_shadow_deg: ctx.head_shadow_deg,
        stone_shadow: ctx.switches.stone_shadow,
        tray_reflection: ctx.tray_reflection,
        env_map_path,
        env_map_yaw_deg: round2(ctx.hdr_yaw.to_degrees()),
        env_map_follows_camera: ctx.follows.hdr_follows_camera,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        camera_distance: None,
    }
    .sanitised()
}

/// The rewrite that keeps `values` in the settings file whatever the light controls write
/// while a design's own lighting is showing, see [`SettingsPersister::set_disk_override`].
pub(super) fn disk_pin(values: &LightingValues) -> DiskOverride {
    let values = values.clone();
    Arc::new(move |file: &mut SettingsFile| {
        write_lighting_into(&values, &mut file.settings);
    })
}

/// The lighting rig `values` names, if this build has it.
pub(super) fn rig(values: &LightingValues) -> Option<LightingPreset> {
    known_rig(&values.lighting_rig)
}

fn round2(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

/// The lighting rig named `label`, or `None` when this build has no such rig.
///
/// `LightingPreset::from_label` falls back to the default (the light tent) for anything it
/// does not know, so on its own it cannot say a rig is gone. The light tent is accepted only
/// under its own label and the older one the parser migrates (`"Soft dome + ring lights"`).
pub(super) fn known_rig(label: &str) -> Option<LightingPreset> {
    let rig = LightingPreset::from_label(label);
    // A UV lamp is not a rig of a build without the `physical-color` feature.
    if rig.is_uv_lamp() && !crate::gui::optics::physics_state::PHYSICS_COLOR_UI {
        return None;
    }
    let is_tent_label = matches!(
        label,
        "Light tent + black cards" | "Soft dome + ring lights"
    );
    (rig != LightingPreset::LightTent || is_tent_label).then_some(rig)
}

/// The HDR map file to store for the live view: the file of the map in use, trimmed; `None`
/// without a map.
pub(super) fn env_path_for_capture(map_loaded: bool, path_text: &str) -> Option<String> {
    let path = path_text.trim();
    (map_loaded && !path.is_empty()).then(|| path.to_string())
}

/// The HDR map path to store when the live lighting is saved for a design: the map being
/// decoded for that lighting (`pending`) when a decode is on its way, since the Lighting tab
/// keeps showing the earlier map until it lands, and otherwise the map in use
/// ([`env_path_for_capture`]).
pub(super) fn env_path_to_store(
    pending: Option<&str>,
    map_loaded: bool,
    path_text: &str,
) -> Option<String> {
    pending
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .or_else(|| env_path_for_capture(map_loaded, path_text))
}

/// Where the HDR map a design's lighting names comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum EnvSource {
    /// The lighting names no map: the studio rig.
    Studio,
    /// The lighting names the map that is loaded already: its decoded pixels stay as they are.
    AlreadyLoaded,
    /// The lighting names a map that has to be read from this file and decoded.
    Decode(String),
    /// The lighting names a browser map ([`BROWSER_HDR_PREFIX`] and its hash), which lives
    /// in the browser only: it opens as a map this computer cannot find, never as a path.
    Missing(String),
    /// The cutter loaded or cleared a map by hand after the opening began, while the saved
    /// lighting was still being read: whatever is loaded stays, whatever the lighting names.
    ChosenByHand,
}

/// Decides where the map `wanted` (the saved lighting's path, if any) comes from, given the
/// path of the map in use now (`loaded`, see [`env_path_for_capture`]).
///
/// Decoding a large `.hdr` takes long enough to freeze the window, so a map that is loaded
/// already is never decoded again. Paths are compared as text: the same text, ignoring blanks
/// at the ends.
pub(super) fn env_source(wanted: Option<&str>, loaded: Option<&str>) -> EnvSource {
    match (wanted.map(str::trim), loaded.map(str::trim)) {
        (None, _) => EnvSource::Studio,
        (Some(wanted), Some(loaded)) if wanted == loaded => EnvSource::AlreadyLoaded,
        (Some(wanted), _) if wanted.starts_with(BROWSER_HDR_PREFIX) => {
            EnvSource::Missing(wanted.to_string())
        }
        (Some(wanted), _) => EnvSource::Decode(wanted.to_string()),
    }
}

/// [`env_source`], unless the cutter chose a map by hand since the opening began
/// (`chosen_since_open`, see `design_lighting::map_chosen_since_open`): the newest of the
/// cutter's own actions and the saved lighting's map is the one that stays, so the map the
/// lighting names (or its absence) must not replace what the cutter loaded or cleared while
/// the saved lighting was still being read from a busy library.
pub(super) fn env_source_for_opening(
    chosen_since_open: bool,
    wanted: Option<&str>,
    loaded: Option<&str>,
) -> EnvSource {
    if chosen_since_open {
        EnvSource::ChosenByHand
    } else {
        env_source(wanted, loaded)
    }
}

/// The error text for a map this computer does not have, the same wording the HDR reader
/// gives a path that is not there (`bridge::remote::hdr_asset`).
pub(super) fn missing_map_error(path: &str) -> String {
    format!("The HDR map {path} is missing.")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map chosen in the browser (`browser-hdr:<hash>`) is not a file on this computer: it
    /// opens as a missing map, never as a path to read or decode.
    #[test]
    fn a_browser_hdr_name_opens_as_a_missing_map() {
        let name = format!("{BROWSER_HDR_PREFIX}{}", "ab".repeat(32));
        assert_eq!(
            env_source_for_opening(false, Some(&name), Some("C:/hdr/studio.hdr")),
            EnvSource::Missing(name.clone())
        );
        assert_eq!(
            env_source_for_opening(false, Some(&name), None),
            EnvSource::Missing(name.clone())
        );
        assert_eq!(
            env_source_for_opening(true, Some(&name), None),
            EnvSource::ChosenByHand,
            "the cutter's own map still wins over a saved browser map"
        );
        assert_eq!(
            env_source_for_opening(false, Some("C:/hdr/studio.hdr"), None),
            EnvSource::Decode("C:/hdr/studio.hdr".to_string()),
            "a real path is still decoded as before"
        );
        let note = super::super::env_load_failed_note(&missing_map_error(&name));
        assert!(note.contains(&name), "{note}");
        assert!(note.contains("could not be loaded"), "{note}");
        assert!(note.contains("current environment is kept"), "{note}");
    }
}
