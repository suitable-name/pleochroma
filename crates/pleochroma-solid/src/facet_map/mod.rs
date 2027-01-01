//! Maps a rasterized `facet_id` (a plane index, see `raster::SolidRasterizer::pick_at`)
//! back to the tier/orbit-member it came from, for hover/click/selection and the
//! critical-angle overlay.
//!
//! # One source for the plane order
//!
//! [`FacetMap::from_design`] reads the planes of
//! `pleochroma_cut_core::Design::planes_with_provenance`: the same list, in the same order,
//! that `Design::planes_from_solved` returns (the preform's planes first, then one plane per
//! surviving (tier, index) pair), each with the tier, the exact index, the side, the
//! cheater offset and the normal as drawn. A facet id is a position in that list, so the
//! map and the rasterizer's `pick_at` agree by construction. This module repeats no part of
//! the plane builder (no candidate normals, no dedup, no offset tolerance): it only adds the
//! tier codes, the blocks and the texts.
//!
//! The mesh files a face that a cut plane shares with a preform wall under the cut plane's
//! id (`pleochroma::geometry::stone_metrics::build_solid_mesh_owned`), so a cut facet that
//! lies in a wall is the cut facet here as well, and every id below
//! [`FacetMap::preform_plane_count`] is a preform face.
//!
//! # Concave facets
//!
//! A design's concave tiers resolve to tools, and a tool is one more facet of the
//! stone: tool `k` has facet id `plane_count + k`. [`FacetMap::from_design_with_tools`]
//! appends those ids *after* the flat ones from the `(concave tier, placement)` list
//! `Design::concave_tools_from_solved` returns, so the flat construction above is not
//! touched and a design without concave tiers builds the identical map.

use glam::DVec3;
use pleochroma::geometry::meet_solver::Block;
use std::sync::Arc;

mod build;
mod cut;
mod overlay;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_diagram;
#[cfg(test)]
mod tests_flags;
#[cfg(test)]
mod tests_provenance;

/// Whether a facet is one of the stone's flat planes or the surface a concave tool
/// cut into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FacetKind {
    /// A flat facet (or a preform plane): every id below the plane count.
    Flat,
    /// The surface of one concave tool: `tier` indexes `Design::concave_tiers` and
    /// `placement` the tier's `indices`.
    Concave {
        /// Index into `Design::concave_tiers`.
        tier: usize,
        /// Index into that tier's `indices`.
        placement: usize,
    },
}

/// Everything this map remembers about one facet beyond its bare plane equation.
///
/// `tier_index` is `None` for a preform plane (the rough's own bounding planes,
/// preceding every schedule-derived facet); other fields are placeholders then. It is
/// also `None` for a concave facet, whose tier lives in a different list: read
/// [`Self::kind`] for that.
#[derive(Debug, Clone)]
pub(crate) struct FacetInfo {
    /// Index of the owning tier, or `None` for a preform plane.
    pub tier_index: Option<usize>,
    /// The index-wheel position exactly as the tier authored it (a fractional index stays
    /// fractional, a negative one negative); `None` for a facet without one: the table, the
    /// culet, a tier without listed indices, a preform plane.
    pub index_on_gear: Option<f64>,
    /// This facet's tier's own signed `angle_deg` -- `0.0` for a preform placeholder.
    pub angle_deg: f64,
    /// Block classification of the owning tier, if any.
    pub block: Option<Block>,
    /// This facet's tier's code in cutting order (`P1`, `G1`, `C1`, `T`, `Culet`; see
    /// `pleochroma_cut_core::compute_tier_labels`), the label the diagram draws and the cutting
    /// sheet's label column prints; empty for a preform plane. For a concave facet, the tier's
    /// code as well (`Design::tier_codes`). Shared by every facet of the tier.
    pub name: Arc<str>,
    /// Canonical display name for hover tooltips. Shared by every facet of the tier.
    pub display_name: Arc<str>,
    /// Flat plane or concave tool surface.
    pub kind: FacetKind,
    /// The outward normal of the plane as drawn (the cheater offset applied); `None` for a
    /// preform plane and for a concave facet.
    pub normal: Option<DVec3>,
    /// The cheater offset in degrees the plane is rotated by, `0.0` for none.
    pub cheater_offset_deg: f64,
}

