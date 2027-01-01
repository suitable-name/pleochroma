//! The undo step a removed tier's own pick needs, and the gear-remap step that moves the facet
//! positions of every picked corner. Kept beside `apply` to keep that file readable.

use super::{
    apply::remap_index,
    apply_frosting::remap_entries,
    edit_type::{Edit, RemapRounding},
};
use crate::design::{Design, TierId};

impl Design {
    /// Takes the pick of the removed tier `id` out of the map and returns the step that puts it
    /// back on the tier restored at `index` (part of `RemoveTier`'s inverse). `None` for a tier
    /// without a pick, which is every tier of a design that does not use them. Picks of other
    /// tiers that name the removed tier stay: they read as lost until the tier comes back.
    pub(super) fn take_tier_meet_pick_step(&mut self, id: TierId, index: usize) -> Option<Edit> {
        self.tier_meet_picks
            .remove(&id)
            .map(|pick| Edit::SetTierMeetPick {
                index,
                pick: Some(pick),
            })
    }

    /// Moves the index-wheel position of every picked facet from `from_gear` to `to_gear`
    /// teeth, with the same rounding [`Edit::RemapIndices`] gives the tiers' own `indices`, so
    /// a picked corner stays on the facets it names.
    ///
    /// Returns one [`Edit::SetTierMeetPick`] per tier it changed, each holding the pick the tier
    /// had, to be part of the remap's inverse. Empty (and nothing is touched) for a design
    /// without picks, which is every design that does not use them.
    pub(super) fn remap_meet_picks(
        &mut self,
        from_gear: i32,
        to_gear: i32,
        rounding: RemapRounding,
    ) -> Vec<Edit> {
        let tier_ids = self.tier_ids.clone();
        let changed = remap_entries(
            &mut self.tier_meet_picks,
            &tier_ids,
            |_| true,
            |pick| {
                let mut moved = *pick;
                for facet in &mut moved.facets {
                    facet.index = remap_index(facet.index, from_gear, to_gear, rounding);
                }
                Some(moved)
            },
        );
        self.remap_steps(changed, |index, old| Edit::SetTierMeetPick {
            index,
            pick: Some(old),
        })
    }
}
