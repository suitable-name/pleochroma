//! [`LightingValues`]: the one struct that carries every scene/lighting field.
//!
//! The desktop's live state (`RenderContext`), `AppSettings` and named presets, and the
//! browser's index, all convert to and from it, so no surface can silently lack a field the
//! others carry. [`super::DesignLighting`] keeps the JSON text this module writes, keyed by
//! the design's UUID.
//!
//! No dependency on Slint, the render thread or the GUI: pure data plus pure logic. The
//! pieces that need the render context or the GUI (`from_live`, the rig lookup, the disk
//! pin) are free functions in the desktop's `gui::render::design_lighting::stored`, and the
//! conversions to and from `AppSettings` live in its `settings::model::lighting_values`.

use pleochroma::{
    optics::raytracer::{LightingPreset, MAX_CAMERA_PAN},
    render_setup::{Backdrop, StonePose},
};
use serde::{Deserialize, Serialize};

/// The stored format version. Raise it only when a field changes meaning; a new optional
/// field does not need it (an older build ignores keys it does not know).
pub const FORMAT_VERSION: u32 = 1;

/// The light's elevation limits in radians: the ones the live light controls use.
pub const PITCH_RANGE_RAD: (f32, f32) = (0.15, 1.55);

/// The exposure limits: the ones the live exposure slider uses.
pub const EXPOSURE_RANGE: (f32, f32) = (0.2, 5.0);

/// The prefix of an HDR map chosen in the browser.
///
/// `env_map_path` then holds `browser-hdr:<sha256 of the map>`, the map living only in that
/// browser. Another app reads such a name as a map it does not have, never as a path on its
/// own computer.
pub const BROWSER_HDR_PREFIX: &str = "browser-hdr:";

/// The built-in lighting defaults every app starts from, as a [`LightingValues`] row.
/// The desktop's `AppSettings::default()` holds these same values; a desktop test pins
/// that the two agree.
const DEFAULT_LIGHTING_RIG: &str = "Light tent + black cards";
/// Default light yaw in degrees.
const DEFAULT_LIGHT_YAW_DEG: f32 = 48.0;
/// Default light pitch in degrees: a near-overhead key.
const DEFAULT_LIGHT_PITCH_DEG: f32 = 72.0;
/// Default exposure multiplier.
const DEFAULT_EXPOSURE: f32 = 1.0;

/// Default head shadow for new settings: `16.0` degrees, a head about 30 cm away.
pub const DEFAULT_HEAD_SHADOW_DEG: f32 = 16.0;

/// Upper end of the head-shadow slider and of a loaded value, in degrees.
const MAX_HEAD_SHADOW_DEG: f32 = 30.0;

/// Default surface glare for new settings: `1.0`, the unscaled render.
pub const DEFAULT_SURFACE_GLARE: f32 = 1.0;

/// `value` limited to `0.0..=30.0` (`0.0` is off); NaN means the default `16.0`.
#[must_use]
pub const fn clamp_head_shadow_deg(value: f32) -> f32 {
    if value.is_nan() {
        DEFAULT_HEAD_SHADOW_DEG
    } else if value >= MAX_HEAD_SHADOW_DEG {
        MAX_HEAD_SHADOW_DEG
    } else if value > 0.0 {
        value
    } else {
        0.0
    }
}

/// `value` limited to `0.0..=1.0`; NaN means the default `1.0`.
#[must_use]
pub const fn clamp_surface_glare(value: f32) -> f32 {
    if value.is_nan() || value >= 1.0 {
        DEFAULT_SURFACE_GLARE
    } else if value > 0.0 {
        value
    } else {
        0.0
    }
}

/// `value` limited to `0.0..=1.0`.
///
/// Anything that is not above zero (NaN, `-0.0`, negatives) is off and reads as `+0.0`, so
/// an off value is always the same bits; `+inf` is `1.0`, like the core tray mirror's own
/// limit.
#[must_use]
pub const fn clamp_tray_reflection(value: f32) -> f32 {
    if value > 0.0 { value.min(1.0) } else { 0.0 }
}

/// `pan` as every renderer takes it.
///
/// Each component is inside `-MAX_CAMERA_PAN..=MAX_CAMERA_PAN`, and a component that is not
/// a number is centred (`0.0`). A pan already inside comes back bit for bit.
#[must_use]
pub const fn clamp_camera_pan(pan: [f32; 2]) -> [f32; 2] {
    [clamp_pan_component(pan[0]), clamp_pan_component(pan[1])]
}

