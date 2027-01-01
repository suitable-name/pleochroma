//! [`StoneWalk`]: one walk over a design's stone, handed to every question that is asked of it.
//!
//! Each public call of the module ([`Design::cut_meets`], [`Design::meet_targets`],
//! [`Design::meet_pick_states`], [`Design::pick_corners`], [`Design::pick_corners_by_tier`])
//! starts with the same step: the finished stone's mesh, its contacts, its anchors and its
//! schedule. A caller that asks more than one of them (an editor refresh asks four) builds the
//! walk once with [`Design::stone_walk`] and asks it; the answers are those of the `Design`
//! methods, which build a walk of their own and ask it.

use super::{CutMeet, CutMeetAnchor, CutMeets, CutWalk, MeetPlace};
use crate::design::{Design, DesignPlanes, girdle_level::GirdleLevel};
use glam::DVec3;
use pleochroma::geometry::{meet_solver::SolvedTier, stone_metrics::SolidMesh};
use pleochroma_formats::asc::AscSchedule;

/// The walk over one design's stone with the masts it was built from.
///
/// It reads the design and the solve it was made for and holds no copy of either, so it cannot
/// outlive a change of them.
pub struct StoneWalk<'a> {
    /// The design the walk was built for.
    pub(super) design: &'a Design,
    /// The masts the walk was built from.
    pub(super) solved: &'a [SolvedTier],
    /// The walk itself.
    pub(super) walk: CutWalk,
}

impl Design {
    /// Cut instructions for an export that already has the flat mesh and girdle level.
    /// Plane numbers and tier ownership come from the same schedule as the drawing.
    pub(crate) fn cut_meets_in(
        &self,
        planes: &[(DVec3, f64)],
        provenance: &DesignPlanes,
        schedule: AscSchedule,
        mesh: &SolidMesh,
        level: Option<&GirdleLevel>,
    ) -> CutMeets {
        #[cfg(test)]
        crate::design::timing_support::count_walk();
        let owners: Vec<_> = provenance
            .as_slice()
            .iter()
            .map(|plane| plane.cut().map(|cut| cut.tier))
            .collect();
        CutWalk::from_flat(self, planes, &owners, schedule, mesh).cut_meets(level)
    }

    /// The walk over this design's stone with its `solved` masts, for a caller that makes more
    /// than one of the calls [`StoneWalk`] offers.
    ///
    /// `None` exactly when `solved` is not aligned with the tiers or the finished stone does not
    /// close, which is when each of those calls answers `None` (or nothing).
    #[must_use]
    pub fn stone_walk<'a>(&'a self, solved: &'a [SolvedTier]) -> Option<StoneWalk<'a>> {
        Some(StoneWalk {
            design: self,
            solved,
            walk: CutWalk::new(self, solved)?,
        })
    }
}

impl StoneWalk<'_> {
    /// The finished stone's size, its largest extent.
    #[must_use]
    pub const fn size(&self) -> f64 {
        self.walk.size
    }

    /// [`Design::cut_meets`] on this walk.
    #[must_use]
    pub fn cut_meets(&self) -> CutMeets {
        self.walk
            .cut_meets(self.design.girdle_level(self.solved).as_ref())
    }
}

impl CutWalk {
    /// Classify each tier against the partial stone and the final girdle line.
    fn cut_meets(&self, level: Option<&GirdleLevel>) -> CutMeets {
        let tier_count = self.position.len();
        let mut tiers = vec![CutMeet::Anchor(CutMeetAnchor::NothingToMeet); tier_count];
        let mut place = vec![MeetPlace::Other; tier_count];
        for (position, &tier) in self.order.iter().enumerate() {
            let (meet, targets) = self.meet_at(position);
            if let Some(slot) = place.get_mut(tier) {
                *slot = self.place_of(tier, &meet, &targets, level);
            }
            if let Some(slot) = tiers.get_mut(tier) {
                *slot = meet;
            }
        }
        CutMeets {
            tiers,
            size: self.size,
            place,
        }
    }
}
