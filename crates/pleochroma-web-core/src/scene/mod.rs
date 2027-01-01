//! [`SceneSpec`]: a render scene as plain serde data, and [`OwnedScene`], which builds
//! from it exactly the scene the desktop builds for the same settings.
//!
//! # Same scene as the desktop
//!
//! The desktop's live render loop (`apps/pleochroma-cut/src/bridge/render_thread`)
//! assembles a frame from its settings in this order, and [`OwnedScene::build`] does the
//! same with the same public `pleochroma` calls:
//!
//! 1. **Material.** Use the linked design's override
//!    (`pleochroma_editor::material_lookup::StoneMaterial::rendered`), or look up the name
//!    with `render_setup::find_material`. Then apply `render_setup::apply_material_overrides`
//!    using the width measured by
//!    `render_setup::measure_model_width` (`render_setup::needs_model_width` is true for
//!    every material).
//! 2. **Finishes.** All polished, or `geometry::girdle::girdle_facet_finishes` for the
//!    design's frosted-girdle effect (`StoneRenderEffects::girdle_frosted`).
//! 3. **Camera.** [`CameraSpec::camera`], which is
//!    `Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)`.
//! 4. **Environment.** An HDR map when one is loaded, else
//!    `preset.studio(exposure, light_yaw, light_pitch).with_backdrop(backdrop.resolve(preset,
//!    light_yaw, light_pitch))` (the lit tray's radiance under that preset and pose), turned
//!    for the camera of step 3 (`EnvironmentSource::for_viewer`): the zenith of the Grading
//!    tray and of the Contrast view points to the viewer, every other light stays as it is.
//!    This is the one place the browser and the phone turn a light; every frame they draw,
//!    on the CPU or on a GPU, reads the stored description.
//!
//! The one deliberate difference: an unresolvable material is a [`SceneError`] here,
//! where the desktop suspends its render loop on the same condition
//! (`SuspensionFlags::material_unresolved`) and never reaches its diamond fallback.

use std::{fmt, sync::Arc};

use pleochroma::{
    geometry::GpuFacetPlane,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, FacetFinish, build_plane_soa},
    },
    render_setup::MaterialOverrides,
    renderer::env_map::{EnvRotation, EnvironmentMap, HdrOrientation},
    simd::PlanesSoA32,
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
use pleochroma::{
    optics::raytracer::{DEFAULT_FOV_DEG, LightingPreset},
    render_setup::Backdrop,
};
#[cfg(test)]
use pleochroma_cut_core::native::try_gem_material_from_custom_snapshot;
#[cfg(test)]
use pleochroma_formats::native::CustomMaterialSnapshot;

mod custom_spec;
mod design_effects;
mod design_material;
mod effects;
mod engine;
mod geometry;
mod material_inclusions;
mod material_spec;
mod material_zoning;
mod orientation;
mod owned_access;
mod physics_color;
mod resolve;
mod view_spec;
pub use custom_spec::{CustomMaterialSpec, RayBandsSpec};
pub use design_effects::design_effects_spec;
pub use design_material::DesignMaterialOverrides;
pub use effects::{EdgeSpec, EffectsSpec, MachineSpec};
pub use engine::{
    SceneTarget, deliver_scene, ray_approximation_notice_for, ray_approximation_notice_of_spec,
};
pub use geometry::{GeometrySceneSpec, validate_tools};
pub use material_inclusions::MaterialInclusionsSpec;
pub use material_spec::{MaterialSpec, MaterialSpecProblem};
pub use material_zoning::zoning_list_of;
pub use physics_color::{
    GLOW_FIGURES_NOTE, glow_figures_note, library_physics_color, ray_refusal_of_spec,
};
pub use resolve::{linked_override, resolve_finishes, resolve_scene_material};
pub use view_spec::{CameraSpec, LightingSpec};

#[cfg(test)]
mod camera_tests;
#[cfg(test)]
mod hdr_turn_tests;
#[cfg(test)]
mod material_inclusions_tests;
#[cfg(test)]
mod material_zoning_tests;
#[cfg(test)]
mod physics_color_tests;
#[cfg(test)]
mod physics_flag_tests;
#[cfg(test)]
mod tests;

