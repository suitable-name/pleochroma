//! The browser app's render settings, their session payload and their render scene.
//!
//! [`RenderSettings`] are the render and view settings, [`SessionPayload`] the
//! tab-session payload they persist in, and [`scene_spec`] turns them into a render
//! scene the way the desktop turns its settings into its render context.
//!
//! # Persistence
//!
//! The page stores a [`SessionPayload`] as JSON under `sessionStorage`'s
//! `pleochroma.settings.v1` ([`SessionPayload::to_json`] / [`SessionPayload::from_json`]).
//! Every field is individually optional when parsed (`#[serde(default)]`), so a payload
//! from an older build still loads, and the keys the first web build wrote are kept
//! unchanged. Materials and lighting are stored by NAME, like the desktop's settings
//! file, so a reordered list never changes what a stored setting means. The Preferences
//! dialog's choices are [`WebPreferences`] in the payload's `preferences` field, and its
//! Faceting Machine is the payload's `faceting_machine` field
//! ([`MachineSpec`](crate::scene::MachineSpec)).
//!
//! The payload's `settings_version` says which one-time steps of
//! [`SessionPayload::migrated`] a record has been through. A camera pitch of exactly 1.48 or
//! -1.48 rad in a record below version 2 is a stop of the orbit drag that wrote it and reads
//! as table-up or table-down. A record from version 2 on keeps every pitch, and so does a
//! render job or a saved view, whose record says nothing about where its angle came from.
//!
//! # Desktop defaults and conversions
//!
//! Defaults are the desktop's (`apps/pleochroma-cut/src/settings/model/app_settings.rs`):
//! Diamond, "Light tent + black cards", exposure 1.0, light 48 deg / 72 deg, white backdrop
//! (a lit tray; saved settings keep their stored index), 12 bounces, 256 live samples,
//! camera 0.35 / 1.15 / 2.4 (near face-up), denoise on, material linked to the design, and
//! every material override off. [`scene_spec`] applies the desktop's own conversions
//! (`gui::startup_settings::apply_loaded_settings`, the light and material callbacks,
//! `gui::editor::view::inspector::sync_viewport_material_link`): light yaw in radians, light
//! pitch in radians clamped to `0.15..=1.55`, the c-axis from tilt/azimuth, and -- while
//! linked -- the design's traced material, its RI/body-color overrides and its girdle
//! width. The design's stone effects (inclusion haze, frosted girdle
//! and edge rounding) apply whenever a design is open, linked or not; without a design they
//! are off.

use glam::Vec3;
pub mod axis;
pub use axis::{render_material_biaxial_text, render_material_is_biaxial};
mod engine;
mod preferences;
mod render_scene;
mod session;
use pleochroma::{
    optics::{
        materials::GemMaterial,
        raytracer::{DEFAULT_MAX_BOUNCES, DEFAULT_POSE, LightingPreset, camera::FACE_UP_PITCH},
    },
    render_setup::Backdrop,
};
pub use preferences::{WebPreferences, keep_look_default};
pub use render_scene::{
    RenderMaterial, SceneInputs, render_material, scene_spec, scene_spec_with_frosting,
};
use serde::{Deserialize, Serialize};
pub use session::{
    AUTO_SOLVE_BUDGETS_MS, CURRENT_SETTINGS_VERSION, DEFAULT_AUTO_SOLVE_BUDGET_MS, SessionPayload,
    auto_solve_budget_index,
};

#[cfg(test)]
use crate::scene::FinishSpec;
#[cfg(test)]
use pleochroma_cut_core::{Design, StoneRenderEffects};
#[cfg(test)]
use session::sanitize_machine;

