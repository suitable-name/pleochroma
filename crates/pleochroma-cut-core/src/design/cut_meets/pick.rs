//! Picked meet corners: the corner a tier is cut to, chosen by the cutter instead of by the
//! solver's shallowest-level rule.
//!
//! # The identity of a corner
//!
//! A pick ([`TierMeetPick`]) is three facets, each a tier by [`TierId`] and one of its
//! index-wheel positions. The point is never stored: the solver (and every check here)
//! recomputes it from the current planes of those facets, so the corner follows its facets
//! when angles or sizes change and stays the same corner. Tiers are named by id, so adding,
//! moving or renaming any tier cannot break a pick.
//!
//! A pick rides beside the tier's [`MeetConstraint::MeetNamed`], which keeps naming the tiers
//! at the corner: every reader of the constraint (the cutting order, the sheet, the `.asc`
//! export) reads the same text with or without a pick.
//!
//! # What this module offers
//!
//! - [`Design::pick_corners`]: the corners of the stone cut before a tier that the tier can be
//!   cut to, each with the facets that form it and the mast that puts the tier through it.
//! - [`Design::pick_corners_by_tier`]: the same for every tier at once, in one walk over the
//!   stone.
//! - [`Design::meet_pick_edit`]: the one undoable edit that cuts a tier to a corner.
//! - [`Design::meet_pick_state_of_design`]: what the stored references and depth rule decide.
//! - [`Design::meet_pick_states`]: how every stored pick stands after a solve ([`MeetPickState`]).
//! - [`Design::meet_pick_blocked`]: why a tier cannot take a pick at all ([`MeetPickBlock`]).
//! - `Design::solver_pick`: the pick the solver receives, only when it is usable.

use super::{
    CutWalk, StoneWalk, Target,
    reanchor::{independent_triple, meeting_point},
};
use crate::{
    design::{Design, TierId, frosting::same_wheel_position, is_horizontal_angle},
    edit::Edit,
    manufacturability::facet_plane_boundaries,
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetPick, MeetPickPlane, SolvedTier, classify_blocks,
};
use std::collections::BTreeMap;

/// A mast at or below this is no depth: the corner is not offered.
const MIN_MAST: f64 = 1e-9;

/// One facet of a picked corner: a tier by stable id and one of its index-wheel positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickedFacet {
    /// The tier the facet belongs to.
    pub tier: TierId,
    /// The facet's index-wheel position. A pick on a tier without indices stores `0.0`.
    pub index: f64,
}

/// The corner a tier is cut to ([`Design::tier_meet_picks`]): the point where three facet
/// planes meet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierMeetPick {
    /// The three facets, independent of each other, none of them a facet of the picking tier.
    pub facets: [PickedFacet; 3],
}

impl TierMeetPick {
    /// The same three distinct facets, in any order, with positions modulo this wheel.
    /// A duplicate cannot stand in for a missing facet, even in a malformed stored pick.
    #[must_use]
    pub fn same_corner(&self, other: &Self, gear_teeth: u32) -> bool {
        let gear = f64::from(gear_teeth.max(1));
        let same = |a: &PickedFacet, b: &PickedFacet| {
            a.tier == b.tier && same_wheel_position(a.index, b.index, gear)
        };
        let distinct = |[a, b, c]: &[PickedFacet; 3]| !same(a, b) && !same(a, c) && !same(b, c);
        if !distinct(&self.facets) || !distinct(&other.facets) {
            return false;
        }
        let [first, second, third] = &self.facets;
        let [left, middle, right] = &other.facets;
        let pair = |one, two| {
            (same(second, one) && same(third, two)) || (same(second, two) && same(third, one))
        };
        (same(first, left) && pair(middle, right))
            || (same(first, middle) && pair(left, right))
            || (same(first, right) && pair(left, middle))
    }
}

/// Every pick of a design, keyed by the picking tier's [`TierId`].
pub type TierMeetPickMap = BTreeMap<TierId, TierMeetPick>;