impl FacetInfo {
    /// The placeholder of a preform plane; `empty` is the shared empty name.
    fn preform(empty: &Arc<str>) -> Self {
        Self {
            tier_index: None,
            index_on_gear: None,
            angle_deg: 0.0,
            block: None,
            name: Arc::clone(empty),
            display_name: Arc::clone(empty),
            kind: FacetKind::Flat,
            normal: None,
            cheater_offset_deg: 0.0,
        }
    }
}

/// The critical-angle-overlay and selection-tint flags [`FacetMap::overlay_flags`]
/// produces.
///
/// Sized to the full plane count and indexed by `facet_id` -- ready to
/// drop straight into `raster::SolidStyle::flagged`/`selected`.
#[derive(Debug, Clone)]
pub struct OverlayFlags {
    /// Per-facet flag, indexed by facet id: facet is flagged by the critical-angle overlay.
    pub flagged: Vec<bool>,
    /// Per-facet flag, indexed by facet id: facet belongs to a selected tier.
    pub selected: Vec<bool>,
}

/// Maps every `facet_id` (plane index) in `Design::planes_from_solved`'s output back
/// to the tier/orbit-member it came from (see this module's doc comment).
#[derive(Debug, Clone)]
pub struct FacetMap {
    preform_plane_count: usize,
    /// One entry per facet id, in `Design::planes_from_solved`'s order: the first
    /// `preform_plane_count` entries are [`FacetInfo::preform`] placeholders.
    facets: Vec<FacetInfo>,
    /// `orbits[tier_index]` is every surviving facet id that tier produced, in
    /// `ConstraintTier::indices` order -- see [`Self::facets_of_tier`].
    orbits: Vec<Vec<u32>>,
    /// How many leading entries of `facets` are flat; the rest are concave facets
    /// in tool order, whose hover texts are `concave_hover` (same order).
    flat_facet_count: usize,
    /// Hover text per concave facet (`facet_hover_text` of its tool).
    concave_hover: Vec<String>,
    /// The index gear's tooth count (at least 1): the wheel an index is normalised onto.
    gear_teeth: u32,
}

impl Default for FacetMap {
    /// The map of nothing: no facets, no tiers.
    fn default() -> Self {
        Self {
            preform_plane_count: 0,
            facets: Vec::new(),
            orbits: Vec::new(),
            flat_facet_count: 0,
            concave_hover: Vec::new(),
            gear_teeth: 1,
        }
    }
}

impl FacetMap {
    /// The number of preform (rough-bounding) planes at the start of the plane
    /// arrangement -- every facet id below this is a preform plane.
    #[must_use]
    pub const fn preform_plane_count(&self) -> usize {
        self.preform_plane_count
    }

    /// Whether `facet_id` is one of the rough's own bounding planes, by the provenance of
    /// the planes (not by a count): `false` for a cut facet, a concave facet and an
    /// out-of-range id.
    #[must_use]
    pub fn is_preform_facet(&self, facet_id: usize) -> bool {
        self.facets
            .get(facet_id)
            .is_some_and(|f| f.tier_index.is_none() && matches!(f.kind, FacetKind::Flat))
    }

    /// Facet id -> [`Self::is_preform_facet`], for every facet the map numbers: the
    /// per-facet preform flags a `SolidStyle` carries (`SolidStyle::preform_facets`).
    #[must_use]
    pub fn preform_facet_flags(&self) -> Vec<bool> {
        self.facets
            .iter()
            .map(|f| f.tier_index.is_none() && matches!(f.kind, FacetKind::Flat))
            .collect()
    }

    /// The tier a facet id belongs to, or `None` for a preform plane or an out-of-range id.
    #[must_use]
    pub fn tier_of(&self, facet_id: usize) -> Option<usize> {
        self.facets.get(facet_id).and_then(|f| f.tier_index)
    }

