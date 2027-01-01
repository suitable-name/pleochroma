//! Which stones may use the path cache (guide section 8.1).
//!
//! The decision is per render and per stone, never per pixel: a stone with anything the cached
//! branch tree does not reproduce is traced by the path tracer in full. Everything the records
//! reproduce (dispersion, uniaxial and biaxial modes, polarization, absorption, edge rounding)
//! stays eligible. A color-zoned stone is refused by [`check_material`]: a record holds the
//! optical depth of one absorption tensor, and a zoned stone has one per zone.
//!
//! [`check_eligibility`] returns the first rule a stone breaks as a [`PathCacheOff`]; its
//! [`PathCacheOff::message`] is the text the log line and the interface show.
//!
//! The GPU frame's `classify_material` is not used: it only picks a kernel class, while the rules
//! here read the material's scattering, inclusion and look fields directly.

use std::fmt;

use crate::{
    geometry::tool::ToolPrimitive,
    optics::{
        fluorescence::Fluorescence,
        materials::{GemMaterial, MaterialLook},
        raytracer::{
            FacetFinish,
            surface::{PreparedSurface, SurfaceScene},
            transport::{PreparedMaterial, PreparedMaterialError},
        },
    },
    renderer::{
        frame_scene::{FrameScene, SceneError, StoneExtras},
        scene_admission::ValidatedScene,
    },
};

/// Why a stone cannot use the path cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathCacheOff {
    /// A shared frame invariant failed.
    InvalidScene(SceneError),
    /// The cache's records describe a different scene or optics-table mode.
    SourceMismatch,
    /// Storage for the frame's cache tiles could not be reserved.
    TileAllocation,
    /// An escape must retain its position to locate the light on the paper.
    StoneShadow,
    /// The tray reflection sends an escape back into the scene along a floor bounce; the cache
    /// records end at the first escape.
    TrayReflection,
    /// The material has a Henyey-Greenstein haze (a scattering medium, opal's milky body).
    ScatteringMedium,
    /// The material has oriented inclusions or a domain structure with a phase function.
    OrientedInclusions,
    /// The material is one whose look is a design effect (opal, labradorite, moonstone).
    MaterialLook,
    /// A facet is frosted or ground.
    FrostedFacets,
    /// A facet has a polish with roughness, whose micro-normal halo the records do not carry.
    RoughPolish,
    /// The edges are abraded.
    AbradedEdges,
    /// The stone has concave tiers (tool volumes subtracted from the polyhedron).
    ConcaveTiers,
    /// The material fluoresces.
    Fluorescence,
    /// The stone has color zones: a record holds the optical depth of one absorption tensor.
    ZonedColor,
}

impl PathCacheOff {
    /// The sentence the log line and the interface show.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidScene(error) => error.message(),
            Self::TileAllocation => "Path cache off: unable to reserve tile storage",
            Self::SourceMismatch => {
                "Path cache off: the cache was built for a different scene or optics-table mode"
            }
            Self::ScatteringMedium => "Path cache off: the material scatters light",
            Self::OrientedInclusions => "Path cache off: the stone has oriented inclusions",
            Self::MaterialLook => "Path cache off: the material has a play-of-color look",
            Self::FrostedFacets => "Path cache off: the stone has frosted facets",
            Self::RoughPolish => "Path cache off: the polish has roughness",
            Self::AbradedEdges => "Path cache off: the stone has abraded edges",
            Self::ConcaveTiers => "Path cache off: the stone has concave tiers",
            Self::Fluorescence => "Path cache off: the material glows under its own emission",
            Self::StoneShadow => {
                "Path cache off: the stone shadow needs exit positions the cache does not keep."
            }
            Self::TrayReflection => {
                "Path cache off: the tray reflection needs paths the cache does not keep."
            }
            Self::ZonedColor => "Path cache off: the stone has color zones",
        }
    }
}

impl fmt::Display for PathCacheOff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidScene(error) => write!(f, "{error}"),
            _ => f.write_str(self.message()),
        }
    }
}

impl std::error::Error for PathCacheOff {}