/// A corner of the stone cut before a tier that the tier can be cut to.
#[derive(Debug, Clone, PartialEq)]
pub struct PickCorner {
    /// Where the corner is, in the design's frame.
    pub point: DVec3,
    /// The tiers whose facets meet there, in cutting order, without duplicates.
    pub tiers: Vec<usize>,
    /// The first three independent facets there (cutting order, then facet order).
    pub pick: TierMeetPick,
    /// The mast that puts the picking tier through the corner.
    pub mast: f64,
    /// A tier at the corner that has no name, so [`MeetConstraint::MeetNamed`] cannot say it.
    /// Such a corner is shown but not pickable.
    pub unnamed_tier: Option<usize>,
}

/// How a stored pick stands after a solve ([`Design::meet_pick_states`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetPickState {
    /// The tier's facets pass through the picked corner, and the corner is on the stone cut
    /// before the tier.
    Met,
    /// The picked facets exist, but a target overrides the meet or the tier's named meets
    /// do not cover all three facets.
    Dormant,
    /// The planes still meet, but that point is not a corner of the stone when the tier is cut,
    /// or the tier's facets do not pass through it.
    OffStone,
    /// The corner cannot be formed.
    Lost(MeetPickLoss),
}

/// Why a picked corner cannot be formed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetPickLoss {
    /// A tier of the pick is no longer in the design.
    TierRemoved,
    /// A facet is missing at the picked position or belongs to the picking tier itself.
    FacetRemoved,
    /// The three planes no longer meet in one point.
    PlanesParallel,
}

/// Why a tier cannot take a pick at all ([`Design::meet_pick_blocked`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetPickBlock {
    /// Nothing is cut before the tier, so there is no corner to pick.
    NothingCutBefore,
    /// The tier is the only one that sets the size of its block: cutting it to a corner would
    /// leave the block without an anchor.
    SoleBlockAnchor,
    /// The tier sets the stone's size ([`Design::sizing_tier`]).
    SizingTier,
}

/// The finished stone's facet planes with the schedule's plane provenance: what turns a
/// (tier, index-wheel position) into a plane and a facet of the cut walk into its position.
struct PickGeometry<'a> {
    /// The walk whose per-tier facet planes are looked up.
    walk: &'a CutWalk,
    /// Per tier and authored instance, the position in the facet-plane list of the plane that
    /// instance resolves to (a duplicate of an earlier tier's plane resolves to that plane).
    provenance: Vec<Vec<usize>>,
    /// Cumulative facet-plane count per tier.
    ends: Vec<usize>,
}

impl<'a> PickGeometry<'a> {
    /// The geometry of the stone `walk` was built for, from the schedule the walk holds.
    fn new(design: &Design, walk: &'a CutWalk) -> Self {
        Self {
            walk,
            provenance: design.turned_asc_planes(&walk.schedule).provenance,
            ends: facet_plane_boundaries(design, &walk.schedule),
        }
    }

    /// The position in the facet-plane list where `tier`'s own planes start.
    fn start_of(&self, tier: usize) -> usize {
        tier.checked_sub(1)
            .and_then(|before| self.ends.get(before))
            .copied()
            .unwrap_or(0)
    }

    /// The plane at `global` in the facet-plane list, as the walk holds it.
    fn plane_at(&self, global: usize) -> Option<(DVec3, f64)> {
        let owner = self.ends.partition_point(|&end| end <= global);
        let local = global.checked_sub(self.start_of(owner))?;
        self.walk.facets.get(owner)?.get(local).copied()
    }

    /// The plane of `tier`'s authored instance `slot`.
    fn plane_of_slot(&self, tier: usize, slot: usize) -> Option<(DVec3, f64)> {
        self.plane_at(*self.provenance.get(tier)?.get(slot)?)
    }

    /// The index-wheel position of the facet that is the `facet`-th plane of `tier` in the
    /// walk. `0.0` for a tier without indices.
    fn position_of_facet(&self, design: &Design, tier: usize, facet: usize) -> Option<f64> {
        let global = self.start_of(tier) + facet;
        let slot = self
            .provenance
            .get(tier)?
            .iter()
            .position(|&plane| plane == global)?;
        let flat = design.tiers.get(tier)?;
        if flat.indices.is_empty() {
            Some(0.0)
        } else {
            flat.indices.get(slot).copied()
        }
    }

