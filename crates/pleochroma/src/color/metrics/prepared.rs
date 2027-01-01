//! Everything a metrics evaluation needs that does not depend on the camera pose.
//!
//! A tilt sweep evaluates the same stone 721 times, and only the camera frame differs between
//! the evaluations. [`PreparedEval`] holds the rest -- the plane arena, the stone's outline
//! (measured here or carried by the stone), the optics at the figure wavelength and at the two
//! wavelengths of Fire, and the frames of a pleochroic or zoned material -- so a sweep builds
//! it once and every pose, on any thread, only reads it. Each field is a pure function of
//! `(planes, tools, finishes, material)`, so building it once changes no result. No light is
//! prepared: the sky and head a figure is summed under are the caller's.

#[cfg(test)]
use super::ledger::PoseProbe;
use super::{
    finished::FinishedStone,
    ledger::{StoneOutline, crystal_at},
    model::{FIGURE_WAVELENGTH_NM, FIRE_BLUE_NM, FIRE_RED_NM},
    stone_arena::StoneArena,
    zone_path::{ZoneTrace, zones_are_pleochroic},
};
use std::borrow::Cow;

use crate::{
    color::principal_axes::PrincipalFrame,
    geometry::tool::PreparedTools,
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, build_plane_soa, refraction::boundary::BoundaryCrystal},
    },
    renderer::buffers::is_anisotropic,
    simd::PlanesSoA32,
};

/// What the ledger refracts with at one wavelength.
#[derive(Clone, Copy, Debug)]
pub(super) struct Optics {
    /// The index of a singly refracting stone (clamped to at least 1.1); the ordinary or
    /// middle index of the material for a birefringent one.
    pub(super) index: f32,
    /// The crystal of a birefringent stone, `None` for a singly refracting one.
    pub(super) crystal: Option<BoundaryCrystal>,
}

impl Optics {
    /// The optics of `material` at `wavelength_nm`, from its dispersion curves.
    fn at(material: &GemMaterial, wavelength_nm: f32) -> Self {
        Self {
            index: material.dispersion.evaluate(wavelength_nm).max(1.1),
            crystal: is_anisotropic(material).then(|| crystal_at(material, wavelength_nm)),
        }
    }
}

/// The pose-independent half of one metrics evaluation; see the module docs.
///
/// Plain data (no interior mutability outside the test probes), so a sweep shares one by
/// reference across its worker threads.
pub(super) struct PreparedEval<'a> {
    /// SIMD slab arena of the stone's planes: every ray any pose fires intersects it.
    plane_soa: PlanesSoA32,
    /// The tools subtracted from the polyhedron (empty for a planar stone), prepared once.
    tools: PreparedTools,
    /// The per-facet finishes, or EMPTY when no facet is frosted (an all-polished list is
    /// dropped on the way in, so a polished stone never reaches the frosted code at all).
    finishes: &'a [FacetFinish],
    /// The outline of the stone: the one it carries, else measured by this preparation.
    outline: Cow<'a, StoneOutline>,
    /// The index (at the d-line, clamped to at least 1.1) and, for a birefringent material,
    /// the crystal of the figure wavelength, which the ledger's chain solves every surface
    /// with.
    figure: Optics,
    /// The same at the two wavelengths of the dispersion of a leaf, the shorter first.
    fire: [Optics; 2],
    /// The material's principal frame when its absorption is pleochroic (`None` otherwise):
    /// what the face-up tone's per-axis path lengths are measured against.
    principal: Option<PrincipalFrame>,
    /// The zone kernel when the material's color zoning applies, `None` otherwise: what the
    /// face-up tone's per-zone path lengths are measured with.
    zones: Option<ZoneTrace>,
    /// Test probe, carried with the preparation: the poses and cells the pose tracer ran
    /// against this stone.
    #[cfg(test)]
    pose_probe: PoseProbe,
    /// Test probe: how many leaves have had their path followed at the two wavelengths of
    /// Fire against this stone.
    #[cfg(test)]
    leaf_retraces: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