/// One component of [`clamp_camera_pan`].
const fn clamp_pan_component(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-MAX_CAMERA_PAN, MAX_CAMERA_PAN)
    } else {
        0.0
    }
}

const fn format_version() -> u32 {
    FORMAT_VERSION
}

const fn full_glare() -> f32 {
    DEFAULT_SURFACE_GLARE
}

const fn default_head_shadow() -> f32 {
    DEFAULT_HEAD_SHADOW_DEG
}

/// Serde `skip_serializing_if` helper: a value at its type's default (an off reflectance, an
/// unturned map yaw) is left out of the stored text.
fn is_default_value<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Every scene/lighting field, as one value.
///
/// Every field has a serde default, so a row that lacks a field (a design's stored lighting
/// without a head shadow, say) loads with the current default for it, and keys a newer build
/// added are ignored. The camera pose is left out of the serialised form when absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightingValues {
    /// The format this row was written in, see [`FORMAT_VERSION`].
    #[serde(default = "format_version")]
    pub version: u32,
    /// The lighting rig's label, as `LightingPreset::label` writes it.
    pub lighting_rig: String,
    /// Light yaw in degrees, `0..360`.
    pub light_yaw_deg: f32,
    /// Light pitch (elevation) in degrees.
    pub light_pitch_deg: f32,
    /// Exposure multiplier.
    pub exposure: f32,
    /// Scale of the white mirror image of the light on the table, `0.0..=1.0`.
    #[serde(default = "full_glare")]
    pub surface_glare: f32,
    /// The lit tray the stone lies on (resolved at this lighting's own rig and pose).
    #[serde(default)]
    pub backdrop: Backdrop,
    /// Head-shadow radius in degrees, `0.0..=30.0` (`0.0` is off).
    #[serde(default = "default_head_shadow")]
    pub head_shadow_deg: f32,
    /// Whether the stone casts its spectral shadow onto the backdrop paper.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stone_shadow: bool,
    /// Head-on reflectance of the glossy tray under the stone, `0.0..=1.0` (`0.0` is off).
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub tray_reflection: f32,
    /// The HDR environment map in use, if any. `None` means the studio rig; a browser map is
    /// named [`BROWSER_HDR_PREFIX`] followed by its hash.
    #[serde(default)]
    pub env_map_path: Option<String>,
    /// Yaw of the HDR map in degrees, `0..360` (`0.0` is the map as loaded).
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub env_map_yaw_deg: f32,
    /// Whether the HDR map turns with the camera.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub env_map_follows_camera: bool,
    /// Camera yaw in radians, if a pose is carried (always together with
    /// [`Self::camera_pitch`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_yaw: Option<f32>,
    /// Camera pitch in radians, if a pose is carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_pitch: Option<f32>,
    /// Clockwise image-plane roll in radians. An older recorded camera pose uses zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_roll: Option<f32>,
    /// Where the stone sits in the picture, `[x, y]` in image half-heights (x right, y up, in
    /// the picture's axes). An older recorded camera pose is centred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_pan: Option<[f32; 2]>,
    /// The Stone Pose `[tilt, turn, spin]` in degrees, if carried. It is written only together
    /// with a camera pose; a pose without it stands the stone as designed. See
    /// [`Self::pose_stone_pose`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stone_pose: Option<[f32; 3]>,
    /// Camera distance from the stone, if carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_distance: Option<f32>,
}

impl Default for LightingValues {
    /// The built-in lighting defaults: what the desktop's `AppSettings::default()` holds.
    fn default() -> Self {
        Self {
            version: FORMAT_VERSION,
            lighting_rig: DEFAULT_LIGHTING_RIG.to_string(),
            light_yaw_deg: DEFAULT_LIGHT_YAW_DEG,
            light_pitch_deg: DEFAULT_LIGHT_PITCH_DEG,
            exposure: DEFAULT_EXPOSURE,
            surface_glare: DEFAULT_SURFACE_GLARE,
            backdrop: Backdrop::default(),
            head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
            stone_shadow: false,
            tray_reflection: 0.0,
            env_map_path: None,
            env_map_yaw_deg: 0.0,
            env_map_follows_camera: false,
            camera_yaw: None,
            camera_pitch: None,
            camera_roll: None,
            camera_pan: None,
            stone_pose: None,
            camera_distance: None,
        }
        .sanitised()
    }
}