impl From<PreparedMaterialError> for SceneError {
    fn from(error: PreparedMaterialError) -> Self {
        match error {
            PreparedMaterialError::Material(problem) => Self::Material(problem),
            PreparedMaterialError::Zoning(_) | PreparedMaterialError::ZonedPathScale => {
                Self::Zoning
            }
        }
    }
}

impl From<PreparedMaterialError> for PathCacheOff {
    fn from(error: PreparedMaterialError) -> Self {
        Self::InvalidScene(error.into())
    }
}

/// What the eligibility rules read about a render.
#[derive(Clone, Copy)]
pub struct StoneTraits<'x> {
    /// The stone's material.
    pub material: &'x GemMaterial,
    /// The per-facet finish list of the scene.
    pub facet_finishes: &'x [FacetFinish],
    /// The tool volumes subtracted from the polyhedron (empty for a convex stone).
    pub tools: &'x [ToolPrimitive],
    /// The fluorescent emitters beside the material.
    pub fluorescence: &'x Fluorescence,
    /// The surface finish of the facets and edges.
    pub surface: SurfaceScene<'x>,
}

/// Checks the rules a material alone decides: the first one it breaks, in the order color zones,
/// scattering, oriented inclusions, a play-of-color look.
///
/// The branch tree of a cache is built only for a material that passes: its records carry
/// absorption as the optical depth of one tensor, and a scattering medium has no Beer-Lambert
/// segment.
///
/// # Errors
///
/// Returns the first rule the material breaks.
pub fn check_material(material: &GemMaterial) -> Result<(), PathCacheOff> {
    PreparedMaterial::validate_for_transport(material)?;
    if material.zoning.is_some() {
        return Err(PathCacheOff::ZonedColor);
    }
    if material.scattering_sigma_s > 0.0 {
        return Err(PathCacheOff::ScatteringMedium);
    }
    if material.oriented_inclusions().is_some() {
        return Err(PathCacheOff::OrientedInclusions);
    }
    if !MaterialLook::of(&material.name).is_none() {
        return Err(PathCacheOff::MaterialLook);
    }
    Ok(())
}

pub(crate) fn check_frame(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
) -> Result<(), PathCacheOff> {
    let checked = ValidatedScene::new(scene, extras).map_err(PathCacheOff::InvalidScene)?;
    check_frame_surface(scene, extras, &checked.prepare_surface())
}

pub(crate) fn check_frame_surface(
    scene: &FrameScene<'_>,
    extras: StoneExtras<'_>,
    surface: &PreparedSurface<'_, '_>,
) -> Result<(), PathCacheOff> {
    if scene.environment.tray_shadow().is_some() {
        return Err(PathCacheOff::StoneShadow);
    }
    if scene.environment.tray_mirror().is_some() {
        return Err(PathCacheOff::TrayReflection);
    }
    check_with_surface(scene.material, extras, surface)
}

/// Checks the rules of guide section 8.1; `Ok` means the stone may use the cache.
///
/// # Errors
///
/// Returns the first rule the stone breaks.
pub fn check_eligibility(traits: &StoneTraits<'_>) -> Result<(), PathCacheOff> {
    let surface = PreparedSurface::new(traits.facet_finishes, traits.surface, usize::MAX);
    check_with_surface(
        traits.material,
        StoneExtras {
            tools: traits.tools,
            fluorescence: traits.fluorescence,
            surface: traits.surface,
        },
        &surface,
    )
}

fn check_with_surface(
    material: &GemMaterial,
    extras: StoneExtras<'_>,
    surface: &PreparedSurface<'_, '_>,
) -> Result<(), PathCacheOff> {
    check_material(material)?;
    if !extras.tools.is_empty() {
        return Err(PathCacheOff::ConcaveTiers);
    }
    if surface.has_frosted() {
        return Err(PathCacheOff::FrostedFacets);
    }
    if surface.has_rough_polish() {
        return Err(PathCacheOff::RoughPolish);
    }
    if surface.surface().edge.active() {
        return Err(PathCacheOff::AbradedEdges);
    }
    if !extras.fluorescence.is_empty() {
        return Err(PathCacheOff::Fluorescence);
    }
    Ok(())
}
