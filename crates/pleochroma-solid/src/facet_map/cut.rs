//! A [`FacetMap`] for a stone that is only partly cut: the Cut slider's rough, and
//! every step in between.
//!
//! The planes a partly cut stone is drawn from are the finished stone's planes with
//! the hidden tiers' slices removed (see `Design::try_planes_for_visible_tiers`): the
//! dedup runs over the whole schedule first, and the survivors of a hidden tier are
//! dropped afterwards. A facet id the rasterizer reports is therefore an index into
//! THAT shorter list. A map built for the finished stone numbers the same facets
//! differently as soon as a hidden tier sat in the middle of the cutting order (a
//! design with concave tiers), and its concave facets start at the finished plane
//! count instead of the drawn one. [`FacetMap::from_design_cut`] numbers the facets
//! the way the drawn stone does.

use super::{FacetInfo, FacetMap};
use pleochroma_cut_core::{AlignedMasts, Design};
use std::sync::Arc;

impl FacetMap {
    /// The map of the rough: the preform's own planes and nothing else, built without any
    /// mast. This is what the stone drawn at the rough (the Cut slider at zero) is made of,
    /// so a design that does not solve still has hover rows, a preform plane count and
    /// preform flags for the first frame it is opened with. Every facet is a preform one,
    /// no tier owns a facet, and `design`'s own tiers have empty orbits.
    #[must_use]
    pub fn for_rough(design: &Design) -> Self {
        let count = design.preform.plane_count();
        let empty: Arc<str> = Arc::from("");
        Self {
            preform_plane_count: count,
            facets: (0..count).map(|_| FacetInfo::preform(&empty)).collect(),
            orbits: vec![Vec::new(); design.tiers.len()],
            flat_facet_count: count,
            concave_hover: Vec::new(),
            gear_teeth: design.meta.gear_teeth_abs().max(1),
        }
    }

    /// [`Self::from_design_with_tools`] for a stone drawn with only the flat tiers
    /// `visible_tiers` marks.
    ///
    /// `visible_tiers` is indexed like `Design::tiers`; a missing entry counts as
    /// visible and `None` means every tier (the finished stone, exactly
    /// [`Self::from_design_with_tools`]). `placements` is the `(concave tier,
    /// placement)` list of the tools drawn with these planes, so tool `k` is facet
    /// `drawn_flat_count + k`.
    #[must_use]
    pub fn from_design_cut(
        design: &Design,
        masts: &AlignedMasts<'_>,
        placements: &[(usize, usize)],
        visible_tiers: Option<&[bool]>,
    ) -> Self {
        let Some(visible) = visible_tiers else {
            return Self::from_design_with_tools(design, masts, placements);
        };
        Self::from_design(design, masts)
            .restricted_to(visible)
            .with_tools(design, placements)
    }

    /// The map of the preform's planes plus the facets of the tiers `visible` marks,
    /// renumbered consecutively, keeping their order. `self` must be a flat-only
    /// map (no concave facets appended yet).
    fn restricted_to(&self, visible: &[bool]) -> Self {
        let shown = |info: &FacetInfo| {
            info.tier_index
                .is_none_or(|tier| visible.get(tier).copied().unwrap_or(true))
        };
        let mut facets: Vec<FacetInfo> = Vec::with_capacity(self.flat_facet_count);
        let mut orbits: Vec<Vec<u32>> = vec![Vec::new(); self.orbits.len()];
        for info in self.facets.iter().take(self.flat_facet_count) {
            if !shown(info) {
                continue;
            }
            // Facet ids are `u32`: the map ends there (no real design gets near it).
            let Ok(id) = u32::try_from(facets.len()) else {
                break;
            };
            if let Some(orbit) = info.tier_index.and_then(|tier| orbits.get_mut(tier)) {
                orbit.push(id);
            }
            facets.push(info.clone());
        }
        Self {
            preform_plane_count: self.preform_plane_count,
            flat_facet_count: facets.len(),
            facets,
            orbits,
            concave_hover: Vec::new(),
            gear_teeth: self.gear_teeth,
        }
    }
}