impl LightingValues {
    /// Reads a stored row, limiting every value the way the live controls do.
    ///
    /// # Errors
    ///
    /// The parser's message when `text` is not the stored format (the rig is required).
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(text)
            .map(Self::sanitised)
            .map_err(|err| err.to_string())
    }

    /// The row as JSON text.
    ///
    /// # Errors
    ///
    /// The serialiser's message (practically unreachable for this plain struct).
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|err| err.to_string())
    }

    /// These values with each one inside the range the live controls allow, and anything
    /// that is not a number replaced by the app's default. A hand-edited or damaged row
    /// then still shows something sensible instead of feeding NaN to the tracer.
    #[must_use]
    pub fn sanitised(mut self) -> Self {
        self.light_yaw_deg = finite_or(self.light_yaw_deg, DEFAULT_LIGHT_YAW_DEG).rem_euclid(360.0);
        self.light_pitch_deg =
            clamp_pitch_deg(finite_or(self.light_pitch_deg, DEFAULT_LIGHT_PITCH_DEG));
        self.exposure =
            finite_or(self.exposure, DEFAULT_EXPOSURE).clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1);
        self.surface_glare = clamp_surface_glare(self.surface_glare);
        self.head_shadow_deg = clamp_head_shadow_deg(self.head_shadow_deg);
        self.tray_reflection = clamp_tray_reflection(self.tray_reflection);
        self.env_map_path = self.env_map_path.filter(|path| !path.trim().is_empty());
        // Adding `0.0` turns a negative zero into the positive one the settings skip.
        self.env_map_yaw_deg = finite_or(self.env_map_yaw_deg, 0.0).rem_euclid(360.0) + 0.0;
        self.camera_yaw = self.camera_yaw.filter(|v| v.is_finite());
        self.camera_pitch = self.camera_pitch.filter(|v| v.is_finite());
        self.camera_roll = self.camera_roll.filter(|v| v.is_finite());
        self.camera_pan = self
            .camera_pan
            .filter(|pan| pan.iter().all(|v| v.is_finite()))
            .map(clamp_camera_pan);
        self.stone_pose = self
            .stone_pose
            .filter(|pose| pose.iter().all(|v| v.is_finite()))
            .map(|pose| StonePose::from_array(pose).to_array());
        self.camera_distance = self.camera_distance.filter(|v| v.is_finite() && *v > 0.0);
        self
    }

    /// One plain sentence about the lighting, for the Lighting tab.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut text = format!(
            "{}, light {:.0}° around and {:.0}° up, exposure {:.2}x",
            LightingPreset::from_label(&self.lighting_rig).title(),
            self.light_yaw_deg,
            self.light_pitch_deg,
            self.exposure
        );
        if self.env_map_path.is_some() {
            text.push_str(", with an HDR map");
        } else {
            // An HDR map ignores both; the built-in rigs use them.
            text = format!(
                "{text}, glare {:.0} %, head shadow {:.0}°",
                self.surface_glare * 100.0,
                self.head_shadow_deg
            );
        }
        text.push('.');
        text
    }

    /// A complete recorded camera orientation. Older poses without roll retain
    /// their original unrolled view; lighting-only values carry no orientation.
    #[must_use]
    pub const fn camera_pose(&self) -> Option<(f32, f32, f32)> {
        match (self.camera_yaw, self.camera_pitch) {
            (Some(yaw), Some(pitch)) => {
                let roll = match self.camera_roll {
                    Some(roll) if roll.is_finite() => roll,
                    _ => 0.0,
                };
                Some((yaw, pitch, roll))
            }
            _ => None,
        }
    }

    /// The pan that goes with [`Self::camera_pose`]: the recorded one, or centred for an older
    /// pose without one. Lighting-only values carry none, so applying them keeps the camera.
    #[must_use]
    pub const fn pose_pan(&self) -> Option<[f32; 2]> {
        if self.camera_pose().is_none() {
            return None;
        }
        Some(match self.camera_pan {
            Some(pan) if pan[0].is_finite() && pan[1].is_finite() => pan,
            _ => [0.0, 0.0],
        })
    }

    /// The Stone Pose that goes with [`Self::camera_pose`]: the recorded one, or the stone as
    /// designed (`[0.0, 0.0, 0.0]`) for a pose recorded without one. Lighting-only values carry
    /// none (`None`), so applying them keeps the current Stone Pose. The returned array is the
    /// stored one; the caller limits it with `StonePose::from_array`.
    #[must_use]
    pub const fn pose_stone_pose(&self) -> Option<[f32; 3]> {
        if self.camera_pose().is_none() {
            return None;
        }
        Some(match self.stone_pose {
            Some(pose) if pose[0].is_finite() && pose[1].is_finite() && pose[2].is_finite() => pose,
            _ => [0.0, 0.0, 0.0],
        })
    }

    /// The Stone Pose that stands after applying these values to a view whose current pose is
    /// `current`: the values' own pose when they carry a camera pose (identity when that pose
    /// records none), `current` when they are lighting-only.
    #[must_use]
    pub const fn stone_pose_after_apply(&self, current: [f32; 3]) -> [f32; 3] {
        match self.pose_stone_pose() {
            Some(pose) => pose,
            None => current,
        }
    }

    /// The Stone Pose to store with a camera pose saved from a view posed `pose`: `None` for the
    /// stone as designed (the stored row then reads exactly as before), the pose otherwise.
    #[must_use]
    pub fn recorded_stone_pose(pose: [f32; 3]) -> Option<[f32; 3]> {
        let pose = StonePose::from_array(pose);
        (!pose.is_identity()).then_some(pose.to_array())
    }
}

const fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

/// `degrees` limited to the elevation range, left exactly as it is when it already fits.
const fn clamp_pitch_deg(degrees: f32) -> f32 {
    degrees.clamp(
        PITCH_RANGE_RAD.0.to_degrees(),
        PITCH_RANGE_RAD.1.to_degrees(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row holds every lighting field as one value: a browser-chosen HDR map name survives
    /// the shared JSON, and the name is a name (the prefix and a hash), never a file path.
    #[test]
    fn a_browser_hdr_name_round_trips_and_is_not_a_path() {
        let name = format!("{BROWSER_HDR_PREFIX}{}", "0a".repeat(32));
        let values = LightingValues {
            env_map_path: Some(name.clone()),
            ..LightingValues::default()
        };
        let json = values.to_json().expect("serialises");
        let back = LightingValues::from_json(&json).expect("loads");
        assert_eq!(back.env_map_path.as_deref(), Some(name.as_str()));
        let kept = back.env_map_path.as_deref().expect("kept");
        assert!(kept.starts_with(BROWSER_HDR_PREFIX), "{kept}");
        assert!(!kept.contains(['/', '\\']), "{kept}");
        assert!(std::path::Path::new(kept).is_relative(), "{kept}");
    }

    /// The reflection is limited to `0..=1` and a damaged value reads as off.
    #[test]
    fn tray_reflection_is_limited_and_damage_reads_as_off() {
        let wild = LightingValues {
            tray_reflection: 7.0,
            ..LightingValues::default()
        }
        .sanitised();
        assert_eq!(wild.tray_reflection.to_bits(), 1.0f32.to_bits());
        let damaged = LightingValues {
            tray_reflection: f32::NAN,
            ..LightingValues::default()
        }
        .sanitised();
        assert_eq!(damaged.tray_reflection.to_bits(), 0.0f32.to_bits());
    }

    /// A row without a head shadow reads the current default for it.
    #[test]
    fn a_row_without_a_head_shadow_reads_the_default() {
        let json = r#"{"lighting_rig":"ISO hemisphere","light_yaw_deg":10.0,
                       "light_pitch_deg":30.0,"exposure":1.0}"#;
        let values = LightingValues::from_json(json).expect("loads");
        assert_eq!(
            values.head_shadow_deg.to_bits(),
            DEFAULT_HEAD_SHADOW_DEG.to_bits()
        );
        assert_eq!(values.camera_yaw, None);
    }

    /// The camera pose never reaches the stored JSON unless it is carried.
    #[test]
    fn an_absent_camera_pose_is_not_serialised() {
        let json = LightingValues::default().to_json().expect("serialises");
        assert!(!json.contains("camera"), "{json}");
        assert!(json.contains("head_shadow_deg"), "{json}");
    }

    /// A row with only the rig, the light, the exposure and a map reads glare, backdrop and head
    /// shadow at their defaults.
    #[test]
    fn the_oldest_row_reads_every_newer_field_at_its_default() {
        let json = r#"{"lighting_rig":"Gem Studio Ring Lights","light_yaw_deg":48.0,
                       "light_pitch_deg":54.0,"exposure":1.0,
                       "env_map_path":"C:/env/studio.hdr"}"#;
        let values = LightingValues::from_json(json).expect("loads");
        assert_eq!(values.version, FORMAT_VERSION);
        assert!(!values.stone_shadow);
        assert_eq!(values.tray_reflection.to_bits(), 0.0f32.to_bits());
        assert_eq!(
            values.surface_glare.to_bits(),
            DEFAULT_SURFACE_GLARE.to_bits()
        );
        assert_eq!(values.backdrop, Backdrop::default());
        assert_eq!(
            values.head_shadow_deg.to_bits(),
            DEFAULT_HEAD_SHADOW_DEG.to_bits()
        );
        assert_eq!(values.env_map_path.as_deref(), Some("C:/env/studio.hdr"));
        assert_eq!((values.camera_yaw, values.camera_pitch), (None, None));
    }

    /// A row written by this build reads back as itself, and the keys a newer build might
    /// add are ignored rather than refused.
    #[test]
    fn a_row_round_trips_and_ignores_keys_it_does_not_know() {
        let values = LightingValues {
            surface_glare: 0.5,
            backdrop: Backdrop::White,
            head_shadow_deg: 8.0,
            stone_shadow: true,
            tray_reflection: 0.5,
            camera_yaw: Some(0.25),
            camera_pitch: Some(0.75),
            camera_roll: Some(1.5),
            camera_pan: Some([0.25, -0.5]),
            camera_distance: Some(2.5),
            ..LightingValues::default()
        };
        let json = values.to_json().expect("serialises");
        assert_eq!(LightingValues::from_json(&json), Ok(values.clone()));
        let newer = json.replacen('{', r#"{"a_future_field":[1,2,3],"#, 1);
        assert_eq!(LightingValues::from_json(&newer), Ok(values));
    }

    /// A recorded view brings its pan, an older recorded view without one centres the stone,
    /// and lighting-only values carry no pan, so applying them keeps the camera.
    #[test]
    fn the_pan_goes_with_the_recorded_pose_and_an_older_pose_is_centred() {
        let panned = LightingValues {
            camera_yaw: Some(0.25),
            camera_pitch: Some(0.75),
            camera_pan: Some([0.4, -0.3]),
            ..LightingValues::default()
        };
        assert_eq!(panned.pose_pan(), Some([0.4, -0.3]));

        let older = r#"{"lighting_rig":"ISO hemisphere","light_yaw_deg":10.0,
                        "light_pitch_deg":30.0,"exposure":1.0,
                        "camera_yaw":0.25,"camera_pitch":0.75,"camera_roll":0.5}"#;
        let older = LightingValues::from_json(older).expect("loads");
        assert_eq!(older.camera_pan, None);
        assert_eq!(older.pose_pan(), Some([0.0, 0.0]));

        let lighting_only = LightingValues {
            camera_pan: Some([0.4, -0.3]),
            ..LightingValues::default()
        };
        assert_eq!(lighting_only.pose_pan(), None);
        let json = LightingValues::default().to_json().expect("serialises");
        assert!(!json.contains("camera_pan"), "{json}");
    }

    /// A damaged pan reads as none (the recorded pose is then centred) and one beyond what a
    /// renderer takes is limited to it.
    #[test]
    fn a_damaged_pan_reads_as_none_and_a_wild_one_is_limited() {
        let pose = |pan| {
            LightingValues {
                camera_yaw: Some(0.25),
                camera_pitch: Some(0.75),
                camera_pan: Some(pan),
                ..LightingValues::default()
            }
            .sanitised()
        };
        let damaged = pose([f32::NAN, 0.5]);
        assert_eq!(damaged.camera_pan, None);
        assert_eq!(damaged.pose_pan(), Some([0.0, 0.0]));
        let max = MAX_CAMERA_PAN;
        assert_eq!(pose([40.0, -0.5]).camera_pan, Some([max, -0.5]));
    }

    /// The Stone Pose goes with the recorded camera pose only: lighting-only values carry none
    /// (the current pose stands), a pose recorded without one stands the stone as designed.
    #[test]
    fn the_stone_pose_goes_with_the_recorded_camera_pose() {
        let posed = LightingValues {
            camera_yaw: Some(0.25),
            camera_pitch: Some(0.75),
            stone_pose: Some([90.0, 30.0, 10.0]),
            ..LightingValues::default()
        };
        assert_eq!(posed.pose_stone_pose(), Some([90.0, 30.0, 10.0]));
        assert_eq!(
            posed.stone_pose_after_apply([5.0, 5.0, 5.0]),
            [90.0, 30.0, 10.0]
        );

        // Rule 2: a camera pose without a stone pose sets the stone as designed.
        let unposed = LightingValues {
            stone_pose: None,
            ..posed.clone()
        };
        assert_eq!(unposed.pose_stone_pose(), Some([0.0, 0.0, 0.0]));
        assert_eq!(
            unposed.stone_pose_after_apply([90.0, 30.0, 10.0]),
            [0.0, 0.0, 0.0]
        );

        // Rule 1: values without a camera pose keep the current stone pose.
        let lighting_only = LightingValues {
            camera_yaw: None,
            camera_pitch: None,
            ..posed
        };
        assert_eq!(lighting_only.pose_stone_pose(), None);
        assert_eq!(
            lighting_only.stone_pose_after_apply([90.0, 30.0, 10.0]),
            [90.0, 30.0, 10.0]
        );
    }

    /// The pose is serialised only when carried, survives the stored JSON, is limited like the
    /// sliders, and a damaged one reads as none (identity with a camera pose).
    #[test]
    fn the_stone_pose_round_trips_is_limited_and_is_omitted_when_absent() {
        let json = LightingValues::default().to_json().expect("serialises");
        assert!(!json.contains("stone_pose"), "{json}");

        let values = LightingValues {
            camera_yaw: Some(0.25),
            camera_pitch: Some(0.75),
            stone_pose: Some([90.0, 30.0, 10.0]),
            ..LightingValues::default()
        };
        let json = values.to_json().expect("serialises");
        assert!(json.contains("stone_pose"), "{json}");
        assert_eq!(LightingValues::from_json(&json), Ok(values));

        let pose = |stone_pose| {
            LightingValues {
                camera_yaw: Some(0.25),
                camera_pitch: Some(0.75),
                stone_pose: Some(stone_pose),
                ..LightingValues::default()
            }
            .sanitised()
        };
        assert_eq!(
            pose([400.0, 370.0, -10.0]).stone_pose,
            Some([180.0, 10.0, 350.0])
        );
        let damaged = pose([f32::NAN, 0.0, 0.0]);
        assert_eq!(damaged.stone_pose, None);
        assert_eq!(damaged.pose_stone_pose(), Some([0.0, 0.0, 0.0]));
    }

    /// Only a posed stone is recorded with a saved view, so an unposed save reads as before.
    #[test]
    fn only_a_posed_stone_is_recorded_with_a_saved_view() {
        assert_eq!(LightingValues::recorded_stone_pose([0.0, 0.0, 0.0]), None);
        assert_eq!(
            LightingValues::recorded_stone_pose([90.0, 30.0, 0.0]),
            Some([90.0, 30.0, 0.0])
        );
    }

    /// The yaw wraps into `0..360` and a damaged value reads as the unturned map.
    #[test]
    fn env_map_yaw_wraps_and_damage_reads_as_unturned() {
        let wrapped = LightingValues {
            env_map_yaw_deg: -90.0,
            ..LightingValues::default()
        }
        .sanitised();
        assert_eq!(wrapped.env_map_yaw_deg.to_bits(), 270.0f32.to_bits());
        let damaged = LightingValues {
            env_map_yaw_deg: f32::NAN,
            ..LightingValues::default()
        }
        .sanitised();
        assert_eq!(damaged.env_map_yaw_deg.to_bits(), 0.0f32.to_bits());
        // `-0.0` is not reachable: it reads as `+0.0`.
        let negative_zero = LightingValues {
            env_map_yaw_deg: -0.0,
            ..LightingValues::default()
        }
        .sanitised();
        assert_eq!(negative_zero.env_map_yaw_deg.to_bits(), 0);
    }

    /// The head shadow is limited like the slider.
    #[test]
    fn the_head_shadow_is_limited_like_the_slider() {
        let wild = LightingValues {
            head_shadow_deg: 80.0,
            ..LightingValues::default()
        }
        .sanitised();
        assert_eq!(wild.head_shadow_deg.to_bits(), 30.0f32.to_bits());
    }
}