    /// The unit normals of every authored instance of `tier`.
    fn instance_normals(&self, design: &Design, tier: usize) -> Option<Vec<DVec3>> {
        let count = design.tiers.get(tier)?.indices.len().max(1);
        (0..count)
            .map(|slot| self.plane_of_slot(tier, slot).map(|(normal, _)| normal))
            .collect()
    }
}

/// The corner `target` of the stone cut before a tier, as an offer for that tier: `None` when
/// three independent facets do not form it or the tier's mast through it is not a depth.
/// `instances` are the unit normals of the picking tier's facets.
fn corner_of(
    design: &Design,
    walk: &CutWalk,
    geometry: &PickGeometry<'_>,
    instances: &[DVec3],
    target: &Target,
) -> Option<PickCorner> {
    let [first, second, third] = independent_triple(walk, &target.planes)?;
    let mast = instances
        .iter()
        .map(|normal| normal.dot(target.point))
        .reduce(f64::max)?;
    if !mast.is_finite() || mast <= MIN_MAST {
        return None;
    }
    let facet = |(tier, facet): (usize, usize)| -> Option<PickedFacet> {
        Some(PickedFacet {
            tier: design.tier_id_at(tier)?,
            index: geometry.position_of_facet(design, tier, facet)?,
        })
    };
    Some(PickCorner {
        point: target.point,
        tiers: target.tiers.clone(),
        pick: TierMeetPick {
            facets: [facet(first)?, facet(second)?, facet(third)?],
        },
        mast,
        unnamed_tier: target.tiers.iter().copied().find(|&tier| {
            design
                .tiers
                .get(tier)
                .is_some_and(|flat| flat.names().is_empty())
        }),
    })
}

impl StoneWalk<'_> {
    /// [`Design::pick_corners`] on this walk.
    #[must_use]
    pub fn pick_corners(&self, tier: usize) -> Option<Vec<PickCorner>> {
        let (design, walk) = (self.design, &self.walk);
        let position = walk.cutting_position(tier);
        if position == usize::MAX {
            return None;
        }
        let geometry = PickGeometry::new(design, walk);
        let instances = geometry.instance_normals(design, tier)?;
        Some(
            walk.targets(position)
                .iter()
                .filter_map(|target| corner_of(design, walk, &geometry, &instances, target))
                .collect(),
        )
    }

    /// [`Design::pick_corners_by_tier`] on this walk.
    #[must_use]
    pub fn pick_corners_by_tier(&self) -> Vec<Vec<PickCorner>> {
        let (design, walk) = (self.design, &self.walk);
        let geometry = PickGeometry::new(design, walk);
        let mut corners = vec![Vec::new(); design.tiers.len()];
        for (position, &tier) in walk.order.iter().enumerate() {
            let Some(instances) = geometry.instance_normals(design, tier) else {
                continue;
            };
            if let Some(slot) = corners.get_mut(tier) {
                *slot = walk
                    .targets(position)
                    .iter()
                    .filter_map(|target| corner_of(design, walk, &geometry, &instances, target))
                    .collect();
            }
        }
        corners
    }

    /// [`Design::meet_pick_states`] on this walk: empty when no tier has a pick.
    #[must_use]
    pub fn meet_pick_states(&self) -> Vec<(usize, MeetPickState)> {
        let (design, walk) = (self.design, &self.walk);
        if design.tier_meet_picks.is_empty() {
            return Vec::new();
        }
        let geometry = PickGeometry::new(design, walk);
        (0..design.tiers.len())
            .filter_map(|index| {
                let pick = design.tier_meet_pick(index)?;
                Some((index, design.pick_state(index, pick, walk, &geometry)))
            })
            .collect()
    }
}

impl Design {
    /// The pick of the tier CURRENTLY at `index`, `None` when it has none.
    #[must_use]
    pub fn tier_meet_pick(&self, index: usize) -> Option<&TierMeetPick> {
        self.tier_ids
            .get(index)
            .and_then(|id| self.tier_meet_picks.get(id))
    }

    /// [`PartialEq`]'s check for the picks: equal by tier position, so two designs that pick
    /// the same corners compare equal whatever their id numbers.
    pub(in crate::design) fn tier_meet_picks_eq(&self, other: &Self) -> bool {
        self.positions_eq(
            other,
            self.tier_meet_picks.is_empty() && other.tier_meet_picks.is_empty(),
            Self::pick_by_position,
        )
    }

