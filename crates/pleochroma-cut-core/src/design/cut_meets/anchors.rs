//! The tiers that fix a dimension of the stone ([`Anchors`]), worked out once from the finished
//! stone for [`super::Design::cut_meets`] and [`super::Design::snap_depths_to_meets`].

use super::geometry::StoneContacts;
use crate::design::{ConstraintTier, Design};
use pleochroma::geometry::plane::tier_is_crown_side;

/// The tiers that fix a dimension, worked out once from the finished stone.
pub(super) struct Anchors {
    /// [`Design::sizing_tier`].
    pub(super) sizing_tier: Option<usize>,
    /// The first tier in cutting order whose facets all end in one point on the axis.
    pub(super) centerpoint_tier: Option<usize>,
    /// Per tier: a center point tier ([`crate::design::TierTarget::CenterPoint`]) whose block
    /// the program places. Such a tier is cut to the centerpoint whether or not its facets
    /// end in one point on the axis of the finished stone, unless it meets the stone cut so
    /// far.
    pub(super) placed_centerpoint: Vec<bool>,
    /// The first crown tier in cutting order (the table excepted), or the table when the design
    /// has no other flat crown tier, when one of its facets shares a vertex with a girdle tier's
    /// (or the design has no girdle tier, so the preform's walls are the girdle).
    pub(super) girdle_width_tier: Option<usize>,
    /// Per tier (index into `Design::tiers`): a pavilion tier whose facets share a vertex, in
    /// the finished stone, with a girdle tier cut before it.
    pub(super) reaches_earlier_girdle: Vec<bool>,
    /// Per tier: the table ([`ConstraintTier::is_table`]).
    pub(super) table: Vec<bool>,
    /// Per tier: a crown-side tier that is not a girdle (the table included), whose vertices
    /// off the axis a table could meet.
    pub(super) crown: Vec<bool>,
    /// Per tier: a girdle tier ([`ConstraintTier::is_girdle`]).
    pub(super) girdle: Vec<bool>,
}

impl Anchors {
    /// Whether `tier` is cut to the centerpoint: the first tier in cutting order whose facets
    /// end in one point on the axis, or a center point tier whose block the program places.
    pub(super) fn is_centerpoint(&self, tier: usize) -> bool {
        self.centerpoint_tier == Some(tier)
            || self.placed_centerpoint.get(tier).copied().unwrap_or(false)
    }

    /// The anchors of `design` cut in `order` (its flat tiers in cutting order), from the
    /// finished stone's `contacts`, by the module docs' precedence rules.
    pub(super) fn of(design: &Design, order: &[usize], contacts: &StoneContacts) -> Self {
        let tiers = &design.tiers;
        let centerpoint_tier = order
            .iter()
            .copied()
            .find(|&tier| contacts.ends_in_axis_point(tier));
        let girdles: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&tier| tiers[tier].is_girdle())
            .collect();
        // A design with no flat crown tier but the table (pavilion mains, girdle, table) sets the
        // girdle width with the table.
        let girdle_width_tier = order
            .iter()
            .copied()
            .find(|&tier| {
                let flat = &tiers[tier];
                !flat.is_table() && !flat.is_girdle() && tier_is_crown_side(flat.angle_deg)
            })
            .or_else(|| order.iter().copied().find(|&tier| tiers[tier].is_table()))
            .filter(|&crown| {
                girdles.is_empty() || girdles.iter().any(|&girdle| contacts.touch(crown, girdle))
            });
        let mut reaches_earlier_girdle = vec![false; tiers.len()];
        for (position, &tier) in order.iter().enumerate() {
            let flat = &tiers[tier];
            let pavilion = !tier_is_crown_side(flat.angle_deg) && !flat.is_girdle();
            reaches_earlier_girdle[tier] = pavilion
                && order[..position]
                    .iter()
                    .any(|&earlier| tiers[earlier].is_girdle() && contacts.touch(tier, earlier));
        }
        let mut placed_centerpoint = vec![false; tiers.len()];
        for tier in design.placed_center_point_tiers() {
            if let Some(slot) = placed_centerpoint.get_mut(tier) {
                *slot = true;
            }
        }
        Self {
            sizing_tier: design.sizing_tier(),
            centerpoint_tier,
            placed_centerpoint,
            girdle_width_tier,
            reaches_earlier_girdle,
            table: tiers.iter().map(ConstraintTier::is_table).collect(),
            crown: tiers
                .iter()
                .map(|flat| tier_is_crown_side(flat.angle_deg) && !flat.is_girdle())
                .collect(),
            girdle: tiers.iter().map(ConstraintTier::is_girdle).collect(),
        }
    }
}