/// The largest frame, in pixels, a scene may ask for: a 4096 x 4096 export (the PNG
/// export caps the long edge at 4096 px).
pub const MAX_FRAME_PIXELS: u64 = 4096 * 4096;

/// The unscaled surface glare, the desktop's `DEFAULT_SURFACE_GLARE`.
pub const DEFAULT_SURFACE_GLARE: f32 = 1.0;

/// One facet plane as plain data: exactly `GpuFacetPlane`'s two fields (`n . x + d <= 0`
/// is inside the stone).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlaneData {
    /// Outward unit normal.
    pub normal: [f32; 3],
    /// Plane offset.
    pub d: f32,
}

impl From<GpuFacetPlane> for PlaneData {
    fn from(plane: GpuFacetPlane) -> Self {
        Self {
            normal: plane.normal,
            d: plane.d,
        }
    }
}

impl From<PlaneData> for GpuFacetPlane {
    /// Copies the fields verbatim (no renormalisation), so a plane survives the round
    /// trip bit for bit.
    fn from(plane: PlaneData) -> Self {
        Self {
            normal: plane.normal,
            d: plane.d,
        }
    }
}

/// Converts a plane list to its plain-data form.
#[must_use]
pub fn planes_to_data(planes: &[GpuFacetPlane]) -> Vec<PlaneData> {
    planes.iter().copied().map(PlaneData::from).collect()
}

/// Per-facet surface finish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FinishSpec {
    /// Every facet polished (the design's frosted-girdle effect off).
    #[default]
    AllPolished,
    /// The girdle band frosted, classified by `girdle_facet_finishes` exactly like the
    /// desktop's `GirdleFinishCache` (the frosted-girdle effect on).
    FrostedGirdle,
    /// An explicit per-plane list, `true` = frosted, in plane order. A shorter list is
    /// padded with polished facets, like `FrameScene::facet_finishes`.
    PerFacet(Vec<bool>),
}

/// The render-time material controls, field for field `render_setup::MaterialOverrides`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct MaterialOverridesSpec {
    /// Inclusion scattering `sigma_s`; `0.0` is off.
    pub inclusion_sigma_s: f32,
    /// Crystal-axis override; `None` is "as cut".
    pub c_axis_override: Option<[f32; 3]>,
    /// Facet edge rounding radius; `0.0` is off.
    pub edge_rounding_radius: f32,
    /// Girdle width in millimetres for the absorption scale; `0.0` is off.
    pub stone_width_mm: f32,
    /// Second crystal-axis direction of a biaxial stone (the alpha axis); `None` is the
    /// arbitrary completion. Applied only to a biaxial material. Wire version 25.
    pub c_axis_second: Option<[f32; 3]>,
}

impl MaterialOverridesSpec {
    /// The `render_setup::MaterialOverrides` this describes.
    #[must_use]
    pub fn to_overrides(self) -> MaterialOverrides {
        MaterialOverrides {
            inclusion_sigma_s: self.inclusion_sigma_s,
            c_axis_override: self.c_axis_override.map(glam::Vec3::from_array),
            alpha_axis_override: self.c_axis_second.map(glam::Vec3::from_array),
            edge_rounding_radius: self.edge_rounding_radius,
            stone_width_mm: self.stone_width_mm,
        }
    }
}

/// Everything a render Worker needs to trace a frame, as plain data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneSpec {
    /// The stone's facet planes.
    pub planes: Vec<PlaneData>,
    /// Facet finishes.
    pub finishes: FinishSpec,
    /// The material.
    pub material: MaterialSpec,
    /// The camera.
    pub camera: CameraSpec,
    /// Studio lighting. When `hdr_id` is set only its `exposure` applies (unmetered, as on
    /// the desktop): it scales the map's radiance.
    pub lighting: LightingSpec,
    /// Maximum ray bounces.
    pub max_bounces: u32,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// The HDR map lighting this scene (sent earlier as `ToWorker::HdrMap`), or `None`
    /// for the studio rig.
    pub hdr_id: Option<u64>,
}

