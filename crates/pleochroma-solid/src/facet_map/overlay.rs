//! The hover-text/label formatting and the critical-angle/selected overlay
//! flags computed from a built [`FacetMap`].

use super::{FacetKind, FacetMap, OverlayFlags, onto_gear};
use crate::diagram2d::tooth_number;
use pleochroma_cut_core::{
    Design,
    design::facet_text::{FacetHover, FacetHoverKind, facet_hover_text},
    optics_hints,
};

/// A position within this of a whole tooth is written as that tooth.
const WHOLE_TOOTH: f64 = 1e-9;

/// The margin over the critical angle (degrees) of a facet at `angle_deg` in a material of
/// refractive index `n_d`, or `None` when a margin means nothing: the facet is not a pavilion
/// facet ([`optics_hints::margin_applies`]) or `n_d` is not a valid index
/// ([`optics_hints::is_valid_index`]).
///
/// The one function behind both the hover text's margin clause and the windowing flag (a
/// negative margin), so a facet is flagged exactly when its text names a margin below the
/// critical angle.
pub(super) fn windowing_margin_deg(angle_deg: f64, n_d: f64) -> Option<f64> {
    (optics_hints::margin_applies(angle_deg) && optics_hints::is_valid_index(n_d))
        .then(|| optics_hints::tier_margin_deg(angle_deg, n_d))
}

/// `index` as the wheel writes it: a whole tooth by its number with tooth `0` written as
/// the tooth count (`96` on a 96 gear, the spelling of the printed wheel and the cutting
/// sheet), a fractional position with two decimals (`11.50`). The index is brought onto the
/// gear first, so a negative one reads as the tooth it sits on.
pub(super) fn index_text(index: f64, gear_teeth: u32) -> String {
    let position = onto_gear(index, gear_teeth);
    let nearest = position.round();
    if (position - nearest).abs() >= WHOLE_TOOTH {
        return format!("{position:.2}");
    }
    let tooth = nearest.rem_euclid(f64::from(gear_teeth.max(1)));
    if tooth < 0.5 {
        tooth_number(0, gear_teeth.max(1)).to_string()
    } else {
        format!("{tooth:.0}")
    }
}

impl FacetMap {
    /// The facet's own short on-diagram label: `"<tier code> <index>"` (the one number a
    /// cutter reads off a `GemCad` diagram, spelled as the printed wheel and the cutting
    /// sheet spell it: tooth `0` is the tooth count, `C2 96`; a fractional index has two
    /// decimals, `C2 11.50`), or just the tier code when the tier has a single surviving
    /// facet (a table/culet, or a tier with one index). A concave facet is labelled by its
    /// tier's code the same way. `""` for a preform plane, an unnamed tier, or an
    /// out-of-range id -- unlike the fuller [`Self::hover_text`] tooltip. Returns an owned
    /// `String` since the index has to be formatted in.
    #[must_use]
    pub fn facet_label(&self, facet_id: usize) -> String {
        let Some(info) = self.facets.get(facet_id) else {
            return String::new();
        };
        if matches!(info.kind, FacetKind::Concave { .. }) {
            return info.name.to_string();
        }
        let Some(tier_index) = info.tier_index else {
            return String::new();
        };
        if info.name.is_empty() {
            return String::new();
        }
        let has_orbit = self
            .orbits
            .get(tier_index)
            .is_some_and(|orbit| orbit.len() > 1);
        match info.index_on_gear {
            Some(index) if has_orbit => {
                format!("{} {}", info.name, index_text(index, self.gear_teeth))
            }
            _ => info.name.to_string(),
        }
    }

    /// A short hover tooltip for `facet_id`, from `pleochroma_cut_core`'s one formatter
    /// (`facet_hover_text`): `"<tier name>  ·  <angle>°  ·  index <i>  ·  <block>"`, with
    /// the cheater offset when the facet is rotated, and for a pavilion facet the margin over
    /// the critical angle (`N.N° above the critical angle`, or `N.N° below the critical
    /// angle (windows)`); a concave facet reads its tool instead. `"Preform"` for the
    /// rough's own planes. `n_d` is the design's effective refractive index the margin is
    /// computed against.
    ///
    /// The index is the facet's exact position (two decimals when fractional) and absent for
    /// the table and the culet. The margin clause is [`windowing_margin_deg`], the one
    /// function the overlay flags use: none for the table, the culet and a crown facet, and
    /// none when `n_d` is not a valid refractive index.
    #[must_use]
    pub fn hover_text(&self, facet_id: usize, n_d: f64) -> String {
        let Some(info) = self.facets.get(facet_id) else {
            return String::new();
        };
        if matches!(info.kind, FacetKind::Concave { .. }) {
            return facet_id
                .checked_sub(self.flat_facet_count)
                .and_then(|k| self.concave_hover.get(k))
                .cloned()
                .unwrap_or_default();
        }
        if info.tier_index.is_none() {
            return "Preform".to_string();
        }
        let index = info
            .index_on_gear
            .map(|position| index_text(position, self.gear_teeth));
        let margin_deg = windowing_margin_deg(info.angle_deg, n_d);
        let name = if info.display_name.is_empty() {
            &info.name
        } else {
            &info.display_name
        };
        facet_hover_text(&FacetHover {
            name,
            angle_deg: info.angle_deg,
            block: info.block,
            kind: FacetHoverKind::Flat {
                index_text: index.as_deref(),
                cheater_offset_deg: info.cheater_offset_deg,
                margin_deg,
            },
        })
    }

