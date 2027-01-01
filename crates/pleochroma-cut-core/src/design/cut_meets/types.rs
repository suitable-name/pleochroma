//! The answers of [`Design::cut_meets`] and [`Design::snap_depths_to_meets`]: the meet of every
//! tier, where its points lie, and what a snap moved. Re-exported by the parent module.

use crate::design::{Design, TierRef};
use serde::{Deserialize, Serialize};

/// How a flat tier's depth is found at the moment it is cut, on the stone cut so far.
///
/// The preform closes the partial solid, but only vertices formed by facets of tiers cut
/// EARLIER count as points a cutter can cut to (see the module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CutMeet {
    /// The tier fixes a dimension instead of reaching a point.
    Anchor(CutMeetAnchor),
    /// Every facet of the tier, at its solved depth, passes (within the tolerance) through a
    /// vertex already on the stone.
    ///
    /// The tiers whose facets form those vertices, as indices into `Design::tiers`, in cutting
    /// order, without duplicates. Never empty.
    Meets(Vec<usize>),
    /// The stone cut so far has vertices, but at least one facet of the tier reaches none of
    /// them, so the cutter has no point to stop at.
    Floats {
        /// Distance from that facet's plane to the nearest such vertex, in design (mast) units.
        /// Larger than the tolerance.
        miss: f64,
        /// The tiers forming that nearest vertex, in cutting order.
        nearest: Vec<usize>,
    },
}

/// Which dimension an anchor tier ([`CutMeet::Anchor`]) fixes.
///
/// See the module docs for the order in which the anchors are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CutMeetAnchor {
    /// [`Design::sizing_tier`].
    SetStoneSize,
    /// The first tier in cutting order whose facets (at least three) all end in one point on the
    /// axis, unless it meets points already on the stone; and a center point tier
    /// ([`crate::design::TierTarget::CenterPoint`]) whose block the program places, on the same
    /// condition. The rule of the cutting sheet's "Cut to centerpoint.", which is the same
    /// tier.
    CutToCenterpoint,
    /// The first crown tier in cutting order (the table excepted), or the table when the design
    /// has no other flat crown tier, when its facets reach the girdle: the cutting sheet's
    /// "Set girdle width.".
    SetGirdleWidth,
    /// The table, when the stone cut so far has no point a table could meet (every point is on
    /// the axis, where crown mains meet in one point, or on the girdle line) and it meets none:
    /// its depth sets the size of the table, "Set table size.".
    SetTableSize,
    /// A pavilion tier cut while the earlier tiers form no vertex yet, whose facets reach a
    /// girdle tier cut before it ("Set girdle line.", as in `GemCad` designs cut girdle-first).
    SetGirdleLine,
    /// Any other tier cut while the earlier tiers form no vertex yet (for example the first
    /// tier).
    NothingToMeet,
}

/// [`Design::cut_meets`]'s answer.
///
/// One [`CutMeet`] per flat tier, and the size the tolerance is measured against.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CutMeets {
    /// One entry per `Design::tiers` (flat tiers), by tier index.
    pub tiers: Vec<CutMeet>,
    /// The finished stone's size (its largest extent), in design units. The tolerance is
    /// `MEET_TOLERANCE_FRACTION * size`.
    pub size: f64,
    /// Where the points of each tier's [`CutMeet::Meets`] lie, aligned with [`Self::tiers`]
    /// ([`MeetPlace::Other`] for a tier that does not meet).
    ///
    /// The cutting sheet words a meet by it: "Meet P1 at centerpoint", "Cut to level girdle.".
    pub place: Vec<MeetPlace>,
}

/// Where the points a [`CutMeet::Meets`] tier's facets pass through lie.
///
/// Read by the cutting sheet to word the meet; it changes no depth and no score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeetPlace {
    /// Every such point lies on the axis of the stone (within `ON_AXIS_FRACTION` of its size):
    /// "Meet P1 at centerpoint".
    Centerpoint,
    /// A crown or pavilion tier whose points all lie on the girdle line the earlier tiers set,
    /// and which does not cut into the girdle: "Cut to level girdle.".
    GirdleLine,
    /// Any other tier, and every tier whose meet is not [`CutMeet::Meets`].
    Other,
}

impl CutMeets {
    /// The floating tiers in cutting order, with their miss.
    ///
    /// Each entry is a tier (an index into `design.tiers`) whose meet is [`CutMeet::Floats`],
    /// with that miss in design units. `design` is the design `self` was worked out for; it
    /// gives the cutting order.
    #[must_use]
    pub fn floating(&self, design: &Design) -> Vec<(usize, f64)> {
        design
            .cutting_order()
            .into_iter()
            .filter_map(|tier_ref| {
                let TierRef::Flat(tier) = tier_ref else {
                    return None;
                };
                match self.tiers.get(tier)? {
                    CutMeet::Floats { miss, .. } => Some((tier, *miss)),
                    CutMeet::Anchor(_) | CutMeet::Meets(_) => None,
                }
            })
            .collect()
    }
}

/// One tier [`Design::snap_depths_to_meets`] moved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapMove {
    /// The tier, as an index into `Design::tiers`.
    pub tier: usize,
    /// Its explicit depth before the snap (the `MeetConstraint::ScaleReference` mast).
    pub old_mast: f64,
    /// Its explicit depth after the snap, stored in its `MeetConstraint::ScaleReference`.
    pub new_mast: f64,
    /// The tiers whose facets form the points its facets pass through, in cutting order.
    /// Never empty.
    pub meets: Vec<usize>,
}

/// What [`Design::snap_depths_to_meets`] did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SnapReport {
    /// The moved tiers, in cutting order.
    pub moved: Vec<SnapMove>,
    /// Tiers that still float afterwards, in cutting order: the nearest point was farther than
    /// `max_move`, the tier is not an explicit-depth (`ScaleReference`) tier, or its facets
    /// cannot all reach one depth.
    pub still_floating: Vec<usize>,
}
