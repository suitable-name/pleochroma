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
    /// Tone-mapping exposure multiplier.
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
    /// Tray radiance at exposure 1 of the surface below the girdle plane, seen by every
    /// escape (a primary miss and an exit at any bounce), resolved by the sender with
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
    /// Bounded by `pleochroma::geometry::MAX_TOOL_PRIMITIVES` and validated by the worker.
    #[serde(default)]
    pub tools: Vec<ToolPrimitive>,
    /// The material's fluorescent emitters, beside [`Self::material`] rather than
    /// inside it; empty for a non-fluorescent material, which then costs one zero length
    /// byte on the wire and renders bit-identically to a build without the field. A
    /// scene with any emitter (or a UV lamp preset) is traced on the CPU only.
    ///
    /// Appended last for the same postcard reason as [`Self::tools`], and
    /// `#[serde(default)]` for the same `scene.json` reason. Bounded and validated by
    /// the worker (`Fluorescence::validate`).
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
    /// centred. A worker refuses a non-finite component or one above
    /// `pleochroma::optics::raytracer::MAX_CAMERA_PAN`.
    #[serde(default)]
    pub camera_pan: [f32; 2],
    /// The stone's pose on the tray in degrees: tilt, turn and spin
    /// (`pleochroma::render_setup::StonePose`). `[0.0, 0.0, 0.0]` is the stone as designed,
    /// bit-identical to a build without the field. Appended last for positional postcard
    /// decoding (twelve bytes, always written on the wire); `#[serde(default)]`, and left out of
    /// human-readable output at identity: an old JSON scene or job reads as identity. A worker
    /// refuses a non-finite component and clamps the rest into the pose ranges.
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

    /// Whether this scene is lit by a studio light with a backdrop: not an HDR panorama, the
    /// backdrop above zero, and a lighting preset that is neither the Aset lamp nor a UV lamp.
    ///
    /// This is the scope of the Stone Shadow (`stone_shadow`) and of the Tray Reflection
    /// (`tray_reflection`): both need paper under the stone to cast onto or to reflect, lit by
    /// the analytic rig, so every other lighting is refused for a scene that asks for either.
    #[must_use]
    pub fn lit_by_studio_backdrop(&self) -> bool {
        let unlit = self.hdr().is_some()
            || self.backdrop <= 0.0
            || self.lighting_preset == LightingPreset::Aset
            || self.lighting_preset.is_uv_lamp();
        !unlit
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
