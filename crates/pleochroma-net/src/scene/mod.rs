//! [`SceneState`]: the fully-resolved description of one frame.
//!
//! Everything a remote render worker needs to reproduce it -- and nothing else.
//!
//! The viewer stores a gem material as `material_name: String` and a diagram as an id
//! looked up against `pleochroma-vault`, but a remote worker has neither the database
//! connection nor the catalog: sending the name/id instead of the resolved value would
//! compile fine, then silently render the wrong stone if the worker's copy of the data
//! disagrees. So [`SceneState`] carries the resolved [`GemMaterial`] and facet-plane
//! geometry directly, never a name or id.
//!
//! Deliberately excludes local UI/session bookkeeping (`dirty`/`running`/`paused`/
//! `tab_visible`/`quality_preset`): none of it changes what a worker computes -- the
//! viewer already resolves `quality_preset` to a concrete sample count before asking for
//! work (the `samples` field on the `RENDER` message in [`crate::messages`]).

pub mod effects;
pub mod material_inclusions;
mod serialize;
mod validate;

pub use validate::{MAX_BACKDROP, MAX_MATERIAL_NAME_LEN, MAX_PLAUSIBLE_RI, MIN_PLAUSIBLE_RI};

/// The most facet planes a scene may carry.
///
/// A plausible cut has well under a thousand facets. Without a cap, a huge plane list could
/// make the plane buffers and the GPU encoding spend unbounded time and memory before any
/// sample is traced. [`effects::MAX_FACET_SURFACES`] is this value: a facet word needs a plane.
pub const MAX_PLANES: usize = 4096;

use pleochroma::{
    geometry::{GpuFacetPlane, ToolPrimitive},
    optics::{fluorescence::Fluorescence, materials::GemMaterial, raytracer::LightingPreset},
    render_setup::TrayLight,
    renderer::env_map::HdrOrientation,
};