    /// The pick of the tier at `index` with its facets' tiers as positions.
    fn pick_by_position(&self, index: usize) -> Option<[(Option<usize>, f64); 3]> {
        self.tier_meet_pick(index).map(|pick| {
            pick.facets
                .map(|facet| (self.index_of_tier_id(facet.tier), facet.index))
        })
    }

    /// The gear as the solver reads it: at least one tooth.
    fn pick_gear(&self) -> f64 {
        f64::from(self.meta.gear_teeth_abs().max(1))
    }

    /// The corners `tier` can be cut to, on the stone cut before it, in the stone's own corner
    /// order.
    ///
    /// A corner is offered when every face at it is a facet of an earlier flat tier (a corner on
    /// the preform is no point of the design), three of its facets are independent, and the mast
    /// that puts the tier through it is positive. `None` when `solved` is not aligned with the
    /// tiers, the stone does not close, or `tier` is not a flat tier of the design; empty when
    /// nothing is cut before the tier. Builds the finished stone's solid first (the walk's
    /// mesh) and then the solid of the stone cut before the tier, so a caller with a large
    /// design runs it off the UI thread.
    #[must_use]
    pub fn pick_corners(&self, solved: &[SolvedTier], tier: usize) -> Option<Vec<PickCorner>> {
        self.stone_walk(solved)?.pick_corners(tier)
    }

    /// [`Self::pick_corners`] for every flat tier at once.
    ///
    /// One entry per `Design::tiers` tier, by tier index: the corners that tier can be cut to on
    /// the stone cut before it (none for the first tier cut). `None` when `solved` is not aligned
    /// with the tiers or the stone does not close. One walk over the stone instead of one per
    /// tier; it builds the finished stone's solid first and then one solid per tier, so a caller
    /// with a large design runs it off the UI thread.
    #[must_use]
    pub fn pick_corners_by_tier(&self, solved: &[SolvedTier]) -> Option<Vec<Vec<PickCorner>>> {
        self.stone_walk(solved)
            .map(|walk| walk.pick_corners_by_tier())
    }

    /// Which pick to mark as current in the viewport. A dormant pick must be selectable
    /// again to restore its meets. If a picked facet has lost its name, keep the marker
    /// visible because that corner cannot be selected anew.
    #[must_use]
    pub fn current_ring_pick(&self, tier: usize) -> Option<&TierMeetPick> {
        let pick = self.tier_meet_pick(tier)?;
        if self.tier_target(tier).is_some() {
            return None;
        }
        let active = self.pick_slots(tier, pick).is_ok();
        let unnamed = || {
            pick.facets.iter().any(|facet| {
                self.index_of_tier_id(facet.tier)
                    .and_then(|index| self.tiers.get(index))
                    .is_some_and(|flat| flat.names().is_empty())
            })
        };
        (active || unnamed()).then_some(pick)
    }

    /// Whether applying this pick would leave both the depth rule and the corner unchanged.
    #[must_use]
    pub fn meet_pick_is_current(&self, tier: usize, corner: &PickCorner) -> bool {
        let Some(flat) = self.tiers.get(tier) else {
            return false;
        };
        let MeetConstraint::MeetNamed(names) = &flat.constraint else {
            return false;
        };
        corner.unnamed_tier.is_none()
            && self.tier_target(tier).is_none()
            && self
                .tier_meet_pick(tier)
                .is_some_and(|stored| stored.same_corner(&corner.pick, self.meta.gear_teeth_abs()))
            && names.len() == corner.tiers.len()
            && names.iter().zip(&corner.tiers).all(|(name, &index)| {
                self.tiers
                    .get(index)
                    .is_some_and(|owner| owner.names().first().copied() == Some(name.as_str()))
            })
    }