use crate::{
    display::{DEFAULT_EXPORT_EDGE, MAX_EXPORT_COLOR_SPACE_INDEX, MAX_EXPORT_EDGE},
    render::{DEFAULT_LIVE_SPP, EXPORT_MAX_SPP, EXPORT_MIN_SPP, LIVE_MAX_SPP, LIVE_MIN_SPP},
    scene::{CameraSpec, DEFAULT_SURFACE_GLARE, LightingSpec, MaterialOverridesSpec},
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_axis;
#[cfg(test)]
mod tests_hdr;
#[cfg(test)]
mod tests_machine;
#[cfg(test)]
mod tests_pitch;
#[cfg(test)]
mod tests_preferences;

/// The live sample target range on the web.
pub const LIVE_SPP_RANGE: (u32, u32) = (LIVE_MIN_SPP, LIVE_MAX_SPP);
/// The bounce range on the web.
pub const BOUNCE_RANGE: (u32, u32) = (4, 24);
/// The desktop's exposure clamp (`apply_loaded_settings`: `0.2..=5.0`).
pub const EXPOSURE_RANGE: (f32, f32) = (0.2, 5.0);
/// The head-shadow slider range, degrees (`0.0..=30.0`; `0` is off).
pub const HEAD_SHADOW_RANGE: (f32, f32) = (0.0, 30.0);
/// Default head-shadow radius, degrees (mirrors the desktop's `DEFAULT_HEAD_SHADOW_DEG`).
pub const DEFAULT_HEAD_SHADOW_DEG: f32 = 16.0;
/// The desktop's stone-size slider range, millimetres (`0.0..=20.0`).
pub const STONE_WIDTH_RANGE: (f32, f32) = (0.0, 20.0);
/// The desktop's light-pitch clamp in radians (`to_radians().clamp(0.15, 1.55)`).
pub const LIGHT_PITCH_RADIANS: (f32, f32) = (0.15, 1.55);

/// Default key-light pitch, degrees: near-overhead (mirrors the desktop's
/// `DEFAULT_LIGHT_PITCH_DEG`).
pub const DEFAULT_LIGHT_PITCH_DEG: f32 = 72.0;
/// Default camera yaw, radians (mirrors the desktop's `DEFAULT_CAMERA_YAW`).
pub const DEFAULT_CAMERA_YAW: f32 = 0.35;
/// Default camera pitch, radians: about 66 deg, near face-up (mirrors the desktop's
/// `DEFAULT_LIVE_CAMERA_PITCH`).
pub const DEFAULT_CAMERA_PITCH: f32 = 1.15;

/// The PNG export dialog's last choices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    /// Long edge in pixels (`1..=4096`).
    pub long_edge: u32,
    /// Samples per pixel (`16..=4096`).
    pub spp: u32,
    /// Fixed Ray-Traced export AA taps, independent of the live view (1, 4, 8 or 16).
    pub ray_taps: i32,
    /// `display::EXPORT_COLOR_SPACES` index: 0 sRGB, 1 Display P3, 2 Rec.2020.
    pub color_space: i32,
    /// Denoise before tone mapping (the desktop's export never does, so off).
    pub denoise: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            long_edge: DEFAULT_EXPORT_EDGE,
            spp: 256,
            ray_taps: 16,
            color_space: 0,
            denoise: false,
        }
    }
}

/// The Crystal Axis switches. Their keys sit beside the other settings in the stored payload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AxisSwitches {
    /// Crystal-axis override on.
    pub c_axis_override: bool,
    /// Second Axis set (a biaxial stone's other principal direction); only read while
    /// [`Self::c_axis_override`] is on.
    pub c_axis_second_on: bool,
    /// The "Crystal Axis" overlay toggle of the Solid and Diagram toolbars and the Render tab:
    /// show the stone's crystal axis over the picture, with a handle to turn it (the desktop's
    /// `show_crystal_axis`, off by default, remembered per user). The Stone tab's axis edits
    /// switch it on for the session without saving it. A payload without it loads off.
    pub show_crystal_axis: bool,
}