/// Everything a remote render worker needs to trace samples for one frame, fully
/// resolved -- see the module docs for why every field is a value, never a name or id.
///
/// `Serialize` is hand-written (`serialize.rs`): the same fields in the same order, except that
/// human-readable output (JSON job files) leaves out a default `effects` record, a
/// `stone_shadow` that is `false`, a `tray_reflection` of `0.0`, an unturned
/// `hdr_orientation`, a `Branching` `estimator`, a centred `camera_pan` and an identity
/// `stone_pose`.
///
/// A scene from a peer or a file is checked with [`SceneState::validate`] before it is used.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct SceneState {
    /// Output image width, in pixels.
    pub width: u32,
    /// Output image height, in pixels.
    pub height: u32,
    /// Camera orbit yaw, radians.
    pub yaw: f32,
    /// Camera orbit pitch, radians.
    pub pitch: f32,
    /// Camera orbit distance from the origin.
    pub distance: f32,
    /// Key light yaw, radians -- see `pleochroma::optics::studio_rig::StudioRig`.
    pub light_yaw: f32,
    /// Key light pitch, radians.
    pub light_pitch: f32,
    /// Exposure multiplier of the scene's light, `0.0..=MAX_EXPOSURE`: the studio rig and an
    /// HDR panorama are both lit at it (the worker passes it to `EnvironmentSource`), it is not
    /// a tone-mapping step. [`SceneState::validate`] refuses a value outside the range
    /// (`the_exposure_is_within_zero_and_its_maximum`).
    pub exposure: f32,
    /// Maximum ray bounce depth.
    pub max_bounces: u32,
    /// Which analytic studio lighting rig to sample when a ray misses the gem.
    pub lighting_preset: LightingPreset,
    /// The fully-resolved gem material -- never a `material_name`. See the module docs.
    pub material: GemMaterial,
    /// The fully-resolved facet-plane geometry -- never a diagram id. See the module
    /// docs.
    pub planes: Vec<GpuFacetPlane>,
    /// Whether the girdle band renders with a frosted (diffusely-scattering) finish
    /// rather than the default polished one.
    ///
    /// A single `bool`, not a `Vec<optics::raytracer::FacetFinish>` parallel to
    /// `planes`: `pleochroma::geometry::girdle_facet_finishes` is a pure function of
    /// `planes` alone, so a worker re-derives the per-facet finish list from `planes`
    /// plus this one bit. `#[serde(default)]` so an on-disk `scene.json` predating this
    /// field still deserializes, defaulting to `false` (all-polished).
    #[serde(default)]
    pub girdle_frosted: bool,
    /// Tray radiance at exposure 1 of the ground, every direction below the horizon of the
    /// lighting (the girdle plane, or the plane across the line of sight for a lighting that
    /// stays with the viewer), seen by every escape (a primary miss and an exit at any
    /// bounce), resolved by the sender with
    /// `pleochroma::render_setup::Backdrop::resolve` from this scene's own preset and
    /// light pose; `0.0` = the preset's own ground (As Lit) --
    /// `EnvironmentSource::Studio::backdrop`. `#[serde(default)]` for the same on-disk
    /// `scene.json` reason as `girdle_frosted`.
    #[serde(default)]
    pub backdrop: f32,
    /// What lights the stone where a ray misses it: the analytic studio rig
    /// described by the fields above, or a loaded HDR panorama named by content hash.
    /// `#[serde(default)]` (the studio rig) for the same on-disk `scene.json` reason as
    /// `girdle_frosted`.
    #[serde(default)]
    pub environment: SceneEnvironment,
    /// Scale of the first-surface specular reflection of the analytic presets,
    /// `0.0..=1.0`; `1.0` is the unscaled render --
    /// `EnvironmentSource::Studio::surface_glare`. Ignored for an HDR environment.
    /// `#[serde(default = "default_surface_glare")]` for the same on-disk `scene.json`
    /// reason as `girdle_frosted`.
    #[serde(default = "default_surface_glare")]
    pub surface_glare: f32,
    /// Concave-facet tool primitives the stone is cut by, in cutting order; empty
    /// for an ordinary convex stone, which then costs one zero length byte on the wire.
    ///
    /// Appended last: postcard is not self-describing, so a field earlier in the struct
    /// would shift every byte after it. Deliberately NOT `skip_serializing_if`: postcard
    /// decodes by field count, so omitting an empty `Vec` on write would make the reader
    /// run off the end of the struct (or into the next message field). `#[serde(default)]`
    /// is for the self-describing `scene.json`, so one predating this field still loads.
    /// Bounded by `pleochroma::geometry::MAX_TOOL_PRIMITIVES` and validated by
    /// [`SceneState::validate`] (`the_tool_list_is_bounded_by_the_shared_cap`).
    #[serde(default)]
    pub tools: Vec<ToolPrimitive>,
    /// The material's fluorescent emitters, beside [`Self::material`] rather than
    /// inside it; empty for a non-fluorescent material, which then costs one zero length
    /// byte on the wire and renders bit-identically to a build without the field. A
    /// scene with any emitter (or a UV lamp preset) is not offered to the GPU
    /// (`pleochroma::renderer::gpu_backend::scene_decline_with_tools`) and the Ray-traced
    /// engine refuses it.
    ///
    /// Appended last for the same postcard reason as [`Self::tools`], and
    /// `#[serde(default)]` for the same `scene.json` reason. Bounded and validated by
    /// [`SceneState::validate`] through `Fluorescence::validate`
    /// (`an_invalid_fluorescent_emitter_is_refused`).
    #[serde(default)]
    pub fluorescence: Fluorescence,
    /// Angular radius in degrees of the viewer's head shadow on the lit presets,
    /// `0.0..=30.0`; `0.0` is off, `16.0` the default --
    /// `EnvironmentSource::Studio::head_shadow_deg`. Ignored by the product-photography
    /// presets and for an HDR environment. Appended last for the postcard reason of
    /// [`Self::tools`]; `#[serde(default = "default_head_shadow_deg")]` for the
    /// `scene.json` reason.
    #[serde(default = "default_head_shadow_deg")]
    pub head_shadow_deg: f32,
    /// The planes a design authors as frosted: ascending indices into
    /// [`Self::planes`], a whole frosted tier's planes and single frosted facets alike. The
    /// worker marks exactly these `FacetFinish::Frosted`
    /// (`pleochroma::geometry::facet_finishes_with_frosted`), on top of the girdle band when
    /// [`Self::girdle_frosted`] is set. Empty for a design without frosting, which then
    /// costs one zero length byte on the wire and renders bit-identically to a build
    /// without the field; an index past `planes` is ignored.
    ///
    /// Appended last for the postcard reason of [`Self::tools`], and `#[serde(default)]` for
    /// the `scene.json` reason (an old job file reads as unfrosted).
    #[serde(default)]
    pub frosted_planes: Vec<u32>,
    /// Image renderer, appended for postcard compatibility. JSON scenes
    /// predating it retain Path-Traced. Every wire scene always writes all three bytes.
    #[serde(default)]
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// The render physics of the design: oriented inclusions, play-of-color, per-facet
    /// surface finish, the sender's faceting machine and the abraded edge, see
    /// [`effects::SceneEffects`]. The default record is "no effects" and renders bit-identically
    /// to a build without the field; the worker applies it to [`Self::material`] and to the
    /// trace's surface input ([`Self::traced_material`],
    /// [`effects::SceneEffects::surface_scene`]).
    /// Appended last for the postcard reason of [`Self::tools`], and `#[serde(default)]` for the
    /// `scene.json` reason (an old job file reads as "no effects").
    #[serde(default)]
    pub effects: effects::SceneEffects,
    /// Camera image-plane roll in radians, around its unchanged forward
    /// direction. Appended for postcard; old JSON scene files default to zero.
    #[serde(default)]
    pub camera_roll: f32,
    /// The stone's shadow on the tray, appended for positional postcard decoding.
    /// Old JSON scenes retain the unshadowed tray.
    #[serde(default)]
    pub stone_shadow: bool,
    /// The tray's head-on reflectance `R0`, `0.0..=1.0`: the surface under the stone
    /// becomes glossy with a Schlick reflectance rising to 1 at grazing angles; `0.0` is the
    /// matte tray. Appended last for positional postcard decoding (four bytes, always written
    /// on the wire); old JSON scenes retain the matte tray.
    #[serde(default)]
    pub tray_reflection: f32,
    /// The turn of the HDR panorama: the map's own yaw in radians and whether it also turns
    /// with the camera, see `HdrOrientation::rotation_for` (the worker gives the lookups the
    /// rotation for this scene's own [`Self::yaw`]). Ignored unless [`Self::environment`] is an
    /// HDR map. Appended last for positional postcard decoding (five bytes, always written on the
    /// wire); old JSON scenes and unturned ones, which leave the key out, keep the map as decoded.
    /// It is deliberately not part of [`HdrEnvironment`], which names the map asset alone.
    #[serde(default)]
    pub hdr_orientation: HdrOrientation,
    /// The stone estimator every engine of this frame runs, the viewer's choice: a worker
    /// traces with it, never with its own process default, so a frame split between the viewer
    /// and workers runs one estimator. Appended last for positional postcard decoding (one
    /// varint byte: 0 `Branching`, 1 `ExitCollection`; variant order is wire-load-bearing, append
    /// only). `#[serde(default)]`: a JSON scene or job written before the field reads as
    /// Branching, which is what it was rendered with.
    #[serde(default)]
    pub estimator: pleochroma::optics::raytracer::Estimator,
    /// Where the orbit centre (the stone) sits in the picture, in image half-heights: `x` to
    /// the right, `y` up, in the picture's own axes after the roll. The eye moves parallel to
    /// the image plane (`pleochroma::optics::raytracer::Camera::with_pan`), so the stone is
    /// off-centre and seen from a slightly shifted point of view. `[0.0, 0.0]` is the centred
    /// camera, bit-identical to a build without the field. Appended last for positional
    /// postcard decoding (eight bytes, always written on the wire); `#[serde(default)]`, and
    /// left out of human-readable output while centred: an old JSON scene or job reads as
    /// centred. [`SceneState::validate`] refuses a non-finite component or one above
    /// `pleochroma::optics::raytracer::MAX_CAMERA_PAN`
    /// (`scene_numbers_the_worker_used_to_check_are_still_refused`).
    #[serde(default)]
    pub camera_pan: [f32; 2],
    /// The stone's pose on the tray in degrees: tilt, turn and spin
    /// (`pleochroma::render_setup::StonePose`). `[0.0, 0.0, 0.0]` is the stone as designed,
    /// bit-identical to a build without the field. Appended last for positional postcard
    /// decoding (twelve bytes, always written on the wire); `#[serde(default)]`, and left out of
    /// human-readable output at identity: an old JSON scene or job reads as identity.
    /// [`SceneState::validate`] refuses a non-finite component
    /// (`scene_numbers_the_worker_used_to_check_are_still_refused`); a worker clamps the rest
    /// into the pose ranges.
    #[serde(default)]
    pub stone_pose: [f32; 3],
}

