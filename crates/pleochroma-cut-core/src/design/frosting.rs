//! Frosted tiers and facets: which parts of a design are authored as frosted (a diffusely
//! scattering finish instead of a polished one) rather than polished.
//!
//! # Where it lives
//!
//! A [`TierFrosting`] sits in [`Design::tier_frosting`], keyed by the tier's [`TierId`] exactly
//! like [`Design::tier_targets`] and [`Design::tier_relations`], so it survives add, remove,
//! move and undo, and widening [`super::ConstraintTier`] is not needed. A tier absent from the
//! map is polished. A design without frosting has an empty map, and its file and scenes are
//! unchanged by it.
//!
//! Frosting is authored content: it participates in `PartialEq` (by tier position, like the
//! other id-keyed annotations) and changes only through the undoable
//! [`crate::edit::Edit::SetTierFrosting`]. It changes no geometry, so it never needs a solve.
//!
//! # Whole tiers and single facets
//!
//! A tier is frosted as a whole ([`TierFrosting::Tier`], the "Frosted" toggle of a tier, and
//! what Gem Cut Studio's tier-level `frosting` states) or only at some of its facets
//! ([`TierFrosting::Facets`], the index-wheel positions of the frosted ones, which is what a
//! per-facet `frosting` attribute of a `.gcs` file states). A facet is named by its index-wheel
//! position, the same way [`super::ConstraintTier::detached`] names a detached facet.
//!
//! # From the design to the renderer
//!
//! The renderer wants one finish per facet plane. [`Design::frosted_planes_from_solved`] gives
//! the indices of the frosted planes in [`Design::planes_from_solved`]'s arrangement, and
//! [`Design::frosted_planes_in`] the same for any arrangement built from the same schedule (the
//! Cut slider's partial stones). `.asc` has no notation for frosting, so none of this reaches
//! an exported `.asc` schedule.

use super::{Design, TierId};
use glam::DVec3;
use pleochroma::{
    geometry::{GpuFacetPlane, facet_finishes_with_frosted, meet_solver::SolvedTier},
    optics::raytracer::FacetFinish,
};
use pleochroma_formats::{asc::AscSchedule, gcs::GcsTierFrosting};
use std::collections::{BTreeMap, BTreeSet};

// The one wheel comparison of the workspace lives in `pleochroma-formats`, so the vault maps
// a file's positions to slots with exactly the editor's rule.
pub(super) use pleochroma_formats::native::{SAME_INDEX_EPSILON, same_wheel_position};

/// A plane as the bits of its normal and offset: two planes are the same arrangement entry
/// exactly when their keys are equal.
pub(super) const fn plane_key(plane: &(DVec3, f64)) -> [u64; 4] {
    [
        plane.0.x.to_bits(),
        plane.0.y.to_bits(),
        plane.0.z.to_bits(),
        plane.1.to_bits(),
    ]
}

/// How one tier is frosted. See the module docs.
#[derive(Debug, Clone, PartialEq)]
pub enum TierFrosting {
    /// Every facet of the tier.
    Tier,
    /// Only the facets at these index-wheel positions: ascending, without repeats, never
    /// empty ([`Self::of_facets`] keeps that true).
    Facets(Vec<f64>),
}

/// Every frosted tier of a design, keyed by the tier's [`TierId`].
pub type TierFrostingMap = BTreeMap<TierId, TierFrosting>;

/// The sentence a `.asc` export shows for `tiers` frosted tiers; `None` for 0.
///
/// `.asc` has no notation for frosting, so the file is written polished.
#[must_use]
pub fn asc_frosting_sentence(tiers: usize) -> Option<String> {
    (tiers > 0).then(|| {
        format!(
            "The .asc format has no notation for frosting, so the {tiers} frosted {} will be \
             written polished. A Gem Cut Studio (.gcs) export or the design file keeps it.",
            if tiers == 1 { "tier" } else { "tiers" }
        )
    })
}

impl TierFrosting {
    /// The frosting of the facets at `positions`, `None` when no position is left.
    ///
    /// Finite values only, ascending, repeats (within [`SAME_INDEX_EPSILON`]) merged. A tier
    /// with no frosted facet is simply polished.
    #[must_use]
    pub fn of_facets(positions: impl IntoIterator<Item = f64>) -> Option<Self> {
        let mut list: Vec<f64> = positions.into_iter().filter(|p| p.is_finite()).collect();
        list.sort_by(f64::total_cmp);
        list.dedup_by(|later, earlier| (*later - *earlier).abs() < SAME_INDEX_EPSILON);
        (!list.is_empty()).then_some(Self::Facets(list))
    }