/// The switches of the light in the picture. Their keys sit beside the other settings in the
/// stored payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightSwitches {
    /// Three refractive indices for approximate dispersion fire.
    pub ray_fire: bool,
    /// Light the stone with the uploaded HDR map, when one is loaded.
    pub use_hdr: bool,
    /// Whether the HDR map also turns with the camera ("Turns with the Camera"; default off:
    /// the map stays fixed in the room). A payload without it loads off.
    pub hdr_follows_camera: bool,
}

impl Default for LightSwitches {
    fn default() -> Self {
        Self {
            ray_fire: true,
            use_hdr: true,
            hdr_follows_camera: false,
        }
    }
}

/// The render and view settings. See the module doc comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderSettings {
    /// The render material's name (a built-in, or a restored custom material); used
    /// while [`Self::link_material`] is off.
    pub material: String,
    /// The lighting preset's label (`LightingPreset::label`).
    pub lighting: String,
    /// Exposure multiplier.
    pub exposure: f32,
    /// Key-light yaw, degrees.
    pub light_yaw_deg: f32,
    /// Key-light pitch, degrees.
    pub light_pitch_deg: f32,
    /// `pleochroma::render_setup::Backdrop::index` (0 as lit, 1 grey, 2 white, 3 black; an
    /// unknown index reads as white). Stored as a plain number so a downgrade never fails.
    pub backdrop_index: i32,
    /// Head-shadow radius of the lit presets, degrees (`0..=30`, `0` is off).
    pub head_shadow_deg: f32,
    /// Surface glare, the scale of the white mirror image of the light on the table
    /// (`0.0..=1.0`, default `1.0` unscaled; the desktop's `AppSettings::surface_glare`).
    /// A payload without it loads `1.0`. Ignored while an HDR map lights the scene.
    pub surface_glare: f32,
    /// Maximum path bounces.
    pub max_bounces: u32,
    /// Renderer: 0 Path-Traced, 1 Ray-Traced; unknown values load as Path-Traced.
    pub engine: i32,
    /// Fixed anti-aliasing tap count for Ray-Traced (1, 4, 8 or 16).
    pub ray_taps: i32,
    /// The switches of the light in the picture.
    #[serde(flatten)]
    pub light: LightSwitches,
    /// Live target samples per pixel.
    pub target_spp: u32,
    /// Camera yaw, radians.
    pub camera_yaw: f32,
    /// Camera pitch, radians, from table-down to table-up (`-FACE_UP_PITCH..=FACE_UP_PITCH`,
    /// the orbit drag's stops).
    pub camera_pitch: f32,
    /// Camera distance.
    pub camera_distance: f32,
    /// The view tab: 0 Render, 1 Solid, 2 Diagram.
    pub view_tab: i32,
    /// The desktop's "Linked to design": the render uses the design's own material
    /// (with its RI and body-color overrides) and its girdle width.
    pub link_material: bool,
    /// Denoise the settled live image (the desktop's `denoise_enabled`).
    pub denoise: bool,
    /// The Crystal Axis switches.
    #[serde(flatten)]
    pub axis: AxisSwitches,
    /// Crystal-axis tilt from the table normal, degrees (`0..=90`).
    pub c_axis_tilt_deg: f32,
    /// Crystal-axis azimuth, degrees (`0..=360`).
    pub c_axis_azimuth_deg: f32,
    /// Second Axis turn about the Crystal Axis, degrees (`0..=180`).
    pub c_axis_second_deg: f32,
    /// Stone width in millimetres for the absorption scale (`0` is off); used while
    /// [`Self::link_material`] is off.
    pub stone_width_mm: f32,
    /// The HDR map's turn about the vertical axis, degrees (`0.0..360.0`; `0.0`, the default,
    /// is the map as loaded). The panel shows it as "Map Rotation" while the map lights the
    /// scene. A payload without it loads `0.0`.
    pub hdr_yaw_deg: f32,
    /// Whether GPU rendering is enabled (on by default). When it is, the page tests the GPU
    /// while it loads (`gpu_startup`). A record stored before settings version 1 is switched
    /// on once by [`SessionPayload::migrated`].
    pub gpu_enabled: bool,
    /// The PNG export dialog.
    pub export: ExportSettings,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            material: "Diamond".to_string(),
            lighting: LightingPreset::LightTent.label().to_string(),
            exposure: 1.0,
            light_yaw_deg: 48.0,
            light_pitch_deg: DEFAULT_LIGHT_PITCH_DEG,
            backdrop_index: Backdrop::White.index(),
            head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
            surface_glare: DEFAULT_SURFACE_GLARE,
            max_bounces: DEFAULT_MAX_BOUNCES,
            engine: 0,
            ray_taps: 4,
            light: LightSwitches::default(),
            target_spp: DEFAULT_LIVE_SPP,
            camera_yaw: DEFAULT_CAMERA_YAW,
            camera_pitch: DEFAULT_CAMERA_PITCH,
            camera_distance: DEFAULT_POSE.distance,
            view_tab: 0,
            link_material: true,
            denoise: true,
            axis: AxisSwitches::default(),
            c_axis_tilt_deg: 0.0,
            c_axis_azimuth_deg: 0.0,
            c_axis_second_deg: 0.0,
            stone_width_mm: 0.0,
            hdr_yaw_deg: 0.0,
            // The page tests the GPU while it loads and falls back to the CPU workers,
            // saying why (`gpu_startup`).
            gpu_enabled: true,
            export: ExportSettings::default(),
        }
    }
}