/// The default head-shadow radius (`16.0` degrees), the serde default of
/// [`SceneState::head_shadow_deg`].
#[must_use]
pub const fn default_head_shadow_deg() -> f32 {
    pleochroma::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG
}

/// The unscaled surface-glare value (`1.0`), the serde default of
/// [`SceneState::surface_glare`].
#[must_use]
pub const fn default_surface_glare() -> f32 {
    1.0
}

impl SceneState {
    /// The material to trace: [`Self::material`] with the design's inclusions and play-of-color
    /// applied ([`effects::SceneEffects::apply_to_material`]); borrowed and untouched without
    /// effects.
    #[must_use]
    pub fn traced_material(&self) -> std::borrow::Cow<'_, GemMaterial> {
        self.effects.apply_to_material(&self.material)
    }

    /// The HDR panorama this scene is lit by, if any.
    #[must_use]
    pub const fn hdr(&self) -> Option<&HdrEnvironment> {
        match &self.environment {
            SceneEnvironment::Studio => None,
            SceneEnvironment::Hdr(hdr) => Some(hdr),
        }
    }

    /// Whether this scene has what the two tray options need.
    ///
    /// The analytic rig (no HDR panorama), a backdrop above zero and a lighting preset that
    /// [`LightingPreset::tray_options_apply`] accepts, as [`TrayLight`] judges them. This is the
    /// scope of the Stone Shadow (`stone_shadow`) and of the Tray Reflection
    /// (`tray_reflection`): [`Self::validate`] refuses a scene outside it that asks for either.
    #[must_use]
    pub const fn lit_by_studio_backdrop(&self) -> bool {
        TrayLight {
            hdr: self.hdr().is_some(),
            preset: self.lighting_preset,
            backdrop: self.backdrop,
        }
        .is_lit()
    }

    /// Clears the tray options a scene built from a viewer's preferences cannot carry, and
    /// says whether it cleared one.
    ///
    /// Outside [`Self::lit_by_studio_backdrop`] the Stone Shadow and the Tray Reflection are
    /// switched off; inside it nothing changes. The preferences the scene was built from are
    /// not touched, so the choice is back under a light that takes it. A reflectance outside
    /// `0.0..=1.0` is no preference and stays, so [`Self::validate`] still refuses it.
    ///
    /// This is for the sender of a preference. A scene that was received, or one that asks
    /// for an option explicitly, is checked with [`Self::validate`] as it is.
    pub fn drop_tray_options_out_of_scope(&mut self) -> bool {
        if self.lit_by_studio_backdrop() {
            return false;
        }
        let shadow_dropped = std::mem::take(&mut self.stone_shadow);
        let reflection_dropped = self.tray_reflection > 0.0 && self.tray_reflection <= 1.0;
        if reflection_dropped {
            self.tray_reflection = 0.0;
        }
        shadow_dropped || reflection_dropped
    }
}

