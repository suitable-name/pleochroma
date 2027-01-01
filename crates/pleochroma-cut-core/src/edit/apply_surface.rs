//! The surface edits split out of `apply`.
//!
//! They are the undo step a removed tier's surface needs and the gear-remap step that moves the
//! facet positions of a surface finished facet by facet. Kept beside `apply` to keep that file
//! readable.

use super::{
    apply::remap_index,
    apply_frosting::remap_entries,
    edit_type::{Edit, RemapRounding},
};
use crate::design::{Design, TierId};

impl Design {
    /// Takes the surface of the removed tier `id` out of the map and returns the step that puts
    /// it back on the tier restored at `index` (part of `RemoveTier`'s inverse). `None` for a
    /// tier without a surface, which is every tier of a design that does not use it.
    pub(super) fn take_tier_surface_step(&mut self, id: TierId, index: usize) -> Option<Edit> {
        self.tier_surfaces
            .remove(&id)
            .map(|surface| Edit::SetTierSurface {
                index,
                surface: Some(surface),
            })
    }

    /// Moves the facet positions of every tier finished facet by facet from `from_gear` to
    /// `to_gear` teeth, with the same rounding [`Edit::RemapIndices`] gives the tiers' own
    /// `indices`, so a facet's finish stays on the facet it names.
    ///
    /// Returns one [`Edit::SetTierSurface`] per tier it changed, each holding the surface the
    /// tier had, to be part of the remap's inverse. Empty (and nothing is touched) for a design
    /// without per-facet surfaces, which is every design that does not use them.
    pub(super) fn remap_surface_facets(
        &mut self,
        from_gear: i32,
        to_gear: i32,
        rounding: RemapRounding,
    ) -> Vec<Edit> {
        let tier_ids = self.tier_ids.clone();
        let changed = remap_entries(
            &mut self.tier_surfaces,
            &tier_ids,
            |surface| !surface.facets.is_empty(),
            |surface| {
                surface
                    .with_positions_mapped_on_gear(f64::from(to_gear.unsigned_abs()), |position| {
                        remap_index(position, from_gear, to_gear, rounding)
                    })
            },
        );
        self.remap_steps(changed, |index, old| Edit::SetTierSurface {
            index,
            surface: Some(old),
        })
    }
}
