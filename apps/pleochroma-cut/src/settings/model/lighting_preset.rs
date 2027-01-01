//! [`LightingPreset`]: a named, user-saveable snapshot of a full viewport "view" --
//! lighting rig plus camera pose -- plus the built-in presets shipped with the app.

use super::{
    app_settings::{Backdrop, DEFAULT_CAMERA_DISTANCE},
    head_shadow::{default_head_shadow_deg, deserialize_head_shadow_deg},
    is_default_value,
    lighting_values::LightingValues,
    surface_glare::{default_surface_glare, deserialize_surface_glare},
};
use serde::{Deserialize, Serialize};

/// A named, user-saveable snapshot of the viewport's "view": the lighting rig, the HDR
/// environment map (if any), and optionally the camera pose.
///
/// # Camera pose is part of the view, deliberately
///
/// A preset captures the full view -- lighting rig AND camera pose -- so it can be
/// recalled as a complete, reproducible shot, not just a lighting mood.
/// [`camera_yaw`]/[`camera_pitch`] below hold that pose, recorded here so a future
/// reader doesn't "fix" it back to lighting-only on the assumption that switching
/// moods shouldn't reposition the camera.
///
/// # Why the camera fields are `Option`, not plain `f32`
///
/// Data compatibility: a preset without these fields has no camera data,
/// and defaulting to `0.0` would fling the stone to yaw=0/pitch=0 on next apply. `None`
/// means "no pose recorded" (a preset without the fields, or a built-in); `Some` means a
/// real pose captured by the "Save as preset" viewport button.
/// `gui::render::lighting_presets::apply::setup_apply_lighting_preset_callback` restores the camera
/// only when both are `Some`, otherwise leaves the current pose untouched. Radians,
/// matching `RenderContext::yaw`/`pitch`.
///
/// # `env_map_path`: `None` means "no HDR map"
///
/// `Some(path)` means a map was loaded when this preset was saved; applying it loads
/// that map. `None` covers both an absent field and "no map was active" -- either
/// way it means no map: a saved lighting is a complete look, so applying one without a
/// map clears any loaded map and the lighting rig it names comes back, exactly as choosing
/// a rig does (`gui::render::lighting_presets::apply::apply_environment`). A map that is named but
/// cannot be reloaded (the file moved) leaves the current environment untouched.
///
/// # `export_usable`
///
/// Marks this preset as offered in the export dialog's preset fan-out list. Off by
/// default so an existing preset doesn't silently start appearing in every export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightingPreset {
    /// Display name of the preset.
    pub name: String,
    /// Persists across a rename so simultaneous edits still refer to the same preset.
    #[serde(
        default,
        rename = "pleochroma_preset_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) settings_identity: Option<String>,
    /// What kind of preset this is and where it is offered (stored as the flat keys `built_in`,
    /// `export_usable` and `product_shot`).
    #[serde(flatten)]
    pub flags: PresetFlags,
    /// Light yaw in degrees.
    pub light_yaw_deg: f32,
    /// Light pitch in degrees.
    pub light_pitch_deg: f32,
    /// Exposure multiplier applied when tone-mapping.
    pub exposure: f32,
    /// Name of the lighting rig the preset selects.
    pub lighting_rig: String,
    /// Camera distance from the stone.
    pub camera_distance: f32,
    /// Camera yaw, in radians -- see this type's doc comment for why `Option`.
    #[serde(default)]
    pub camera_yaw: Option<f32>,
    /// Camera pitch, in radians -- always written/read alongside `camera_yaw` as a
    /// pair (both `Some` or both `None`).
    #[serde(default)]
    pub camera_pitch: Option<f32>,
    /// Clockwise image-plane roll, radians; a pose without roll reads zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_roll: Option<f32>,
    /// Where the stone sits in the picture, `[x, y]` in image half-heights; a pose without a
    /// pan reads centred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_pan: Option<[f32; 2]>,
    /// The Stone Pose `[tilt, turn, spin]` in degrees, recorded with a camera pose. `None` stands
    /// the stone as designed when the pose is applied; a preset without a camera pose never
    /// applies it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stone_pose: Option<[f32; 3]>,
    /// The file of the HDR map that was in use when the lighting was saved. `None` is a look
    /// without a map: applying it clears a loaded map.
    #[serde(default)]
    pub env_map_path: Option<String>,
    /// Scale of the white mirror image of the light, `0.0..=1.0` (see
    /// `AppSettings::surface_glare`). A preset without this field reads the
    /// default `1.0` (the unscaled render).
    #[serde(
        default = "default_surface_glare",
        deserialize_with = "deserialize_surface_glare"
    )]
    pub surface_glare: f32,
    /// The lit tray the stone lies on. A preset without the key reads the default, White; a
    /// stored choice is kept.
    #[serde(default)]
    pub backdrop: Backdrop,
    /// Head-shadow radius in degrees, `0.0..=30.0` (see `AppSettings::head_shadow_deg`). A
    /// preset without this field reads the default `16.0`.
    #[serde(
        default = "default_head_shadow_deg",
        deserialize_with = "deserialize_head_shadow_deg"
    )]
    pub head_shadow_deg: f32,
    /// The shadow and HDR camera-follow switches (stored as the flat keys `stone_shadow` and
    /// `env_map_follows_camera`).
    #[serde(flatten)]
    pub shadow_flags: PresetShadowFlags,
    /// Head-on reflectance of the glossy tray under the stone, `0.0..=1.0` (`0.0` is off).
    /// A preset without this field reads `0.0`.
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub tray_reflection: f32,
    /// Yaw of the HDR map in degrees, `0.0..360.0` (`0.0` is the map as loaded). A preset
    /// without this field reads `0.0`.
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub env_map_yaw_deg: f32,
}