/// `value` limited to `0.0..=1.0`; NaN means the default `1.0` (the desktop's
/// `settings::model::clamp_surface_glare`).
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

/// The slider's percent (`0..=100`) as a glare fraction, snapped to steps of 5 % and
/// limited to `0.0..=1.0` (NaN means `1.0`), like the desktop's `surface_glare_from_percent`.
#[must_use]
pub fn surface_glare_from_percent(percent: f32) -> f32 {
    clamp_surface_glare((percent / 5.0).round() * 5.0 / 100.0)
}

/// A glare fraction as the slider's percent (`0.0..=100.0`), like the desktop's
/// `percent_from_surface_glare`.
#[must_use]
pub fn percent_from_surface_glare(glare: f32) -> f32 {
    clamp_surface_glare(glare) * 100.0
}

/// `value` when finite, else `fallback`.
const fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

impl RenderSettings {
    /// Clamps every numeric field into its supported range and replaces a non-finite
    /// float with its default -- a hand-edited or stale payload must never reach the
    /// renderer out of range. Unknown lighting labels map like the desktop's
    /// `LightingPreset::from_label`.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        let engine = self.engine_spec();
        self.engine = i32::from(engine.engine.index());
        self.ray_taps = i32::from(engine.ray.aa_taps);
        self.export.ray_taps = i32::from(self.export_engine_spec().ray.aa_taps);
        let d = Self::default();
        self.exposure =
            finite_or(self.exposure, d.exposure).clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1);
        self.light_yaw_deg = finite_or(self.light_yaw_deg, d.light_yaw_deg);
        self.light_pitch_deg =
            finite_or(self.light_pitch_deg, d.light_pitch_deg).clamp(-90.0, 90.0);
        self.camera_yaw = finite_or(self.camera_yaw, d.camera_yaw);
        self.camera_pitch =
            finite_or(self.camera_pitch, d.camera_pitch).clamp(-FACE_UP_PITCH, FACE_UP_PITCH);
        self.camera_distance = finite_or(self.camera_distance, d.camera_distance).clamp(1.0, 20.0);
        self.max_bounces = self.max_bounces.clamp(BOUNCE_RANGE.0, BOUNCE_RANGE.1);
        self.target_spp = self.target_spp.clamp(LIVE_SPP_RANGE.0, LIVE_SPP_RANGE.1);
        self.view_tab = self.view_tab.clamp(0, 2);
        self.backdrop_index = Backdrop::from_index(self.backdrop_index).index();
        self.head_shadow_deg = finite_or(self.head_shadow_deg, d.head_shadow_deg)
            .clamp(HEAD_SHADOW_RANGE.0, HEAD_SHADOW_RANGE.1);
        self.lighting = self.lighting_preset().label().to_string();
        self.c_axis_tilt_deg = finite_or(self.c_axis_tilt_deg, 0.0).clamp(0.0, 90.0);
        self.c_axis_azimuth_deg = finite_or(self.c_axis_azimuth_deg, 0.0).clamp(0.0, 360.0);
        self.c_axis_second_deg = finite_or(self.c_axis_second_deg, 0.0).clamp(0.0, 180.0);
        self.stone_width_mm =
            finite_or(self.stone_width_mm, 0.0).clamp(STONE_WIDTH_RANGE.0, STONE_WIDTH_RANGE.1);
        self.export.long_edge = self.export.long_edge.clamp(1, MAX_EXPORT_EDGE);
        self.export.spp = self.export.spp.clamp(EXPORT_MIN_SPP, EXPORT_MAX_SPP);
        self.export.color_space = self
            .export
            .color_space
            .clamp(0, MAX_EXPORT_COLOR_SPACE_INDEX);
        self.surface_glare = clamp_surface_glare(self.surface_glare);
        self.hdr_yaw_deg = finite_or(self.hdr_yaw_deg, 0.0).rem_euclid(360.0);
        self
    }

    /// The lighting preset these settings name.
    #[must_use]
    pub fn lighting_preset(&self) -> LightingPreset {
        let preset = LightingPreset::from_label(&self.lighting);
        // The web app does not offer the UV lamps; a stored one falls back to the default.
        if preset.is_uv_lamp() {
            LightingPreset::default()
        } else {
            preset
        }
    }

    /// The backdrop.
    #[must_use]
    pub const fn backdrop(&self) -> Backdrop {
        Backdrop::from_index(self.backdrop_index)
    }

    /// Whether the lighting preset reads the light direction (every preset except
    /// the ISO hemisphere, whose uniform dome has no key light).
    #[must_use]
    pub fn uses_light_direction(&self) -> bool {
        self.lighting_preset() != LightingPreset::IsoHemisphere
    }

    /// Whether the lighting preset is one of the lit models, the only ones the head
    /// shadow applies to (the product-photography rigs and the UV lamps ignore it).
    #[must_use]
    pub fn uses_head_shadow(&self) -> bool {
        self.lighting_preset().model() != pleochroma::optics::raytracer::LightingModel::Studio
    }

    /// The studio lighting with the desktop's conversions: yaw in radians, pitch in
    /// radians clamped to [`LIGHT_PITCH_RADIANS`].
    #[must_use]
    pub fn lighting_spec(&self) -> LightingSpec {
        LightingSpec::new(
            self.lighting_preset(),
            self.exposure,
            self.light_yaw_deg.to_radians(),
            self.light_pitch_deg
                .to_radians()
                .clamp(LIGHT_PITCH_RADIANS.0, LIGHT_PITCH_RADIANS.1),
            self.backdrop(),
            self.head_shadow_deg,
        )
        .with_surface_glare(self.surface_glare)
        .with_hdr_turn(self.hdr_yaw_deg, self.light.hdr_follows_camera)
    }

    /// The surface-glare slider's percent (`0.0..=100.0`) for these settings.
    #[must_use]
    pub fn surface_glare_percent(&self) -> f32 {
        percent_from_surface_glare(self.surface_glare)
    }

    /// These settings after "Turns with the Camera" is switched to `on`, keeping the picture:
    /// switching it on takes the camera's yaw off the map's own turn (the map adds it back as
    /// the camera orbits), switching it off adds the camera's yaw to it. A call that does not
    /// change the switch changes nothing.
    #[must_use]
    pub fn with_hdr_follow(mut self, on: bool) -> Self {
        if self.light.hdr_follows_camera != on {
            let camera = finite_or(self.camera_yaw, 0.0).to_degrees();
            let turn = finite_or(self.hdr_yaw_deg, 0.0);
            let turned = if on { turn - camera } else { turn + camera };
            self.hdr_yaw_deg = turned.rem_euclid(360.0);
            self.light.hdr_follows_camera = on;
        }
        self
    }

    /// The camera these settings hold.
    #[must_use]
    pub const fn camera_spec(&self) -> CameraSpec {
        CameraSpec {
            yaw: self.camera_yaw,
            pitch: self.camera_pitch,
            distance: self.camera_distance,
        }
    }

    /// The render-time material controls of the per-user settings; `stone_width_mm` is the
    /// resolved one ([`RenderMaterial::stone_width_mm`]). The inclusion haze and the edge
    /// rounding are off here: they belong to the design ([`RenderMaterial::design_effects`]).
    #[must_use]
    pub fn material_overrides(&self, stone_width_mm: f32) -> MaterialOverridesSpec {
        let (c_axis_override, c_axis_second) = axis::axis_pair(
            self.axis.c_axis_override,
            self.c_axis_tilt_deg,
            self.c_axis_azimuth_deg,
            self.axis.c_axis_second_on.then_some(self.c_axis_second_deg),
        );
        MaterialOverridesSpec {
            inclusion_sigma_s: 0.0,
            c_axis_override,
            edge_rounding_radius: 0.0,
            stone_width_mm,
            c_axis_second,
        }
    }

    /// [`Self::material_overrides`] for the resolved `material`: its stone width; the design's
    /// own inclusion haze and edge rounding while a design is open
    /// ([`RenderMaterial::design_effects`]), linked or not; and -- while the render is linked
    /// to the design ([`RenderMaterial::linked_effects`]) -- the design's own Crystal Axis and
    /// Second Axis instead of this per-user setting (see `axis`).
    #[must_use]
    pub fn material_overrides_for(&self, material: &RenderMaterial) -> MaterialOverridesSpec {
        let mut overrides = self.material_overrides(material.stone_width_mm);
        if let Some(effects) = &material.design_effects {
            let values = axis::design_values(effects);
            overrides.inclusion_sigma_s = values.inclusion_sigma_s;
            overrides.edge_rounding_radius = values.edge_rounding_radius;
        }
        if let Some(effects) = &material.linked_effects {
            let values = axis::design_values(effects);
            overrides.c_axis_override = values.c_axis_override;
            overrides.c_axis_second = values.c_axis_second;
        }
        overrides
    }
}