thread_local! {
    /// Test probe: how many stones this thread has prepared.
    pub(super) static PREPARES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> PreparedEval<'a> {
    /// Prepares `geom` made of `material`; `None` when there are no planes to trace (every
    /// pose then reports the neutral placeholder values).
    ///
    /// Test-only: production callers always carry finishes and go through
    /// [`Self::new_finished`].
    #[cfg(test)]
    pub(super) fn new(
        geom: crate::geometry::tool::StoneGeometry<'a>,
        material: &GemMaterial,
    ) -> Option<Self> {
        Self::new_finished(FinishedStone::polished(geom), material)
    }

    /// [`Self::new`] for a stone whose facets carry `finishes` (`finishes[i]` for the plane
    /// `i`, tool `k` being facet `planes.len() + k`; a missing entry is polished). A list with
    /// no frosted facet is the polished stone, bit for bit: it is dropped here.
    ///
    /// The stone's outline is the one it carries, else measured here.
    pub(super) fn new_finished(stone: FinishedStone<'a>, material: &GemMaterial) -> Option<Self> {
        Self::prepare_at(stone, material, FIGURE_WAVELENGTH_NM)
    }

    /// [`Self::new_finished`] at `wavelength_nm` instead of the d line, for the comparison of
    /// the chain with a tree of the path cache.
    ///
    /// The index [`Self::nd`] and the crystal of a birefringent material, which are what the
    /// ledger's chain reads, are those at `wavelength_nm`. The optics of Fire stay at their
    /// own wavelengths.
    #[cfg(test)]
    pub(super) fn new_finished_at(
        stone: FinishedStone<'a>,
        material: &GemMaterial,
        wavelength_nm: f32,
    ) -> Option<Self> {
        Self::prepare_at(stone, material, wavelength_nm)
    }

    /// The body of the two constructors: the index and the crystal at `wavelength_nm`.
    fn prepare_at(
        stone: FinishedStone<'a>,
        material: &GemMaterial,
        wavelength_nm: f32,
    ) -> Option<Self> {
        let geom = stone.geometry();
        let finishes = stone.finishes();
        let planes = geom.planes;
        if planes.is_empty() {
            return None;
        }
        #[cfg(test)]
        PREPARES.with(|n| n.set(n.get() + 1));
        let outline = stone
            .outline()
            .map_or_else(|| Cow::Owned(StoneOutline::measure(planes)), Cow::Borrowed);
        let zones = ZoneTrace::new(material);
        // The zones' tensors are read along the material's principal axes, so a zoned stone with
        // a pleochroic zone needs the frame even when its own tensor is not pleochroic.
        let principal = PrincipalFrame::for_pleochroic(material).or_else(|| {
            (zones.is_some() && zones_are_pleochroic(material))
                .then(|| PrincipalFrame::of_material(material))
        });
        Some(Self {
            plane_soa: build_plane_soa(planes),
            tools: PreparedTools::new(geom.tools),
            finishes: if finishes.contains(&FacetFinish::Frosted) {
                finishes
            } else {
                &[]
            },
            outline,
            figure: Optics::at(material, wavelength_nm),
            fire: [FIRE_BLUE_NM, FIRE_RED_NM].map(|nm| Optics::at(material, nm)),
            principal,
            zones,
            #[cfg(test)]
            pose_probe: PoseProbe::default(),
            #[cfg(test)]
            leaf_retraces: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// Test probe: the path of one leaf is about to be followed at the two wavelengths.
    #[cfg(test)]
    pub(super) fn note_leaf_retrace(&self) {
        self.leaf_retraces
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Test probe: how many leaf paths have been followed against this stone so far.
    #[cfg(test)]
    pub(super) fn leaf_retraces(&self) -> usize {
        self.leaf_retraces
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Test probe: what the pose tracer ran against this stone.
    #[cfg(test)]
    pub(super) const fn pose_probe(&self) -> &PoseProbe {
        &self.pose_probe
    }

    pub(super) fn outline(&self) -> &StoneOutline {
        &self.outline
    }

    pub(super) const fn nd(&self) -> f32 {
        self.figure.index
    }

    /// The crystal of a birefringent stone at the figure wavelength, `None` for a singly
    /// refracting one.
    pub(super) const fn crystal(&self) -> Option<BoundaryCrystal> {
        self.figure.crystal
    }

    /// The optics the chain traces with: those of the figure wavelength.
    pub(super) const fn figure_optics(&self) -> Optics {
        self.figure
    }

    /// The optics at the two wavelengths of the dispersion of a leaf, the shorter first.
    pub(super) const fn fire_optics(&self) -> [Optics; 2] {
        self.fire
    }

    /// The stone every ray of every pose is traced against. Its traces carry no principal
    /// path (see [`Self::stone_with_principal`]).
    pub(super) const fn stone(&self) -> StoneArena<'_> {
        StoneArena {
            plane_soa: &self.plane_soa,
            tools: &self.tools,
            finishes: self.finishes,
            principal: None,
            zones: None,
        }
    }

    /// [`Self::stone`] whose traces also split every ray's path over the material's principal
    /// axes and color zones; identical to `stone()` for a material that is neither
    /// pleochroic nor zoned.
    pub(super) const fn stone_with_principal(&self) -> StoneArena<'_> {
        StoneArena {
            plane_soa: &self.plane_soa,
            tools: &self.tools,
            finishes: self.finishes,
            principal: self.principal,
            zones: self.zones.as_ref(),
        }
    }

    /// An empty tone accumulator for this stone: the per-ray list with the zone paths for a zoned
    /// stone, the per-ray list with the axis paths for a pleochroic one, the path histogram for
    /// every other.
    pub(super) fn tone_accumulator(&self) -> super::tone::ToneAccumulator {
        use super::tone::ToneAccumulator;
        let half_width = self.outline.half_width();
        if self.zones.is_some() {
            ToneAccumulator::with_zone_paths(half_width)
        } else if self.principal.is_some() {
            ToneAccumulator::with_principal_paths(half_width)
        } else {
            ToneAccumulator::new(half_width)
        }
    }

    /// Whether the material is pleochroic, i.e. the face-up tone needs per-ray principal
    /// paths ([`ToneAccumulator::with_principal_paths`](super::tone::ToneAccumulator)).
    #[cfg(test)]
    pub(super) const fn is_pleochroic(&self) -> bool {
        self.principal.is_some() || self.zones.is_some()
    }
}