/// What kind of [`LightingPreset`] a record is and where it is offered; `#[serde(flatten)]`ed
/// into the preset, so the keys stay flat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetFlags {
    /// Set for the lightings the program ships, which cannot be renamed or deleted (see
    /// `SettingsFile::rename_preset_by_id` and `SettingsFile::delete_preset_by_id`). When the
    /// file is read, the name decides, not the file's mark alone.
    #[serde(default)]
    pub built_in: bool,
    /// Whether this preset is offered in the export dialog's preset fan-out list.
    #[serde(default)]
    pub export_usable: bool,
    /// Whether applying this preset also lays the stone out like Product Shot
    /// (`gui::render::stone_pose::product_shot`): the stone faces the camera on the tray, the
    /// camera drops to the product-shot elevation and the pan places the stone. The pose depends
    /// on the design, so it is computed when the preset is applied (live and in the export
    /// fan-out) and never stored here; a preset with this flag records no camera pose of its
    /// own. Only a built-in sets it ("Presentation"). A preset without this field reads `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub product_shot: bool,
}

impl PresetFlags {
    /// An ordinary user preset: not built in, not offered for export, no product shot.
    pub const USER: Self = Self {
        built_in: false,
        export_usable: false,
        product_shot: false,
    };
    /// A built-in preset, not offered for export, no product shot.
    pub const BUILT_IN: Self = Self {
        built_in: true,
        export_usable: false,
        product_shot: false,
    };
}

/// The shadow and camera-follow switches of a [`LightingPreset`]; `#[serde(flatten)]`ed into
/// the preset, so the keys stay flat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetShadowFlags {
    /// Whether the stone casts its spectral shadow onto the backdrop paper.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stone_shadow: bool,
    /// Whether the HDR map turns with the camera. A preset without this field
    /// reads `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub env_map_follows_camera: bool,
}

impl PresetShadowFlags {
    /// No shadow, and the HDR map stays fixed in the world.
    pub const OFF: Self = Self {
        stone_shadow: false,
        env_map_follows_camera: false,
    };
    /// The stone casts its shadow; the HDR map stays fixed in the world.
    pub const SHADOW: Self = Self {
        stone_shadow: true,
        env_map_follows_camera: false,
    };
}

impl LightingPreset {
    /// The stable key the Lighting tab addresses this preset by: its
    /// stored identity, or, for an entry from before identities existed, the legacy identity of
    /// its name. That is the identity a rename stores, so the key survives a rename and an old
    /// settings file needs no migration.
    #[must_use]
    pub fn key(&self) -> String {
        self.settings_identity
            .clone()
            .unwrap_or_else(|| crate::settings::preset_identity::legacy_identity(&self.name))
    }