/// The desktop's `gui::optics::c_axis::angles_to_c_axis`.
///
/// The Crystal Axis direction for a tilt and azimuth in degrees.
///
/// Tilt from +Y (the table normal) towards the azimuth direction in the XZ plane. This is the
/// desktop's `gui::optics::c_axis::angles_to_c_axis` formula, via
/// `pleochroma_cut_core::CrystalAxis::slider_direction`.
#[must_use]
pub fn c_axis_from_angles(tilt_deg: f32, azimuth_deg: f32) -> Vec3 {
    pleochroma_cut_core::CrystalAxis::slider_direction(tilt_deg, azimuth_deg)
}

/// The render material combo's entries.
///
/// Every built-in and every custom material whose name is not already listed, in one
/// case-insensitive alphabetical list (the same builder as the desktop's render combo,
/// `pleochroma_editor::material::render_material_options`).
#[must_use]
pub fn material_options(custom: &[GemMaterial]) -> Vec<String> {
    pleochroma_editor::material::render_material_options(custom)
}

/// The lighting combo's entries, in `LightingPreset::ALL` (index) order; the UV lamps (last in
/// that order, so every index stays valid) are not offered by the web app.
#[must_use]
pub fn lighting_options() -> Vec<String> {
    LightingPreset::ALL
        .iter()
        .filter(|preset| !preset.is_uv_lamp())
        .map(|preset| preset.title().to_string())
        .collect()
}
