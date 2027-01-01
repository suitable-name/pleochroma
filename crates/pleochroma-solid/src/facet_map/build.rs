//! Builds a [`FacetMap`] from a [`Design`]'s planes with provenance
//! (`Design::planes_with_provenance`); see the `facet_map` module docs.

use super::{FacetInfo, FacetKind, FacetMap, overlay::index_text};
use pleochroma::geometry::meet_solver::{Block, classify_blocks};
use pleochroma_cut_core::{
    AlignedMasts, Design,
    design::{
        DesignPlanes,
        facet_text::{FacetHover, FacetHoverKind, facet_hover_text},
    },
};
use std::sync::Arc;

/// What every facet of one tier shares: its code, display name and block, built once
/// per tier.
struct TierText {
    name: Arc<str>,
    display_name: Arc<str>,
    block: Option<Block>,
}

impl FacetMap {
    /// Builds the map for `design` from the planes of its aligned masts
    /// ([`Design::planes_with_provenance`]): the facet ids are those planes' positions, which
    /// are the rasterizer's `pick_at` results for a mesh built from the same masts.
    ///
    /// A caller without aligned masts ([`AlignedMasts::new`] returned `None`) has no map and
    /// shows something else; no mast is invented here.
    #[must_use]
    pub fn from_design(design: &Design, masts: &AlignedMasts<'_>) -> Self {
        Self::from_planes(design, &design.planes_with_provenance(masts))
    }

    /// [`Self::from_design`] for a caller that already holds `planes`
    /// ([`Design::planes_with_provenance`] of this design's masts).
    ///
    /// Facet ids are `u32`: a plane list past `u32::MAX` planes (no real design reaches it) is
    /// numbered up to that many facets and no further.
    #[must_use]
    pub fn from_planes(design: &Design, planes: &DesignPlanes) -> Self {
        let codes = design.tier_codes();
        let blocks = classify_blocks(&design.meet_tier_inputs());
        let texts: Vec<TierText> = codes
            .flat
            .iter()
            .enumerate()
            .map(|(tier, label)| TierText {
                name: Arc::from(label.code.as_str()),
                display_name: Arc::from(label.display_name.as_str()),
                block: blocks.get(tier).copied(),
            })
            .collect();
        let empty: Arc<str> = Arc::from("");
        let mut facets = Vec::with_capacity(planes.len());
        let mut orbits: Vec<Vec<u32>> = vec![Vec::new(); design.tiers.len()];
        for (id, plane) in (0..=u32::MAX).zip(planes.as_slice()) {
            let Some(cut) = plane.cut() else {
                facets.push(FacetInfo::preform(&empty));
                continue;
            };
            let text = texts.get(cut.tier);
            facets.push(FacetInfo {
                tier_index: Some(cut.tier),
                index_on_gear: cut.index_on_gear,
                angle_deg: design.tiers.get(cut.tier).map_or(0.0, |t| t.angle_deg),
                block: text.and_then(|t| t.block),
                name: text.map_or_else(|| Arc::clone(&empty), |t| Arc::clone(&t.name)),
                display_name: text
                    .map_or_else(|| Arc::clone(&empty), |t| Arc::clone(&t.display_name)),
                kind: FacetKind::Flat,
                normal: Some(plane.normal),
                cheater_offset_deg: cut.cheater_offset_deg,
            });
            if let Some(orbit) = orbits.get_mut(cut.tier) {
                orbit.push(id);
            }
        }

        Self {
            preform_plane_count: planes.preform_count(),
            flat_facet_count: facets.len(),
            facets,
            orbits,
            concave_hover: Vec::new(),
            gear_teeth: design.meta.gear_teeth_abs().max(1),
        }
    }

    /// [`Self::from_design`] plus one facet per concave tool, with ids above every
    /// flat one: tool `k` of `placements` is facet `flat_count + k`.
    ///
    /// `placements` is the `(concave tier, placement)` list
    /// `Design::concave_tools_from_solved` returns next to its primitives, so facet
    /// ids line up with `StoneGeometry::facet_count`'s numbering. A placement naming
    /// a tier or index the design does not have still gets an (unnamed) facet, so the
    /// id range never drifts from the tool list. With no placements this is exactly
    /// `from_design`.
    #[must_use]
    pub fn from_design_with_tools(
        design: &Design,
        masts: &AlignedMasts<'_>,
        placements: &[(usize, usize)],
    ) -> Self {
        Self::from_planes_with_tools(design, &design.planes_with_provenance(masts), placements)
    }

    /// Like [`Self::from_design_with_tools`] for a mesh whose planes and tool
    /// placements are already available in facet order.
    #[must_use]
    pub fn from_planes_with_tools(
        design: &Design,
        planes: &DesignPlanes,
        placements: &[(usize, usize)],
    ) -> Self {
        Self::from_planes(design, planes).with_tools(design, placements)
    }

    /// `self` (a flat-only map) with one concave facet per `placements` entry appended,
    /// the second half of [`Self::from_design_with_tools`].
    ///
    /// A concave facet is labelled by its tier's code (`P3`, `C2`; `Design::tier_codes`), as a
    /// flat one is, with the placement's index after it when the tier has several. Its hover
    /// text is `facet_hover_text`'s, the formatter the flat facets use.
    pub(super) fn with_tools(mut self, design: &Design, placements: &[(usize, usize)]) -> Self {
        if placements.is_empty() {
            return self;
        }
        let codes = design.tier_codes().concave;
        for &(tier, placement) in placements {
            let concave = design.concave_tiers.get(tier);
            let label = codes.get(tier);
            let code = label.map_or("", |l| l.code.as_str());
            let display = label.map_or("", |l| l.display_name.as_str());
            let angle_deg = concave.map_or(0.0, |t| t.angle_deg);
            let index = concave.and_then(|t| t.indices.get(placement).copied());
            let text = match (concave, index) {
                (Some(t), Some(index)) if !code.is_empty() && t.indices.len() > 1 => {
                    format!("{code} {}", index_text(index, self.gear_teeth))
                }
                _ => code.to_string(),
            };
            let block = concave.map(|t| {
                if t.is_crown_side() {
                    Block::Crown
                } else {
                    Block::Pavilion
                }
            });
            let hover = concave.map_or_else(String::new, |t| {
                facet_hover_text(&FacetHover {
                    name: display,
                    angle_deg,
                    block,
                    kind: FacetHoverKind::Concave {
                        tool_code: t.tool.code(),
                        tool_azimuth_deg: t.tool_azimuth_deg,
                        diameter_ratio: t.diameter_ratio,
                    },
                })
            });
            let name: Arc<str> = Arc::from(text.as_str());
            self.facets.push(FacetInfo {
                tier_index: None,
                index_on_gear: index,
                angle_deg,
                block,
                name: Arc::clone(&name),
                display_name: name,
                kind: FacetKind::Concave { tier, placement },
                normal: None,
                cheater_offset_deg: 0.0,
            });
            self.concave_hover.push(hover);
        }
        self
    }
}