    /// The one edit that cuts `tier` to `corner`: a batch of clearing the tier's target (only
    /// when it has one, since a target would override the meet), setting its constraint to
    /// [`MeetConstraint::MeetNamed`] with the name of every tier at the corner, and storing the
    /// pick.
    ///
    /// `None` when the corner has an unnamed tier ([`PickCorner::unnamed_tier`]) or a tier of the
    /// corner is not in the design.
    #[must_use]
    pub fn meet_pick_edit(&self, tier: usize, corner: &PickCorner) -> Option<Edit> {
        if corner.unnamed_tier.is_some() {
            return None;
        }
        self.tiers.get(tier)?;
        let names: Vec<String> = corner
            .tiers
            .iter()
            .map(|&at| {
                self.tiers
                    .get(at)
                    .and_then(|flat| flat.names().first().map(|name| (*name).to_owned()))
            })
            .collect::<Option<_>>()?;
        let mut edits = Vec::with_capacity(3);
        if self.tier_target(tier).is_some() {
            edits.push(Edit::SetTierTarget {
                index: tier,
                target: None,
            });
        }
        edits.push(Edit::SetConstraint {
            index: tier,
            constraint: MeetConstraint::MeetNamed(names),
        });
        edits.push(Edit::SetTierMeetPick {
            index: tier,
            pick: Some(corner.pick),
        });
        Some(Edit::Batch(edits))
    }

    /// Why `tier` cannot take a pick at all, `None` when it can.
    ///
    /// Nothing cut before the tier leaves no corner; the sizing tier cannot meet a corner; and a
    /// tier that is the only one anchoring its block would leave the block without a size.
    #[must_use]
    pub fn meet_pick_blocked(&self, tier: usize) -> Option<MeetPickBlock> {
        let first_cut = self
            .cutting_order()
            .into_iter()
            .find_map(|tier_ref| match tier_ref {
                crate::design::TierRef::Flat(flat) => Some(flat),
                crate::design::TierRef::Concave(_) => None,
            });
        if first_cut.is_none_or(|first| first == tier) {
            return Some(MeetPickBlock::NothingCutBefore);
        }
        if self.sizing_tier() == Some(tier) {
            return Some(MeetPickBlock::SizingTier);
        }
        let anchors = |index: usize| {
            self.tiers
                .get(index)
                .is_some_and(|flat| matches!(flat.constraint, MeetConstraint::ScaleReference(_)))
                || self.tier_target(index).is_some()
        };
        if anchors(tier) {
            let blocks: Vec<Block> = classify_blocks(&self.meet_tier_inputs());
            let block = blocks.get(tier).copied()?;
            let another = (0..self.tiers.len())
                .any(|other| other != tier && blocks.get(other) == Some(&block) && anchors(other));
            if !another {
                return Some(MeetPickBlock::SoleBlockAnchor);
            }
        }
        None
    }

    /// How every stored pick stands, by tier index, in tier order.
    ///
    /// Empty when no tier has a pick, when `solved` is not aligned with the tiers or when the
    /// stone does not close. Builds the finished stone's solid first (the walk over the stone,
    /// once), then the solid of the stone cut so far for each picked tier: `k` picked tiers
    /// build `k + 1` solids in all.
    #[must_use]
    pub fn meet_pick_states(&self, solved: &[SolvedTier]) -> Vec<(usize, MeetPickState)> {
        if self.tier_meet_picks.is_empty() {
            return Vec::new();
        }
        self.stone_walk(solved)
            .map_or_else(Vec::new, |walk| walk.meet_pick_states())
    }

    /// The authored facet slot for a pick on `tier` at wheel position `index`.
    /// With no explicit indices a pick stores zero for the single instance. Horizontal
    /// planes (table and culet) have no azimuth, so any finite position names that plane.
    #[must_use]
    pub fn picked_facet_slot(&self, tier: usize, index: f64) -> Option<usize> {
        if !index.is_finite() {
            return None;
        }
        let flat = self.tiers.get(tier)?;
        let gear = self.pick_gear();
        if flat.indices.is_empty() {
            return (is_horizontal_angle(flat.angle_deg) || same_wheel_position(0.0, index, gear))
                .then_some(0);
        }
        flat.indices
            .iter()
            .position(|&candidate| same_wheel_position(candidate, index, gear))
    }

    /// How the stored pick of tier `index` stands as far as the design alone decides it.
    /// Returns `None` when there is no pick or only the solved stone can tell.
    #[must_use]
    pub fn meet_pick_state_of_design(&self, index: usize) -> Option<MeetPickState> {
        self.pick_slots(index, self.tier_meet_pick(index)?).err()
    }

