//! Surface finish: polish quality, scratches and ground facets.
//!
//! A facet is perfectly polished (the exact interface physics, a Dirac-delta specular event),
//! really polished (the same, plus a halo of total integrated scatter, stretched perpendicular to
//! the polishing scratches), or ground (a GGX rough dielectric). The pieces:
//!
//! - [`ggx`]: the anisotropic GGX distribution, masking functions and the visible-normal sampler;
//! - [`tis`]: the total integrated scatter of a polish of RMS roughness `Rq`;
//! - [`facet_surface`]: [`FacetSurface`], the packed per-facet word the GPU reads too, and the
//!   polish presets;
//! - [`sweep`]: the faceting machine and the sweep of the stone across the lap, which turn the
//!   facet's orientation into a scratch direction;
//! - [`ground`] and [`compensation`]: the ground facet's bounce, its next-event estimation, and
//!   the tabulated energy compensation of its single-scatter lobe;
//! - [`dispatch`]: the hooks the bounce loop calls before and after a facet's interface event;
//! - [`edge`]: the abraded-edge band and its TIS boost;
//! - [`finishes`]: the finish list a scene's ground surfaces are reported in.
//!
//! With the default [`SurfaceScene`] (no facet surfaces, no abrasion) the hooks return their
//! inputs unchanged, so an ideal facet traces bit for bit as without this module. Frosted facets
//! still take the GGX ground lobe.
//!
//! The WGSL twins are written against these expressions and draw from the same RNG streams,
//! named below.

use std::sync::Arc;

pub mod compensation;
pub mod dispatch;
pub mod edge;
pub mod facet_surface;
pub mod finishes;
pub mod ggx;
pub mod ground;
pub mod micro;
pub mod sweep;
pub mod tis;

#[cfg(test)]
mod tests_ground;
#[cfg(test)]
mod tests_lobe;
#[cfg(test)]
mod tests_plumbing;

pub use edge::EdgeAbrasion;
pub use facet_surface::{
    DEFAULT_GROUND_ALPHA, DEFAULT_SCRATCH_STRENGTH, FacetSurface, PolishPreset, SurfaceKind,
    effective_anisotropy, halo_alpha,
};
pub use finishes::{PreparedSurface, merged_facet_finishes};
pub use ggx::GgxLobe;
pub use ground::{GroundCtx, GroundFrame, GroundInterface, GroundParams, GroundSample};
pub use sweep::{FacetingMachine, ScratchBasis, SweepPreset, SweepRange};

pub(crate) use edge::EdgeBand;
pub(crate) use ground::{GroundBounce, apply_ground_bounce};

// The tracer's one unit-draw form (`sampling::unit_draw`), kept reachable as `surface::unit_draw`
// for the surface hooks and for `renderer::path_cache`.
pub(crate) use crate::optics::raytracer::sampling::unit_draw;

/// The draw that decides whether a polished event takes the halo branch.
pub(crate) const SURFACE_HALO_STREAM: u32 = 0x85EB_CA6B;

/// The first uniform number of the halo's visible-normal draw.
pub(crate) const SURFACE_VNDF_U_STREAM: u32 = 0xC2B2_AE35;

/// The second uniform number of the halo's visible-normal draw.
pub(crate) const SURFACE_VNDF_V_STREAM: u32 = 0xD6E8_FEB8;

/// The draw of the contact radius in the sweep, which turns into the scratch angle. The CPU and
/// the GPU twin draw the angle from this one stream.
pub(crate) const SURFACE_SWEEP_STREAM: u32 = 0xA136_AAAD;

/// The surface inputs of one trace: the facet surfaces parallel to the planes, the faceting
/// machine, the up and side directions the scratches are measured against, and the abraded-edge
/// setting.
///
/// Empty `facet_surfaces` and no abrasion is the ideal scene: every hook is skipped.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceScene<'a> {
    /// The surface of every facet, indexed like the planes; a missing entry is ideal.
    pub facet_surfaces: &'a [FacetSurface],
    /// The machine the scratch directions are derived from.
    pub machine: FacetingMachine,
    /// The directions the scratches are measured against: [`ScratchBasis::MODEL`] for a stone
    /// as designed, the stone's own rotated `+Y` and `+X` for a stone turned in the world.
    pub scratch: ScratchBasis,
    /// The abraded-edge band.
    pub edge: EdgeAbrasion,
}