    /// The scene/lighting fields of this preset as the one shared [`LightingValues`] struct
    /// (the HDR map path is the preset's, the camera pose is carried when both halves
    /// are present).
    ///
    /// The camera distance travels with the pose only. A lighting-only preset leaves the
    /// camera where it is, zoom included: a distance saved with the stone that was on
    /// screen then is the wrong zoom for any other design.
    #[must_use]
    pub fn values(&self) -> LightingValues {
        LightingValues {
            version: crate::settings::model::lighting_values::FORMAT_VERSION,
            lighting_rig: self.lighting_rig.clone(),
            light_yaw_deg: self.light_yaw_deg,
            light_pitch_deg: self.light_pitch_deg,
            exposure: self.exposure,
            surface_glare: self.surface_glare,
            backdrop: self.backdrop,
            head_shadow_deg: self.head_shadow_deg,
            stone_shadow: self.shadow_flags.stone_shadow,
            tray_reflection: self.tray_reflection,
            env_map_path: self.env_map_path.clone(),
            env_map_yaw_deg: self.env_map_yaw_deg,
            env_map_follows_camera: self.shadow_flags.env_map_follows_camera,
            camera_yaw: self.camera_yaw,
            camera_pitch: self.camera_pitch,
            camera_roll: self.camera_roll,
            camera_pan: self.camera_pan,
            stone_pose: self.stone_pose,
            camera_distance: self
                .camera_yaw
                .and(self.camera_pitch)
                .map(|_| self.camera_distance),
        }
    }

    /// A new saved lighting called `name` with the look `values`, and with their camera pose when
    /// they carry one.
    #[must_use]
    pub fn from_values(name: impl Into<String>, values: &LightingValues, flags: PresetFlags) -> Self {
        let posed = values.camera_pose().is_some();
        Self {
            name: name.into(),
            settings_identity: None,
            flags,
            light_yaw_deg: values.light_yaw_deg,
            light_pitch_deg: values.light_pitch_deg,
            exposure: values.exposure,
            lighting_rig: values.lighting_rig.clone(),
            camera_distance: values.camera_distance.unwrap_or(DEFAULT_CAMERA_DISTANCE),
            camera_yaw: values.camera_yaw.filter(|_| posed),
            camera_pitch: values.camera_pitch.filter(|_| posed),
            camera_roll: values.camera_roll.filter(|_| posed),
            camera_pan: values.camera_pan.filter(|_| posed),
            stone_pose: values.stone_pose.filter(|_| posed),
            env_map_path: values.env_map_path.clone(),
            surface_glare: values.surface_glare,
            backdrop: values.backdrop,
            head_shadow_deg: values.head_shadow_deg,
            shadow_flags: PresetShadowFlags {
                stone_shadow: values.stone_shadow,
                env_map_follows_camera: values.env_map_follows_camera,
            },
            tray_reflection: values.tray_reflection,
            env_map_yaw_deg: values.env_map_yaw_deg,
        }
    }

    /// The default name offered for a newly saved lighting: `"<rig> - <date>"`, so it never
    /// collides with a rig's own name. `date` is the caller's `YYYY-MM-DD` text.
    #[must_use]
    pub fn default_save_name(rig_title: &str, date: &str) -> String {
        format!("{rig_title} \u{2013} {date}")
    }
}

/// The Tray Reflection of the "Presentation" built-in: the head-on reflectance of the glossy
/// tray, so the stone standing on it shows its mirror image below (`0.04` is 4 %, black acrylic
/// or glass). The one place to tune how strong that mirror image is. Chosen from test renders of
/// the product-shot layout (ring lights at 72°, 0 / 4 / 8 / 15 %): 4 % shows a clear
/// mirror image that stays darker than the stone.
pub const PRESENTATION_TRAY_REFLECTION: f32 = 0.04;