impl SceneSpec {
    /// `width * height`.
    #[must_use]
    pub const fn pixel_count(&self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

/// A still picture's scene under `live`'s light.
///
/// It keeps `live`'s material, lighting (exposure and backdrop included), finishes, bounces
/// and HDR map, and replaces the planes with `planes`, the camera with `pose` and the frame
/// with `edge` x `edge`. The caller sets a design's own finishes on the result when the still
/// shows another stone.
#[must_use]
pub fn still_spec(
    live: &SceneSpec,
    planes: Vec<PlaneData>,
    pose: CameraSpec,
    edge: u32,
) -> SceneSpec {
    SceneSpec {
        planes,
        camera: pose,
        width: edge,
        height: edge,
        ..live.clone()
    }
}

/// Why a [`SceneSpec`] could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SceneError {
    /// This stone's pattern cannot be rendered safely.
    InvalidColorPattern(String),
    /// The custom materials' inclusion records are inconsistent or implausible
    /// ([`MaterialSpec::validate`]).
    InvalidMaterialInclusions(String),
    /// The custom materials' color zones are inconsistent or implausible ([`MaterialSpec::validate`]).
    InvalidMaterialZoning(String),
    /// The resolved material fails `GemMaterial::validate` (scattering values, crystal axes,
    /// birefringence or biaxial offset).
    InvalidMaterial(String),
    /// The spec has no planes, so there is no stone.
    NoPlanes,
    /// A zero or oversized frame (see [`MAX_FRAME_PIXELS`]).
    BadFrameSize {
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
    },
    /// The material name resolves to nothing in the catalogue or the custom list.
    UnknownMaterial {
        /// The name that did not resolve.
        name: String,
    },
    /// The spec names an HDR map the Worker does not hold.
    MissingHdr {
        /// The missing map's id.
        id: u64,
    },
    /// A per-facet finish list longer than the plane list.
    TooManyFinishes {
        /// Finish entries.
        finishes: usize,
        /// Planes.
        planes: usize,
    },
    /// The camera's angles or distance do not make a camera (the reason in plain words).
    InvalidCamera(String),
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidColorPattern(message) => {
                write!(f, "invalid stone color pattern: {message}")
            }
            Self::InvalidMaterialInclusions(message) => {
                write!(f, "invalid custom material inclusions: {message}")
            }
            Self::InvalidMaterialZoning(message) => {
                write!(f, "invalid custom material zoning: {message}")
            }
            Self::InvalidMaterial(message) => write!(f, "scene.material is invalid: {message}"),
            Self::NoPlanes => write!(f, "the scene has no facet planes to render"),
            Self::BadFrameSize { width, height } => write!(
                f,
                "a {width}x{height} frame is outside the supported size (1 to \
                 {MAX_FRAME_PIXELS} pixels)"
            ),
            Self::UnknownMaterial { name } => write!(
                f,
                "the material '{name}' is not a built-in preset or a loaded custom material"
            ),
            Self::MissingHdr { id } => write!(
                f,
                "the scene uses HDR map {id}, which this worker has not loaded"
            ),
            Self::TooManyFinishes { finishes, planes } => write!(
                f,
                "{finishes} facet finishes were given for {planes} planes"
            ),
            Self::InvalidCamera(message) => write!(f, "scene.camera is invalid: {message}"),
        }
    }
}

impl std::error::Error for SceneError {}

