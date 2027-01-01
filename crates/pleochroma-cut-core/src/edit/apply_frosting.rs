//! The gear-remap step that moves the facet positions of a tier frosted facet by facet, the
//! pruning of facet positions a modified tier no longer names, and the helper the three facet
//! remaps (frosting, surface, picked corners) share. Kept beside `apply` to keep that file
//! readable.

use super::{
    apply::remap_index,
    edit_type::{Edit, RemapRounding},
};
use crate::{
    design::{Design, TierFrosting, TierId},
    orbit::{SAME_POSITION_EPSILON, ring_distance},
};
use std::collections::BTreeMap;

/// Replaces, in `map`, every entry that `selects` and whose tier is one of `tier_ids` by
/// `moved(entry)` (or removes it when that is `None`), and returns each such tier's id with the
/// entry it had. An entry of a tier that is not in `tier_ids` is left as it is.
///
/// The one body of the three facet remaps: what differs is which entries move and how.
pub(super) fn remap_entries<V: Clone>(
    map: &mut BTreeMap<TierId, V>,
    tier_ids: &[TierId],
    selects: impl Fn(&V) -> bool,
    moved: impl Fn(&V) -> Option<V>,
) -> Vec<(TierId, V)> {
    let ids: Vec<TierId> = map.keys().copied().collect();
    let mut changed = Vec::new();
    for id in ids {
        if !tier_ids.contains(&id) {
            continue;
        }
        let Some(old) = map.get(&id).filter(|entry| selects(entry)).cloned() else {
            continue;
        };
        match moved(&old) {
            Some(entry) => {
                map.insert(id, entry);
            }
            None => {
                map.remove(&id);
            }
        }
        changed.push((id, old));
    }
    changed
}

impl Design {
    /// The inverse step of each entry [`remap_entries`] changed: `step` is given the position of
    /// the entry's tier and the entry as it was.
    pub(super) fn remap_steps<V>(
        &self,
        changed: Vec<(TierId, V)>,
        step: impl Fn(usize, V) -> Edit,
    ) -> Vec<Edit> {
        changed
            .into_iter()
            .filter_map(|(id, old)| self.index_of_tier_id(id).map(|index| step(index, old)))
            .collect()
    }

    /// Removes, from the frosting and the surface of the tier at `index`, every facet position
    /// that names no facet of `new_indices` (two positions are the same facet when they are
    /// less than `1e-6` apart on the index wheel, so `0` and the gear are one). Returns the
    /// [`Edit::SetTierFrosting`] and [`Edit::SetTierSurface`] steps that put back what was
    /// removed; empty (and nothing touched) when every position still names a facet.
    pub(super) fn prune_stale_facet_positions(
        &mut self,
        index: usize,
        new_indices: &[f64],
    ) -> Vec<Edit> {
        let mut inverse = Vec::new();
        let Some(&id) = self.tier_ids.get(index) else {
            return inverse;
        };
        let gear = f64::from(self.meta.gear_teeth.unsigned_abs()).max(1.0);
        let named = |position: f64| {
            new_indices
                .iter()
                .any(|&facet| ring_distance(facet, position, gear) < SAME_POSITION_EPSILON)
        };
        if let Some(TierFrosting::Facets(list)) = self.tier_frosting.get(&id).cloned()
            && list.iter().any(|&p| !named(p))
        {
            match TierFrosting::of_facets(list.iter().copied().filter(|&p| named(p))) {
                Some(kept) => {
                    self.tier_frosting.insert(id, kept);
                }
                None => {
                    self.tier_frosting.remove(&id);
                }
            }
            inverse.push(Edit::SetTierFrosting {
                index,
                frosting: Some(TierFrosting::Facets(list)),
            });
        }
        if let Some(old) = self.tier_surfaces.get(&id).cloned()
            && old.facets.iter().any(|&(p, _)| !named(p))
        {
            let mut kept = old.clone();
            kept.facets.retain(|&(p, _)| named(p));
            match kept.normalised_on_gear(gear) {
                Some(kept) => {
                    self.tier_surfaces.insert(id, kept);
                }
                None => {
                    self.tier_surfaces.remove(&id);
                }
            }
            inverse.push(Edit::SetTierSurface {
                index,
                surface: Some(old),
            });
        }
        inverse
    }

    /// Moves the facet positions of every tier frosted facet by facet from `from_gear` to
    /// `to_gear` teeth, with the same rounding [`Edit::RemapIndices`] gives the tiers'
    /// own `indices`, so a frosted facet stays on the facet it names.
    ///
    /// Returns one [`Edit::SetTierFrosting`] per tier it changed, each holding the frosting
    /// the tier had, to be part of the remap's inverse. Empty (and nothing is touched) for a
    /// design without per-facet frosting, which is every design that does not use it. The
    /// facets of a per-facet surface finish move the same way
    /// ([`Design::remap_surface_facets`]), and their inverse steps are appended.
    pub(super) fn remap_frosted_facets(
        &mut self,
        from_gear: i32,
        to_gear: i32,
        rounding: RemapRounding,
    ) -> Vec<Edit> {
        let tier_ids = self.tier_ids.clone();
        let changed = remap_entries(
            &mut self.tier_frosting,
            &tier_ids,
            |frosting| matches!(frosting, TierFrosting::Facets(_)),
            |frosting| {
                frosting.with_positions_mapped(|position| {
                    remap_index(position, from_gear, to_gear, rounding)
                })
            },
        );
        let mut inverse = self.remap_steps(changed, |index, old| Edit::SetTierFrosting {
            index,
            frosting: Some(old),
        });
        inverse.extend(self.remap_surface_facets(from_gear, to_gear, rounding));
        inverse
    }
}