    /// This frosting in canonical form (see [`Self::of_facets`]); `None` when it frosts
    /// nothing.
    #[must_use]
    pub fn normalised(self) -> Option<Self> {
        match self {
            Self::Tier => Some(Self::Tier),
            Self::Facets(list) => Self::of_facets(list),
        }
    }

    /// Whether the facet at index-wheel position `index` is frosted, on a wheel of `gear` teeth:
    /// a position at the gear is the position `0`.
    #[must_use]
    pub fn covers_on_gear(&self, index: f64, gear: f64) -> bool {
        match self {
            Self::Tier => true,
            Self::Facets(list) => list.iter().any(|&p| same_wheel_position(p, index, gear)),
        }
    }

    /// This frosting with every facet position mapped through `map` (a gear change moves the
    /// positions); a whole-tier frosting is unchanged.
    #[must_use]
    pub fn with_positions_mapped(&self, map: impl Fn(f64) -> f64) -> Option<Self> {
        match self {
            Self::Tier => Some(Self::Tier),
            Self::Facets(list) => Self::of_facets(list.iter().map(|&p| map(p))),
        }
    }
}

impl Design {
    /// How the tier CURRENTLY at `index` is frosted, `None` when it is polished.
    #[must_use]
    pub fn tier_frosting(&self, index: usize) -> Option<&TierFrosting> {
        self.tier_ids
            .get(index)
            .and_then(|id| self.tier_frosting.get(id))
    }

    /// Whether the tier CURRENTLY at `index` is frosted as a whole.
    #[must_use]
    pub fn tier_is_frosted(&self, index: usize) -> bool {
        matches!(self.tier_frosting(index), Some(TierFrosting::Tier))
    }

    /// Whether the tier CURRENTLY at `index` has any frosted facet (the whole tier or some
    /// of its facets). A frosting that names positions the tier no longer has frosts nothing.
    #[must_use]
    pub fn tier_has_frosting(&self, index: usize) -> bool {
        match self.tier_frosting(index) {
            None => false,
            Some(TierFrosting::Tier) => true,
            Some(frosting) => self.tiers.get(index).is_some_and(|tier| {
                let gear = self.index_wheel_gear();
                tier.indices
                    .iter()
                    .any(|&at| frosting.covers_on_gear(at, gear))
            }),
        }
    }

    /// The index wheel's tooth count as the positions are compared: at least one.
    pub(super) fn index_wheel_gear(&self) -> f64 {
        f64::from(self.meta.gear_teeth_abs().max(1))
    }

    /// The frosting the tier at `index` would have with one facet flipped.
    ///
    /// The facet at index-wheel position `position` goes between frosted and polished, the other
    /// facets unchanged. `None` when that leaves nothing frosted; the whole-tier frosting
    /// ([`TierFrosting::Tier`]) when it leaves every facet of the tier frosted. A position that
    /// is not one of the tier's facets changes nothing.
    ///
    /// What a per-facet chip's toggle applies (through [`crate::edit::Edit::SetTierFrosting`]).
    #[must_use]
    pub fn frosting_with_facet_toggled(&self, index: usize, position: f64) -> Option<TierFrosting> {
        let current = self.tier_frosting(index).cloned();
        let Some(tier) = self.tiers.get(index) else {
            return current;
        };
        let gear = self.index_wheel_gear();
        let covered = |at: f64| {
            current
                .as_ref()
                .is_some_and(|frosting| frosting.covers_on_gear(at, gear))
        };
        let is_target = |at: f64| same_wheel_position(at, position, gear);
        if !tier.indices.iter().copied().any(is_target) {
            return current;
        }
        let frosted_now = covered(position);
        let after: Vec<f64> = tier
            .indices
            .iter()
            .copied()
            .filter(|&at| {
                if is_target(at) {
                    !frosted_now
                } else {
                    covered(at)
                }
            })
            .collect();
        if after.len() == tier.indices.len() {
            return Some(TierFrosting::Tier);
        }
        TierFrosting::of_facets(after)
    }