/// A scene's environment. Variant order is wire-load-bearing; append only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum SceneEnvironment {
    /// The analytic studio rig: [`SceneState::lighting_preset`] at
    /// [`SceneState::light_yaw`]/[`SceneState::light_pitch`] with
    /// [`SceneState::backdrop`].
    #[default]
    Studio,
    /// An equirectangular HDR panorama, lit exactly as the viewer lights it
    /// (`pleochroma::optics::raytracer::EnvironmentSource::HdrMap` at
    /// [`SceneState::exposure`]): the lighting preset, light angles and backdrop do not apply.
    Hdr(HdrEnvironment),
}

/// An HDR panorama named by content, never by path: a worker that lacks the bytes asks
/// for them (`StreamEvent::NeedAsset`, see `crate::messages::asset`).
///
/// Carries no rotation or intensity of its own: the map is the asset as decoded, in its own
/// orientation (the scene turns it with [`SceneState::hdr_orientation`]), and the scene's
/// [`SceneState::exposure`] (unmetered) is the only exposure.
/// The renderer applies it where the map's radiance is looked up
/// (`EnvironmentSource::HdrMap::exposure`), so the raw sums and the final
/// pictures a worker sends carry it alike and the viewer never applies it again. What the
/// worker must reproduce bit for bit is the decoded map itself, which
/// `pleochroma::renderer::env_map::environment_from_hdr_bytes` builds identically on every
/// node from the same bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HdrEnvironment {
    /// SHA-256 of the exact `.hdr` file bytes (`crate::messages::content_hash`).
    pub content_hash: [u8; 32],
    /// The decoded map's width in texels -- lets a server refuse an over-limit map
    /// before asking for its bytes, and cross-check the decode.
    pub width: u32,
    /// The decoded map's height in texels.
    pub height: u32,
}