    /// Resolve the three (tier, authored instance) pairs for both the solver and the walk.
    /// Check every tier before individual facets so a removed tier always wins. Only an
    /// intact pick can be dormant and restored by changing the tier's depth rule.
    fn pick_slots(
        &self,
        index: usize,
        pick: &TierMeetPick,
    ) -> Result<[(usize, usize); 3], MeetPickState> {
        let tiers = pick.facets.map(|facet| self.index_of_tier_id(facet.tier));
        let [Some(a), Some(b), Some(c)] = tiers else {
            return Err(MeetPickState::Lost(MeetPickLoss::TierRemoved));
        };
        let mut slots = [(0, 0); 3];
        for ((entry, tier), facet) in slots.iter_mut().zip([a, b, c]).zip(&pick.facets) {
            let slot = self
                .picked_facet_slot(tier, facet.index)
                .filter(|_| tier != index)
                .ok_or(MeetPickState::Lost(MeetPickLoss::FacetRemoved))?;
            *entry = (tier, slot);
        }
        let flat = self.tiers.get(index).ok_or(MeetPickState::Dormant)?;
        let named = flat.meet_target_indices(&self.tiers);
        if self.tier_target(index).is_some() || [a, b, c].iter().any(|tier| !named.contains(tier)) {
            return Err(MeetPickState::Dormant);
        }
        Ok(slots)
    }

    /// The state of the pick of the tier at `index`.
    fn pick_state(
        &self,
        index: usize,
        pick: &TierMeetPick,
        walk: &CutWalk,
        geometry: &PickGeometry<'_>,
    ) -> MeetPickState {
        let slots = match self.pick_slots(index, pick) {
            Ok(slots) => slots,
            Err(state) => return state,
        };
        let planes = slots.map(|(tier, slot)| geometry.plane_of_slot(tier, slot));
        let [Some(a), Some(b), Some(c)] = planes else {
            return MeetPickState::Lost(MeetPickLoss::FacetRemoved);
        };
        let Some(point) = meeting_point([a, b, c]) else {
            return MeetPickState::Lost(MeetPickLoss::PlanesParallel);
        };
        let tolerance = walk.tolerance();
        let on_stone = walk
            .targets(walk.cutting_position(index))
            .iter()
            .any(|target| target.point.distance(point) <= tolerance);
        let reached = walk.facets.get(index).is_some_and(|facets| {
            let reach = |&(normal, offset): &(DVec3, f64)| normal.dot(point) - offset;
            facets.iter().any(|facet| reach(facet).abs() <= tolerance)
                && facets.iter().all(|facet| reach(facet) <= tolerance)
        });
        if on_stone && reached {
            MeetPickState::Met
        } else {
            MeetPickState::OffStone
        }
    }

    /// The solver receives an intact pick only while the names cover its tiers and no
    /// target overrides the meet. It checks the planes' independence itself.
    pub(crate) fn solver_pick(&self, index: usize) -> Option<MeetPick> {
        let pick = self.tier_meet_pick(index)?;
        let slots = self.pick_slots(index, pick).ok()?;
        let planes = std::array::from_fn(|i| {
            let (tier, _) = slots[i];
            MeetPickPlane {
                tier,
                index: self.solver_index(tier, pick.facets[i].index),
            }
        });
        Some(MeetPick { planes })
    }

    /// The index-wheel position the meet solver reads for `tier`'s facet at stored position
    /// `index`: the stored position turned by the tier's cheater offset
    /// ([`Self::cheater_offset_deg`]), so the solver builds the normal the rotated stone has.
    /// A positive offset moves the facet toward higher index numbers, as the planes are
    /// rotated. The result is not wrapped onto the wheel; the solver compares positions
    /// modulo the gear.
    ///
    /// [`Self::meet_tier_inputs`] gives the solver the same positions for the tier's own
    /// `indices`, so a pick and the facets it names are found together.
    pub(crate) fn solver_index(&self, tier: usize, index: f64) -> f64 {
        self.cheater_offset_deg(tier)
            .map_or(index, |deg| (deg / 360.0).mul_add(self.pick_gear(), index))
    }
}

#[cfg(test)]
mod tests;