    /// What the tier table says about the frosting of the tier at `index`.
    ///
    /// `""` for a polished tier, `"Frosted"` for a whole frosted tier and `"Frosted: 2 of 8"`
    /// (frosted facets of the tier's facets) for a tier frosted facet by facet.
    #[must_use]
    pub fn tier_frosting_text(&self, index: usize) -> String {
        match self.tier_frosting(index) {
            None => String::new(),
            Some(TierFrosting::Tier) => "Frosted".to_owned(),
            Some(frosting) => {
                let gear = self.index_wheel_gear();
                let facets = self.tiers.get(index).map_or(0, |tier| tier.indices.len());
                let frosted = self.tiers.get(index).map_or(0, |tier| {
                    tier.indices
                        .iter()
                        .filter(|&&at| frosting.covers_on_gear(at, gear))
                        .count()
                });
                if frosted == 0 {
                    String::new()
                } else {
                    format!("Frosted: {frosted} of {facets}")
                }
            }
        }
    }

    /// Whether any tier of the design is frosted: a frosting that names only positions its tier
    /// no longer has does not count.
    #[must_use]
    pub fn has_frosting(&self) -> bool {
        !self.tier_frosting.is_empty() && (0..self.tiers.len()).any(|i| self.tier_has_frosting(i))
    }

    /// [`PartialEq`]'s check for the frosting: equal by tier position, so two designs that
    /// frost the same tiers compare equal whatever their id numbers.
    pub(super) fn tier_frosting_eq(&self, other: &Self) -> bool {
        self.positions_eq(
            other,
            self.tier_frosting.is_empty() && other.tier_frosting.is_empty(),
            |design, index| design.tier_frosting(index),
        )
    }

    /// The frosted facet planes of this design, as indices into
    /// [`Self::planes_from_solved`]'s arrangement (the preform's planes come first), ascending.
    ///
    /// Empty when the design has no frosting, and when `solved` does not fit the tiers. A
    /// tier's facets are matched to planes through the schedule's own plane provenance, so a
    /// facet whose plane was deduplicated against an earlier tier's identical plane frosts
    /// that one retained plane.
    #[must_use]
    pub fn frosted_planes_from_solved(&self, solved: &[SolvedTier]) -> Vec<u32> {
        if self.tier_frosting.is_empty() {
            return Vec::new();
        }
        let Ok(schedule) = self.try_geometry_schedule_from_solved(solved) else {
            return Vec::new();
        };
        self.frosted_planes_of_schedule(&schedule)
    }

    /// [`Self::frosted_planes_from_solved`] from the schedule of the solve.
    fn frosted_planes_of_schedule(&self, schedule: &AscSchedule) -> Vec<u32> {
        let provenance = self.turned_asc_planes(schedule).provenance;
        let preform_len = self.preform.plane_count();
        let gear = self.index_wheel_gear();
        let mut frosted = BTreeSet::new();
        for (index, tier) in self.tiers.iter().enumerate() {
            let (Some(frosting), Some(planes)) = (self.tier_frosting(index), provenance.get(index))
            else {
                continue;
            };
            for (slot, &plane) in planes.iter().enumerate() {
                let covered = match frosting {
                    TierFrosting::Tier => true,
                    TierFrosting::Facets(_) => tier
                        .indices
                        .get(slot)
                        .is_some_and(|&position| frosting.covers_on_gear(position, gear)),
                };
                if covered && let Ok(combined) = u32::try_from(preform_len + plane) {
                    frosted.insert(combined);
                }
            }
        }
        frosted.into_iter().collect()
    }

    /// The per-facet finishes of this design's stone, the list the metrics tracer takes.
    ///
    /// `gpu_planes` are [`Self::planes_from_solved`]'s planes of `solved` in the tracer's
    /// format, and `finishes[i]` is the finish of plane `i` (a concave tool, which is never
    /// frosted, takes no entry). The frosted planes are the authored frosting
    /// ([`Self::frosted_planes_from_solved`]), and the girdle band is frosted too when
    /// [`StoneRenderEffects::girdle_frosted`] is on, which is what the render shows.
    ///
    /// Empty for a design without any frosted facet, the all-polished form, so a polished design
    /// is scored with no finishes at all.
    ///
    /// [`StoneRenderEffects::girdle_frosted`]: super::StoneRenderEffects::girdle_frosted
    #[must_use]
    pub fn facet_finishes_from_solved(
        &self,
        solved: &[SolvedTier],
        gpu_planes: &[GpuFacetPlane],
    ) -> Vec<FacetFinish> {
        facet_finishes_with_frosted(
            gpu_planes,
            self.render_effects.girdle_frosted,
            &self.frosted_planes_from_solved(solved),
        )
    }

