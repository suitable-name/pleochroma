//! A stone together with the finish of each of its facets.
//!
//! [`StoneGeometry`] is the geometry every tracer shares (planes and tools); the render tracer
//! takes the facet finishes beside it, as a separate list. Every face-up metrics entry point
//! (the pose metrics, the cache and the tilt sweeps) has a `_finished` twin that takes the
//! same pair, bundled as a [`FinishedStone`], so that a frosted facet changes the light the
//! metrics see the way it changes the render. The plain-geometry entry
//! points are those twins called with [`FinishedStone::polished`].

use super::ledger::StoneOutline;
use crate::{geometry::tool::StoneGeometry, optics::raytracer::FacetFinish};

/// A stone's planes and tools plus its per-facet finishes.
///
/// `finishes[i]` is the finish of plane `i`, and of tool `k` at index `planes.len() + k`, like
/// the finish slice of `trace_spectral_ray_with_finish_soa_geom`; a missing entry is polished.
/// An empty list, and a list with no frosted facet, both mean the polished stone and give
/// bit-identical results to the plain-geometry entry points.
#[derive(Debug, Clone, Copy)]
pub struct FinishedStone<'a> {
    /// The planes and tools.
    geom: StoneGeometry<'a>,
    /// The finish of each facet; empty for a polished stone.
    finishes: &'a [FacetFinish],
    /// The outline of exactly these planes, when the caller measured it.
    outline: Option<&'a StoneOutline>,
}

impl<'a> FinishedStone<'a> {
    /// `geom` with the given facet `finishes` (for example from
    /// `geometry::facet_finishes_with_frosted`).
    #[must_use]
    pub const fn new(geom: StoneGeometry<'a>, finishes: &'a [FacetFinish]) -> Self {
        Self {
            geom,
            finishes,
            outline: None,
        }
    }

    /// `geom` with every facet polished: what every plain-geometry entry point sweeps.
    #[must_use]
    pub const fn polished(geom: StoneGeometry<'a>) -> Self {
        Self {
            geom,
            finishes: &[],
            outline: None,
        }
    }

    /// The planes and tools of this stone.
    #[must_use]
    pub const fn geometry(&self) -> StoneGeometry<'a> {
        self.geom
    }

    /// The finish of each facet, with missing entries treated as polished.
    #[must_use]
    pub const fn finishes(&self) -> &'a [FacetFinish] {
        let facets = self.geom.planes.len().saturating_add(self.geom.tools.len());
        if self.finishes.len() > facets {
            self.finishes.split_at(facets).0
        } else {
            self.finishes
        }
    }

    /// Carries a measured outline when it was measured from these exact planes. If the
    /// planes differ, the stone carries none and the next evaluation measures its own.
    ///
    /// The caller of several evaluations of one stone measures before them and holds the
    /// outline: a measure costs more than one evaluation.
    #[must_use]
    pub fn with_outline(mut self, outline: &'a StoneOutline) -> Self {
        self.outline = outline.matches(self.geom.planes).then_some(outline);
        self
    }

    /// The carried outline, if any.
    #[must_use]
    pub const fn outline(&self) -> Option<&'a StoneOutline> {
        self.outline
    }
}