impl SurfaceScene<'static> {
    /// No facet surfaces and no abrasion.
    pub const IDEAL: Self = Self {
        facet_surfaces: &[],
        machine: FacetingMachine::DEFAULT,
        scratch: ScratchBasis::MODEL,
        edge: EdgeAbrasion::NONE,
    };
}

impl SurfaceScene<'_> {
    /// `true` for an empty structured table and no abraded edge.
    #[must_use]
    pub fn is_ideal(&self) -> bool {
        self.facet_surfaces.is_empty() && !self.edge.active()
    }

    /// An owned copy of this scene that can leave the borrow's thread and be shared.
    ///
    /// The facet-surface table is copied once into an [`Arc`], so cloning the result (or sharing
    /// it between pictures of one design) never copies it again.
    #[must_use]
    pub fn to_owned_parts(self) -> OwnedSurfaceScene {
        OwnedSurfaceScene {
            facet_surfaces: Arc::from(self.facet_surfaces),
            machine: self.machine,
            scratch: self.scratch,
            edge: self.edge,
        }
    }
}

/// The owned form of a [`SurfaceScene`]: the same data, with the facet-surface table behind an
/// [`Arc`] instead of a borrow.
///
/// [`Self::as_ref`] gives the borrowed scene back, equal to the one it was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnedSurfaceScene {
    /// The surface of every facet, indexed like the planes (see [`SurfaceScene::facet_surfaces`]).
    pub facet_surfaces: Arc<[FacetSurface]>,
    /// The faceting machine.
    pub machine: FacetingMachine,
    /// The directions the scratches are measured against.
    pub scratch: ScratchBasis,
    /// The abraded-edge band.
    pub edge: EdgeAbrasion,
}

impl OwnedSurfaceScene {
    /// The ideal scene: no facet surfaces and no abrasion.
    #[must_use]
    pub fn ideal() -> Self {
        SurfaceScene::IDEAL.to_owned_parts()
    }

    /// The borrowed scene over this one's data.
    #[must_use]
    pub fn as_ref(&self) -> SurfaceScene<'_> {
        SurfaceScene {
            facet_surfaces: &self.facet_surfaces,
            machine: self.machine,
            scratch: self.scratch,
            edge: self.edge,
        }
    }
}

#[cfg(test)]
mod owned_tests {
    use super::{EdgeAbrasion, FacetSurface, OwnedSurfaceScene, ScratchBasis, SurfaceScene};
    use std::sync::Arc;

    #[test]
    fn the_owned_form_round_trips_through_as_ref() {
        let table = [FacetSurface::default(), FacetSurface::default()];
        let scene = SurfaceScene {
            facet_surfaces: &table,
            machine: super::FacetingMachine::DEFAULT,
            scratch: ScratchBasis::MODEL,
            edge: EdgeAbrasion::NONE,
        };
        let owned = scene.to_owned_parts();
        let back = owned.as_ref();
        assert_eq!(back.facet_surfaces, scene.facet_surfaces);
        assert_eq!(back.machine, scene.machine);
        assert_eq!(back.scratch, scene.scratch);
        assert_eq!(back.edge, scene.edge);
        assert_eq!(back.is_ideal(), scene.is_ideal());
        // A clone shares the table instead of copying it.
        let shared = owned.clone();
        assert!(Arc::ptr_eq(&shared.facet_surfaces, &owned.facet_surfaces));
        assert_eq!(shared, owned);
    }

    #[test]
    fn the_ideal_scene_is_ideal_in_both_forms() {
        let owned = OwnedSurfaceScene::ideal();
        assert!(owned.as_ref().is_ideal());
        assert_eq!(&*owned.facet_surfaces, [] as [FacetSurface; 0]);
    }
}