/// The environment an [`OwnedScene`] traces against: the analytic rig, or a shared
/// HDR map at the scene's plain (unmetered) exposure, turned by the scene's HDR rotation,
/// as the desktop lights it.
enum OwnedEnvironment {
    Studio(EnvironmentSource<'static>),
    Hdr(Arc<EnvironmentMap>, f32, EnvRotation),
}

/// A built scene that owns its planes, finishes, material, camera and environment, and
/// lends out a `FrameScene` for the tracer.
///
/// Also owns the plane `SoA` arena the tracer's intersection scan needs
/// ([`Self::plane_soa`]), built once per scene rather than once per chunk.
pub struct OwnedScene {
    engine: pleochroma::renderer::engine::EngineSpec,
    ray_prep: std::sync::OnceLock<
        Result<
            pleochroma::renderer::whitted::WhittedPrep<'static>,
            pleochroma::renderer::whitted::WhittedDecline,
        >,
    >,
    tools: Vec<pleochroma::geometry::tool::ToolPrimitive>,
    planes: Vec<GpuFacetPlane>,
    finishes: Vec<FacetFinish>,
    /// `finishes` with every ground facet word of the effects folded in as frosted: what the
    /// Ray-Traced engine reads (the path tracer merges the words itself). Rebuilt by
    /// `set_effects`.
    ray_finishes: Vec<FacetFinish>,
    material: GemMaterial,
    camera: Camera,
    environment: OwnedEnvironment,
    /// The lighting settings the scene was built with, read by the optical diagnostics
    /// environment at unit exposure.
    lighting: LightingSpec,
    /// The HDR map's orientation: its own turn and whether it follows the camera.
    hdr_orientation: HdrOrientation,
    max_bounces: u32,
    width: u32,
    height: u32,
    plane_soa: PlanesSoA32,
    /// The material's emitters; empty (the default) traces exactly as before.
    fluorescence: Fluorescence,
    /// The design's render physics (`set_effects`); the default is "no effects".
    effects: effects::AppliedEffects,
}

impl OwnedScene {
    /// Builds the scene `spec` describes, exactly as the desktop builds it for the same
    /// settings (see the module doc comment).
    ///
    /// `hdr` is the map for `spec.hdr_id` when that is set; it is shared, never copied
    /// (a decoded 8K map is hundreds of MiB). A map passed for a spec without `hdr_id`
    /// is ignored.
    ///
    /// # Errors
    ///
    /// See [`SceneError`].
    pub fn build(spec: &SceneSpec, hdr: Option<Arc<EnvironmentMap>>) -> Result<Self, SceneError> {
        if spec.planes.is_empty() {
            return Err(SceneError::NoPlanes);
        }
        if spec.width == 0 || spec.height == 0 || spec.pixel_count() > MAX_FRAME_PIXELS {
            return Err(SceneError::BadFrameSize {
                width: spec.width,
                height: spec.height,
            });
        }
        let planes: Vec<GpuFacetPlane> = spec.planes.iter().copied().map(Into::into).collect();
        let material = resolve_scene_material(&spec.material, &planes)?;
        let finishes = resolve_finishes(&spec.finishes, &planes)?;
        let camera = spec
            .camera
            .camera()
            .map_err(|error| SceneError::InvalidCamera(error.to_string()))?;
        let environment = match spec.hdr_id {
            Some(id) => OwnedEnvironment::Hdr(
                hdr.ok_or(SceneError::MissingHdr { id })?,
                spec.lighting.exposure,
                spec.lighting.hdr_rotation_for(spec.camera.yaw),
            ),
            None => OwnedEnvironment::Studio(
                spec.lighting
                    .studio_environment()
                    .for_viewer(camera.forward),
            ),
        };
        let plane_soa = build_plane_soa(&planes);
        Ok(Self {
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            ray_prep: std::sync::OnceLock::new(),
            tools: Vec::new(),
            planes,
            ray_finishes: finishes.clone(),
            finishes,
            material,
            camera,
            environment,
            lighting: spec.lighting,
            hdr_orientation: spec.lighting.hdr_orientation(),
            max_bounces: spec.max_bounces,
            width: spec.width,
            height: spec.height,
            plane_soa,
            fluorescence: spec.material.physics_color.clone(),
            effects: effects::AppliedEffects::default(),
        })
    }

    /// [`Self::build`] for a caller that holds the session's [`CustomMaterialSpec`]s (the
    /// materials with their physics recipes): the traced material's recipe fills the scene's
    /// fluorescence ([`CustomMaterialSpec::fluorescence`]), the way the desktop's render
    /// context carries `active_fluorescence` beside `physics_color()`. A traced material that
    /// is not among `customs` (a catalogue name) builds exactly like [`Self::build`].
    ///
    /// # Errors
    ///
    /// See [`SceneError`].
    pub fn build_with_customs(
        spec: &SceneSpec,
        hdr: Option<Arc<EnvironmentMap>>,
        customs: &[CustomMaterialSpec],
    ) -> Result<Self, SceneError> {
        let traced = customs
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&spec.material.name));
        let mut scene = Self::build(spec, hdr)?;
        if let Some(custom) = traced.filter(|c| c.is_physics_color()) {
            scene.fluorescence = custom.fluorescence();
        }
        Ok(scene)
    }

    /// Replaces the scene's fluorescence (empty for none).
    #[must_use]
    pub fn with_fluorescence(mut self, fluorescence: Fluorescence) -> Self {
        self.ray_prep.take();
        self.fluorescence = fluorescence;
        self
    }
}