    /// The frosted planes among `planes`, as indices into `planes`, ascending.
    ///
    /// `planes` is an arrangement built from the same schedule as [`Self::planes_from_solved`]
    /// (the whole stone, or a prefix or subset of its tiers the Cut slider shows).
    ///
    /// A plane is frosted when it is bit for bit a frosted plane of the whole stone: every
    /// builder of a partial arrangement resolves a shown tier's plane exactly as the finished
    /// stone does (cheater offsets included), so the match is exact.
    #[must_use]
    pub fn frosted_planes_in(&self, solved: &[SolvedTier], planes: &[(DVec3, f64)]) -> Vec<u32> {
        if self.tier_frosting.is_empty() {
            return Vec::new();
        }
        let Ok(schedule) = self.try_geometry_schedule_from_solved(solved) else {
            return Vec::new();
        };
        let whole_frosted = self.frosted_planes_of_schedule(&schedule);
        if whole_frosted.is_empty() {
            return Vec::new();
        }
        let whole = self.planes_from_schedule(&schedule);
        let frosted_keys: BTreeSet<[u64; 4]> = whole_frosted
            .iter()
            .filter_map(|&index| usize::try_from(index).ok().and_then(|i| whole.get(i)))
            .map(plane_key)
            .collect();
        planes
            .iter()
            .enumerate()
            .filter(|(_, plane)| frosted_keys.contains(&plane_key(plane)))
            .filter_map(|(index, _)| u32::try_from(index).ok())
            .collect()
    }

    /// The sentence a `.asc` export shows when this design is frosted: `.asc` has no notation
    /// for frosting, so the file is written polished. `None` for a design without frosting.
    #[must_use]
    pub fn asc_frosting_note(&self) -> Option<String> {
        let count = (0..self.tiers.len())
            .filter(|&index| self.tier_has_frosting(index))
            .count();
        asc_frosting_sentence(count)
    }

    /// Applies the frosting a `.gcs` file states to this design, replacing any it had.
    ///
    /// The design was built from that file's converted schedule; `frosting` (see
    /// `pleochroma_formats::gcs::gcs_frosting`) names tiers by position and facets by slot in
    /// the tier's `indices`. A tier position or slot past the design is ignored.
    pub fn apply_imported_frosting(&mut self, frosting: &[(usize, GcsTierFrosting)]) {
        self.ensure_tier_ids();
        self.tier_frosting.clear();
        let gear = self.index_wheel_gear();
        for (position, how) in frosting {
            let (Some(tier), Some(&id)) = (self.tiers.get(*position), self.tier_ids.get(*position))
            else {
                continue;
            };
            let frosted = match how {
                GcsTierFrosting::Whole => Some(TierFrosting::Tier),
                GcsTierFrosting::Facets(slots) => TierFrosting::of_facets(
                    slots
                        .iter()
                        .filter_map(|&slot| tier.indices.get(slot).copied()),
                ),
                // A kind of frosting a newer format crate adds: the design cannot hold it,
                // so it is not applied rather than guessed as a whole-tier frosting.
                _ => None,
            };
            // Every facet frosted one by one is the whole tier, the one value a toggle gives
            // for that state.
            let frosted = match frosted {
                Some(TierFrosting::Facets(list))
                    if !tier.indices.is_empty()
                        && tier
                            .indices
                            .iter()
                            .all(|&at| list.iter().any(|&p| same_wheel_position(p, at, gear))) =>
                {
                    Some(TierFrosting::Tier)
                }
                other => other,
            };
            if let Some(frosted) = frosted {
                self.tier_frosting.insert(id, frosted);
            }
        }
    }

    /// This design's frosting in the terms the `.gcs` writer takes.
    ///
    /// By tier position, and for a facet-by-facet frosting by slot in the tier's `indices` (see
    /// `pleochroma_formats::gcs::to_gcs_string_with_frosting`). Empty for a design without
    /// frosting, which leaves the writer's output unchanged.
    #[must_use]
    pub fn gcs_frosting_spec(&self) -> Vec<(usize, GcsTierFrosting)> {
        if self.tier_frosting.is_empty() {
            return Vec::new();
        }
        let gear = self.index_wheel_gear();
        self.tiers
            .iter()
            .enumerate()
            .filter_map(|(position, tier)| {
                let how = match self.tier_frosting(position)? {
                    TierFrosting::Tier => GcsTierFrosting::Whole,
                    frosting @ TierFrosting::Facets(_) => {
                        let slots: Vec<usize> = tier
                            .indices
                            .iter()
                            .enumerate()
                            .filter(|&(_, &index)| frosting.covers_on_gear(index, gear))
                            .map(|(slot, _)| slot)
                            .collect();
                        if slots.is_empty() {
                            return None;
                        }
                        GcsTierFrosting::Facets(slots)
                    }
                };
                Some((position, how))
            })
            .collect()
    }
}