/// The built-in presets shipped with the app, a small set that cannot be deleted.
///
/// Three carry their own tray: "Studio Softbox" a grey card, "Dramatic Spotlight" and
/// "Presentation" black velvet; the others use the default White. Every built-in but "Presentation"
/// is a viewing setup to judge a stone by; "Presentation" is the product shot of a jeweler's
/// photo. Names double as stable identity: `SettingsFile::ensure_built_in_presets` matches on
/// `name`, and refreshes a stored built-in from this table on every load.
///
/// `env_map_path` is `None` and `export_usable` is `false` for every built-in, and
/// `camera_yaw`/`camera_pitch` are `None` for every built-in except "Grading tray"
/// (a view, not just a mood: it recalls the table-up pose a grader looks from, with the
/// stone as designed, since `stone_pose` is `None` on every built-in):
/// applying a lighting mood must only change the lighting, never reposition the camera
/// or swap in an environment map. They also default out of the export fan-out list.
/// "Presentation" is the one other that moves the camera, through `product_shot` rather than a
/// stored pose: applying it lays the stone out like the Product Shot button for the design on
/// screen (the stone faces the camera on the tray, the camera at
/// `PRODUCT_SHOT_PITCH_DEG`, the pan placing it), live and in the export fan-out.
///
/// `stone_shadow` is on for the looks on a white or grey tray (Studio Softbox, Daylight
/// Bright, Light Tent, Daylight Sun, Window daylight): the shadow and the colored light the stone
/// casts sit it on the paper. It is off on black velvet (Dramatic Spotlight), where nothing of
/// it shows, and for the Grading tray, where neither tray option applies
/// (`LightingPreset::tray_options_apply`); "Presentation" turns it on because its stone stands
/// on the tray.
/// `tray_reflection` is off for every built-in but "Presentation" (`PRESENTATION_TRAY_REFLECTION`,
/// the mirror image below the stone that a product shot shows): on the other looks a glossy tray
/// mirrors the studio rigs' lamps as blown-out discs, and light arriving from below through it
/// leaves the pavilion grainy.
///
/// `exposure` is the compensation on top of the rig's incident-light meter
/// (`RenderContext::effective_exposure`): `1.0` shows white paper as every rig shows it,
/// above is brighter, below darker. The values are tuned on renders of an emerald and a
/// sapphire. `camera_distance` only matters with a camera pose: the Grading tray frames the
/// stone on screen (Fit) when applied, the moods keep the zoom.
#[must_use]
pub fn built_in_presets() -> Vec<LightingPreset> {
    vec![
        studio_softbox(),
        daylight_bright(),
        dramatic_spotlight(),
        light_tent(),
        grading_tray(),
        daylight_sun(),
        window_daylight(),
        presentation(),
    ]
}

