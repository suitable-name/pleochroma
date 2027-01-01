//! [`FacetTables`]: the per-facet tables of one planned stone, built once by the planner.
//!
//! The planner is the only place that holds both the design and the masts the planes were
//! drawn from, so it builds the tables from them ([`FacetTables::from_map`]) and the render
//! step never builds a [`FacetMap`]. A frame hands the tables out by `Arc`, so no frame
//! copies them.

use crate::{
    facet_map::{FacetKind, FacetMap},
    mesh_cache::fnv1a_64,
};
use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::Design;

/// The tables a frame's facet ids index: labels, hover texts, owning tiers and the diagram's
/// per-facet lookups, all in the facet numbering of one stone.
///
/// Built by the planner from the [`FacetMap`] of the masts the drawn planes came from
/// (the held-over masts for an unsolvable design), so the tables and the planes always
/// number the facets alike.
#[derive(Debug, Clone, Default)]
pub struct FacetTables {
    /// Facet id -> short on-diagram label.
    pub labels: Vec<String>,
    /// Facet id -> hover tooltip text.
    pub hover_text: Vec<String>,
    /// Facet id -> owning tier index (`None` for a preform plane and for a tool facet).
    pub facet_tier: Vec<Option<usize>>,
    /// Facet id -> owning concave tier (an index into `Design::concave_tiers`), `Some` only
    /// for a concave tool's facet.
    pub facet_concave_tier: Vec<Option<usize>>,
    /// Facet id -> index-wheel position, exact (`None` for a facet without an index), for the
    /// diagram's radial lines.
    pub facet_index_on_gear: Vec<Option<f64>>,
    /// The facet-id pairs the diagram marks with a meet-point dot.
    pub meet_marker_pairs: Vec<(u32, u32)>,
    /// Facet id -> block of a concave tool facet's tier.
    pub tool_facet_block: Vec<Option<Block>>,
    numbering: u64,
}

impl FacetTables {
    /// The tables of `map`, the facet map of `design` for the drawn planes; `n_d` is the
    /// refractive index the hover texts quote.
    #[must_use]
    pub fn from_map(map: &FacetMap, design: &Design, n_d: f64) -> Self {
        let count = map.facet_count();
        let mut tables = Self {
            labels: Vec::with_capacity(count),
            hover_text: Vec::with_capacity(count),
            facet_tier: Vec::with_capacity(count),
            facet_concave_tier: Vec::with_capacity(count),
            facet_index_on_gear: Vec::with_capacity(count),
            meet_marker_pairs: map.meeting_facet_pairs(design),
            tool_facet_block: map.tool_facet_blocks(),
            numbering: 0,
        };
        for id in 0..count {
            tables.labels.push(map.facet_label(id));
            tables.hover_text.push(map.hover_text(id, n_d));
            tables.facet_tier.push(map.tier_of(id));
            tables.facet_concave_tier.push(match map.kind_of(id) {
                FacetKind::Concave { tier, .. } => Some(tier),
                FacetKind::Flat => None,
            });
            tables.facet_index_on_gear.push(map.index_on_gear(id));
        }
        tables.numbering = numbering_of_map(map);
        tables
    }

    /// How many facet ids the tables cover.
    #[must_use]
    pub const fn facet_count(&self) -> usize {
        self.facet_tier.len()
    }

    /// A stamp of the facet numbering: equal for two stones exactly when every facet id
    /// names the same tier position (flat or concave) and the same tooth.
    ///
    /// A hover, a click or an outline holds facet ids; the ids still mean the same facets
    /// when the stamp of the stone they were read from equals the stamp of the stone drawn
    /// now ([`super::FacetOverlay::numbering`]).
    #[must_use]
    pub const fn numbering(&self) -> u64 {
        self.numbering
    }
}

/// `1 + value` for a present table entry, `0` for an absent one.
fn present(entry: Option<usize>) -> u64 {
    entry.map_or(0, |value| {
        u64::try_from(value).map_or(u64::MAX, |value| value.saturating_add(1))
    })
}

/// The numbering stamp of the facets of `map`, the one [`FacetTables::numbering`] reports.
///
/// FNV-1a over the facet count and, per facet, the owning tier, owning concave tier and
/// tooth; the tables built from `map` carry exactly this value.
///
/// For a caller that holds a [`FacetMap`] of its own and stamps ids it computed from it
/// ([`super::FacetOverlay::numbering`], [`super::Outlines::numbering`]): the worker then draws
/// them only on a stone numbered the same way.
#[must_use]
pub fn numbering_of_map(map: &FacetMap) -> u64 {
    let count = map.facet_count();
    let per_facet = (0..count).flat_map(|id| {
        let concave = match map.kind_of(id) {
            FacetKind::Concave { tier, .. } => Some(tier),
            FacetKind::Flat => None,
        };
        present(map.tier_of(id))
            .to_le_bytes()
            .into_iter()
            .chain(present(concave).to_le_bytes())
            .chain(
                map.index_on_gear(id)
                    .map_or(u64::MAX, f64::to_bits)
                    .to_le_bytes(),
            )
    });
    let count = u64::try_from(count).unwrap_or(u64::MAX);
    fnv1a_64(count.to_le_bytes().into_iter().chain(per_facet))
}