    /// The critical-angle-risk (`flagged`) and list-selection (`selected`) overlay flags for
    /// every facet id -- see [`OverlayFlags`]'s doc comment.
    ///
    /// `design` is read fresh here (rather than this map's own cached
    /// [`super::FacetInfo::angle_deg`]) so a caller mid-edit still sees the CURRENT authored
    /// angle for the windowing check, even before the mesh itself catches up.
    /// A facet is flagged when [`windowing_margin_deg`] gives it a negative margin, the same
    /// function the hover text's margin clause prints: a facet that is not a pavilion facet
    /// (the table, the culet, a crown facet) and every facet under an invalid `n_d` are never
    /// flagged.
    #[must_use]
    pub fn overlay_flags(
        &self,
        design: &Design,
        n_d: f64,
        selected_tier: Option<usize>,
    ) -> OverlayFlags {
        let plane_count = self.facets.len();
        let mut flagged = vec![false; plane_count];
        let mut selected = vec![false; plane_count];

        for (facet_id, info) in self.facets.iter().enumerate() {
            // A concave tool facet carries no flat tier index. The editor addresses a
            // concave row at table position `design.tiers.len() + concave_index`, so a
            // selection at that position tints every facet of that concave tier.
            if let FacetKind::Concave { tier, .. } = info.kind {
                if selected_tier == Some(design.tiers.len() + tier) {
                    selected[facet_id] = true;
                }
                continue;
            }
            let Some(tier_index) = info.tier_index else {
                continue;
            };
            if selected_tier == Some(tier_index) {
                selected[facet_id] = true;
            }
            let Some(tier) = design.tiers.get(tier_index) else {
                continue;
            };
            if windowing_margin_deg(tier.angle_deg, n_d).is_some_and(|margin| margin < 0.0) {
                flagged[facet_id] = true;
            }
        }

        OverlayFlags { flagged, selected }
    }

    /// Every facet-id pair that should carry a meet-point marker: for every tier
    /// pair `Design::facet_meets` names as meeting each other, the full cross
    /// product of that pair's surviving facet ids.
    ///
    /// `Design::facet_meets` is resolved by the same
    /// [`pleochroma::geometry::meet_solver::MeetNameResolver`] `Design::solve` itself uses (girdle/culet/
    /// table fallbacks, side-prefix and plural stripping, compound vertex specs),
    /// not a naive name match -- see that method's own doc comment. It only names
    /// TIERS, not facets or geometry, so the actual marker POINT is left for
    /// `diagram2d::render_diagram` to find: the world-space vertex the two
    /// facets' mesh rings genuinely share (see that module's `meet_marker_points`).
    /// Cross-producting a tier pair's orbits (rather than trying to line up
    /// indices here) is deliberately generous -- a facet with no real shared
    /// vertex with its candidate partner simply contributes no marker once
    /// `diagram2d` fails to find one, so over-listing costs a few wasted
    /// ring-vs-ring comparisons, never a wrong marker.
    ///
    /// The meets of every tier come from one `Design::all_facet_meets` call (one name
    /// resolver for the design), not one resolver per tier.
    #[must_use]
    pub fn meeting_facet_pairs(&self, design: &Design) -> Vec<(u32, u32)> {
        // A `BTreeSet` rather than a linear-scan `Vec` dedup: both deterministic
        // (a sorted key, not iteration order, decides output order) and avoids an
        // O(pairs^2) scan on a design with many meet-named tiers.
        let mut pairs: std::collections::BTreeSet<(u32, u32)> = std::collections::BTreeSet::new();
        for (tier_index, partners) in design.all_facet_meets().into_iter().enumerate() {
            for partner_tier in partners {
                if partner_tier == tier_index {
                    continue;
                }
                for &facet_a in self.facets_of_tier(tier_index) {
                    for &facet_b in self.facets_of_tier(partner_tier) {
                        pairs.insert((facet_a.min(facet_b), facet_a.max(facet_b)));
                    }
                }
            }
        }
        pairs.into_iter().collect()
    }
}