fn studio_softbox() -> LightingPreset {
    LightingPreset {
        name: "Studio Softbox".to_string(),
        settings_identity: None,
        flags: PresetFlags::BUILT_IN,
        light_yaw_deg: 48.0,
        light_pitch_deg: 54.0,
        exposure: 1.0,
        lighting_rig: "Gem Studio Ring Lights".to_string(),
        camera_distance: 2.4,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        // Ring lights on white paper clip; a ring-light product shot sits on a grey card.
        backdrop: crate::settings::model::Backdrop::Grey,
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::SHADOW,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

fn daylight_bright() -> LightingPreset {
    LightingPreset {
        name: "Daylight Bright".to_string(),
        settings_identity: None,
        flags: PresetFlags::BUILT_IN,
        light_yaw_deg: 30.0,
        light_pitch_deg: 65.0,
        exposure: 1.3,
        // D65 is 6500K, not 5500K -- `LightingPreset::from_label` parses both labels
        // identically, for compatibility with presets saved under the mislabelled string.
        lighting_rig: "D65 Daylight (6500K)".to_string(),
        camera_distance: 2.2,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: crate::settings::model::Backdrop::default(),
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::SHADOW,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

fn dramatic_spotlight() -> LightingPreset {
    LightingPreset {
        name: "Dramatic Spotlight".to_string(),
        settings_identity: None,
        flags: PresetFlags::BUILT_IN,
        light_yaw_deg: 300.0,
        light_pitch_deg: 25.0,
        exposure: 0.7,
        lighting_rig: "Dramatic Dark Spotlight".to_string(),
        camera_distance: 2.6,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        // The dark look needs black velvet; the user can still pick another pill.
        backdrop: crate::settings::model::Backdrop::Black,
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::OFF,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

fn light_tent() -> LightingPreset {
    LightingPreset {
        name: "Light Tent".to_string(),
        settings_identity: None,
        flags: PresetFlags::BUILT_IN,
        light_yaw_deg: 48.0,
        light_pitch_deg: 72.0,
        exposure: 1.0,
        lighting_rig: "Light tent + black cards".to_string(),
        camera_distance: 2.4,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: crate::settings::model::Backdrop::default(),
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::SHADOW,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

// The color-grading view: the D65 hemisphere seen table-up, the one built-in with a camera
// pose (yaw and pitch must both be `Some`). The view looks straight down (`FACE_UP_PITCH`), so
// its picture and its card are the rated standard's. A settings file holding an older form of
// the built-in gets this one when it is read (`SettingsFile::ensure_built_in_presets`). Yaw 0
// keeps the stone's length along the picture; the dome looks the same at every azimuth. The
// head shadow stays at the 16 degree default the optimizer scores with: the HUD figures must
// match Optimize's, and a deeper shadow would show more face-up pattern but break that match.
fn grading_tray() -> LightingPreset {
    LightingPreset {
        name: "Grading tray".to_string(),
        settings_identity: None,
        flags: PresetFlags::BUILT_IN,
        light_yaw_deg: 48.0,
        light_pitch_deg: 72.0,
        exposure: 1.0,
        lighting_rig: pleochroma::optics::raytracer::LightingPreset::IsoHemisphere
            .label()
            .to_string(),
        camera_distance: 2.4,
        camera_yaw: Some(0.0),
        camera_pitch: Some(pleochroma::optics::raytracer::camera::FACE_UP_PITCH),
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: crate::settings::model::Backdrop::default(),
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::OFF,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

// Exposure 1.5: metered for the sunlit paper, the stone (which sees mostly the sky)
// read dark; half a stop more shows it as a sunlit stone looks, with the paper still
// just white.
fn daylight_sun() -> LightingPreset {
    LightingPreset {
        name: "Daylight Sun".to_string(),
        settings_identity: None,
        flags: PresetFlags::BUILT_IN,
        light_yaw_deg: 30.0,
        light_pitch_deg: 55.0,
        exposure: 1.5,
        lighting_rig: "Daylight sky + direct sun".to_string(),
        camera_distance: 2.4,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: crate::settings::model::Backdrop::default(),
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::SHADOW,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

// Window daylight: one broad soft source low in the sky (30 degrees = 0.52 rad, in
// the 25-35 degree band the preset is designed for), a dim room around it.
fn window_daylight() -> LightingPreset {
    LightingPreset {
        name: "Window daylight".to_string(),
        settings_identity: None,
        flags: PresetFlags::BUILT_IN,
        light_yaw_deg: 40.0,
        light_pitch_deg: 30.0,
        exposure: 1.2,
        lighting_rig: pleochroma::optics::raytracer::LightingPreset::WindowDaylight
            .label()
            .to_string(),
        camera_distance: 2.4,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: crate::settings::model::Backdrop::default(),
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::SHADOW,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

// The product shot of a jeweler's photo, for pictures that show a stone off rather
// than judge it: the studio ring lights over black velvet, brighter than the meter.
// The lights stand at 72° rather than the Studio Softbox's 54°: from the product shot's
// low camera a glossy tray mirrors lights at 54° as blown-out discs along the bottom of
// the picture, and at 72° their mirror images fall outside it. On black the ring lights give the most saturated color and
// crisp sparkle, and the extra exposure lifts a dark stone without clipping a light one.
// The stone also stands facing the camera on the tray with its shadow and its mirror
// image (`product_shot`): the pose and the camera depend on the design, so they are
// worked out when the preset is applied, not stored here.
fn presentation() -> LightingPreset {
    LightingPreset {
        name: "Presentation".to_string(),
        settings_identity: None,
        flags: PresetFlags {
            product_shot: true,
            ..PresetFlags::BUILT_IN
        },
        light_yaw_deg: 48.0,
        light_pitch_deg: 72.0,
        exposure: 1.4,
        lighting_rig: "Gem Studio Ring Lights".to_string(),
        camera_distance: 2.4,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: crate::settings::model::Backdrop::Black,
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::SHADOW,
        tray_reflection: PRESENTATION_TRAY_REFLECTION,
        env_map_yaw_deg: 0.0,
    }
}

#[cfg(test)]
mod tests;