    /// The index-wheel position this facet sits at, exactly (fractional when the tier lists
    /// a fractional index) and brought onto the gear, `0 <= position < teeth`, so an index
    /// of `-3` on a 96 gear is `93`. `None` for a facet without an index: the table, the
    /// culet, a tier with no listed indices, a preform plane, an out-of-range id.
    ///
    /// A tooth lookup compares this against a whole tooth ([`Self::is_on_tooth`]); it never
    /// matches `None`.
    #[must_use]
    pub fn index_on_gear(&self, facet_id: usize) -> Option<f64> {
        let index = self.facets.get(facet_id)?.index_on_gear?;
        Some(onto_gear(index, self.gear_teeth))
    }

    /// Whether `facet_id` sits on the whole tooth `tooth` (a fractional position between two
    /// teeth sits on none). Always `false` for a facet without an index.
    #[must_use]
    pub fn is_on_tooth(&self, facet_id: usize, tooth: u32) -> bool {
        self.index_on_gear(facet_id).is_some_and(|position| {
            let nearest = position.round();
            let on_wheel = nearest.rem_euclid(f64::from(self.gear_teeth));
            (position - nearest).abs() < WHOLE_TOOTH_TOLERANCE
                && (on_wheel - f64::from(tooth % self.gear_teeth)).abs() < WHOLE_TOOTH_TOLERANCE
        })
    }

    /// The outward normal of the plane as it is drawn, the cheater offset applied. `None`
    /// for a preform plane, a concave facet and an out-of-range id.
    #[must_use]
    pub fn facet_normal(&self, facet_id: usize) -> Option<DVec3> {
        self.facets.get(facet_id)?.normal
    }

    /// The cheater offset (degrees) the facet's plane is rotated by; `0.0` for none and for
    /// a facet that is not a flat cut.
    #[must_use]
    pub fn cheater_offset_deg(&self, facet_id: usize) -> f64 {
        self.facets
            .get(facet_id)
            .map_or(0.0, |f| f.cheater_offset_deg)
    }

    /// Every surviving facet id a tier's orbit produced, in `ConstraintTier::indices`
    /// order; can have fewer entries than `indices.len()` (a dedup collision).
    #[must_use]
    pub fn facets_of_tier(&self, tier_index: usize) -> &[u32] {
        self.orbits.get(tier_index).map_or(&[], Vec::as_slice)
    }

    /// Whether `facet_id` is a flat facet or a concave tool's surface; `Flat` for an
    /// out-of-range id.
    #[must_use]
    pub fn kind_of(&self, facet_id: usize) -> FacetKind {
        self.facets
            .get(facet_id)
            .map_or(FacetKind::Flat, |info| info.kind)
    }

    /// Facet id -> the block of a concave facet's tier (`None` for a flat facet),
    /// the table `diagram2d::DiagramStyle::tool_facet_block` is filled from.
    #[must_use]
    pub fn tool_facet_blocks(&self) -> Vec<Option<Block>> {
        self.facets
            .iter()
            .map(|info| match info.kind {
                FacetKind::Flat => None,
                FacetKind::Concave { .. } => info.block,
            })
            .collect()
    }

    /// Number of facet ids this map covers: `Design::planes_from_solved`'s length plus
    /// one per concave tool. Every valid `facet_id` for [`Self::tier_of`],
    /// [`Self::hover_text`] and [`Self::facet_label`] is in `0..self.facet_count()`.
    #[must_use]
    pub const fn facet_count(&self) -> usize {
        self.facets.len()
    }
}

/// A position within this of a whole tooth is that tooth.
const WHOLE_TOOTH_TOLERANCE: f64 = 1e-9;

/// `index` brought onto a gear of `teeth` teeth: `0 <= result < teeth`. A negative index
/// wraps (`-3` on 96 is `93`); a negative zero is a plain zero.
fn onto_gear(index: f64, teeth: u32) -> f64 {
    let gear = f64::from(teeth.max(1));
    let wrapped = index.rem_euclid(gear);
    // `rem_euclid` of a tiny negative value rounds up to `gear` itself.
    if wrapped >= gear { 0.0 } else { wrapped + 0.0 }
}
