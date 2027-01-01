//! The orbit model itself.
//!
//! It consists of [`OrbitUnit`], [`orbit_units`] (grouping a tier's
//! raw `indices` into units), and [`expected_orbit`] (the reverse -- every
//! position one requested occurrence's orbit *should* have). See the parent
//! module for the rotation and mirror model.

use crate::design::ScheduleMeta;

/// Float-equality tolerance for index-wheel azimuths.
///
/// Real `.asc` files contain fractional index tokens (see `pleochroma_formats::asc`),
/// so exact equality is never the right test. The tolerance is far below one tooth
/// (teeth are always >= 1 apart), so distinct teeth are never conflated.
pub const INDEX_TOLERANCE: f64 = 1e-3;

/// Two index-wheel positions closer than this on the gear ring are the same position. This is
/// the crate's one rule for "the same position" (the orbit edit builders and the edit apply
/// step both use it): position `0` and position `gear_teeth_abs` are the same tooth.
pub const SAME_POSITION_EPSILON: f64 = 1e-6;

/// How close two residues (positions modulo the orbit step) must lie to belong to one cluster
/// or one mirror-folded unit: four times [`INDEX_TOLERANCE`]. A residue is one position's
/// remainder, snapped to 0 within one tolerance; two residues of the same orbit can each be a
/// tolerance off the exact one, and the mirror fold (`step - residue`) carries that offset
/// across once more, so the comparison allows the sum of those four.
///
/// This is wider than the rule that tells two index-wheel positions of a tier apart
/// (`1e-6` on the gear ring, used by the edit builders in this module and by
/// [`crate::design::TierFrosting::covers_on_gear`]): grouping positions into orbits forgives the noise of
/// hand-typed fractional positions, while naming one facet does not.
const CLUSTER_TOLERANCE: f64 = INDEX_TOLERANCE * 4.0;

/// Distance between `a` and `b` on a ring of circumference `ring` -- the
/// shorter of the two arcs between them, so a value pinned at
/// `ring - epsilon` and one at `0` compare as adjacent instead of as
/// almost `ring` apart.
///
/// Both [`orbit_units`] (residues, ring size `step`) and [`expected_orbit`]
/// (gear positions, ring size `gear_teeth_abs`) produce values through
/// `rem_euclid`, which wraps a geometrically-exact `0` around to
/// `ring - epsilon` under ordinary `f64` rounding. A linear
/// `(a - b).abs()` comparison misses that wrap, so every index/residue/
/// gear-position comparison in this module and [`super::edit`] must go
/// through this instead. `ring` must be strictly positive; callers only
/// ever reach it after checking `symmetry_order`/`gear_teeth_abs` are
/// both non-zero (the only case a ring exists at all).
#[must_use]
pub fn ring_distance(a: f64, b: f64, ring: f64) -> f64 {
    let d = (a - b).abs().rem_euclid(ring);
    d.min(ring - d)
}

/// Rotates every index-wheel position in `indices` by `k_teeth` whole (or
/// fractional) teeth around the gear, wrapping modulo `gear_teeth_abs`.
///
/// The index-only half of "rotate this tier by k teeth" (see
/// [`crate::design::Design::rotate_indices`], which applies this to both a
/// tier's `indices` and its `detached` subset with the same `k_teeth` so the
/// two stay in step).
///
/// Pure and total: works on the values alone, never panics.
/// `gear_teeth_abs == 0` (no usable index wheel) returns `indices` unchanged,
/// matching [`orbit_units`]/[`expected_orbit`]'s own degenerate-schedule
/// convention.
#[must_use]
pub fn rotate_indices(indices: &[f64], k_teeth: f64, gear_teeth_abs: u32) -> Vec<f64> {
    if gear_teeth_abs == 0 {
        return indices.to_vec();
    }
    let gear = f64::from(gear_teeth_abs);
    indices
        .iter()
        .map(|&idx| (idx + k_teeth).rem_euclid(gear))
        .collect()
}

/// Mirrors every index-wheel position in `indices` about the wheel's zero
/// tooth, wrapping modulo `gear_teeth_abs`.
///
/// The index-only half of "mirror this tier to the other side of the
/// symmetry axis" (see [`crate::design::Design::mirror_indices`]). Negates
/// each position, the same reflection [`expected_orbit`]'s own
/// `mirrored_base` computes for one position.
///
/// Pure and total like [`rotate_indices`]; `gear_teeth_abs == 0` returns
/// `indices` unchanged.
#[must_use]
pub fn mirror_indices(indices: &[f64], gear_teeth_abs: u32) -> Vec<f64> {
    if gear_teeth_abs == 0 {
        return indices.to_vec();
    }
    let gear = f64::from(gear_teeth_abs);
    indices.iter().map(|&idx| (-idx).rem_euclid(gear)).collect()
}

/// One physical facet's occurrence set under the schedule's stated
/// symmetry -- see the module docs for the model.
#[derive(Debug, Clone, PartialEq)]
pub struct OrbitUnit {
    /// Members of this unit actually present in the tier's `indices`,
    /// ascending.
    pub members: Vec<f64>,
    /// How many members a *complete* orbit at this unit's residue would
    /// have (`symmetry_order`, or `2 * symmetry_order` for an off-axis
    /// facet under a mirrored schedule -- see the module docs).
    pub expected_len: usize,
}

impl OrbitUnit {
    /// `true` iff every member this unit's orbit needs is present.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.members.len() == self.expected_len
    }
}

fn is_axis_residue(residue: f64, step: f64) -> bool {
    ring_distance(residue, 0.0, step) < CLUSTER_TOLERANCE
        || ring_distance(residue, step / 2.0, step) < CLUSTER_TOLERANCE
}

/// The member count of a complete orbit unit: `order`, twice that when `doubled` (a mirrored
/// off-axis residue), computed in `u64` and held to `longest`, the largest length the target's
/// `usize` can take (`u64::MAX` on a 64-bit target, `u32::MAX` on wasm32), so it saturates
/// there instead of wrapping.
fn unit_len(order: u32, doubled: bool, longest: u64) -> usize {
    let len = u64::from(order) * if doubled { 2 } else { 1 };
    usize::try_from(len.min(longest)).unwrap_or(usize::MAX)
}

/// Groups `indices` into their orbit units under `meta`'s
/// `symmetry_order`/`mirror`/`gear_teeth_abs` -- see the module docs.
///
/// Degenerates to one trivial (`expected_len: 1`) unit per index when
/// `symmetry_order` or `gear_teeth_abs` is `0` (a schedule that states no
/// usable symmetry at all): there is no lattice to group by, so every
/// occurrence is its own orbit rather than this function guessing one.
/// Deterministic and total-order (`Vec`s throughout, no `HashMap`/
/// `HashSet`): two calls against equal input always produce units in the
/// same order.
#[must_use]
pub fn orbit_units(indices: &[f64], meta: &ScheduleMeta) -> Vec<OrbitUnit> {
    let symmetry_order = meta.symmetry_order;
    let gear_teeth_abs = meta.gear_teeth_abs();
    if symmetry_order == 0 || gear_teeth_abs == 0 {
        return indices
            .iter()
            .map(|&v| OrbitUnit {
                members: vec![v],
                expected_len: 1,
            })
            .collect();
    }
    let step = f64::from(gear_teeth_abs) / f64::from(symmetry_order);

    // Pass 1: cluster raw indices by residue mod step (every member of one
    // rotational orbit shares a residue -- see the module docs).
    let mut clusters: Vec<(f64, Vec<f64>)> = Vec::new();
    for &idx in indices {
        let mut residue = idx.rem_euclid(step);
        if ring_distance(residue, 0.0, step) < INDEX_TOLERANCE {
            residue = 0.0;
        }
        match clusters
            .iter_mut()
            .find(|(r, _)| ring_distance(*r, residue, step) < CLUSTER_TOLERANCE)
        {
            Some((_, members)) => members.push(idx),
            None => clusters.push((residue, vec![idx])),
        }
    }

    // Pass 2: fold a mirror-paired residue and its image into one unit. The order is a `u32`
    // a direct caller may set to anything: the length saturates, so it cannot overflow a
    // 32-bit `usize` (wasm32) however large the order is.
    let longest = u64::try_from(usize::MAX).unwrap_or(u64::MAX);
    let mut units: Vec<(f64, Vec<f64>, usize)> = Vec::new();
    for (residue, members) in clusters {
        let (key, expected_len) = if meta.mirror && !is_axis_residue(residue, step) {
            let mirror_residue = (step - residue).rem_euclid(step);
            (
                residue.min(mirror_residue),
                unit_len(symmetry_order, true, longest),
            )
        } else {
            (residue, unit_len(symmetry_order, false, longest))
        };
        match units
            .iter_mut()
            .find(|(k, _, _)| ring_distance(*k, key, step) < CLUSTER_TOLERANCE)
        {
            Some((_, existing, _)) => existing.extend(members),
            None => units.push((key, members, expected_len)),
        }
    }

    units.sort_by(|a, b| a.0.total_cmp(&b.0));
    units
        .into_iter()
        .map(|(_, mut members, expected_len)| {
            members.sort_by(f64::total_cmp);
            OrbitUnit {
                members,
                expected_len,
            }
        })
        .collect()
}

/// Every index-wheel position `position`'s orbit *should* occupy.
///
/// Computed under `symmetry_order`/`mirror`/`gear_teeth_abs`, independent of what any
/// tier's `indices` currently holds -- used by
/// [`crate::design::Design::add_orbit_member`] to expand one requested
/// position into its whole clean orbit before it is ever written into a
/// tier, and by the editor's slice tool to give a new facet its whole
/// symmetric orbit.
///
/// Sorted ascending, deduplicated on the ring; `symmetry_order == 0` or
/// `gear_teeth_abs == 0` (no usable symmetry) returns `[position]` unchanged.
#[must_use]
pub fn expected_orbit(
    position: f64,
    symmetry_order: u32,
    mirror: bool,
    gear_teeth_abs: u32,
) -> Vec<f64> {
    if symmetry_order == 0 || gear_teeth_abs == 0 {
        return vec![position];
    }
    let step = f64::from(gear_teeth_abs) / f64::from(symmetry_order);
    let gear = f64::from(gear_teeth_abs);
    let mut positions: Vec<f64> = (0..symmetry_order)
        .map(|k| f64::from(k).mul_add(step, position).rem_euclid(gear))
        .collect();
    if mirror {
        let mirrored_base = (-position).rem_euclid(gear);
        for k in 0..symmetry_order {
            let m = f64::from(k).mul_add(step, mirrored_base).rem_euclid(gear);
            if !positions
                .iter()
                .any(|&p| ring_distance(p, m, gear) < INDEX_TOLERANCE)
            {
                positions.push(m);
            }
        }
    }
    positions.sort_by(f64::total_cmp);
    positions.dedup_by(|a, b| ring_distance(*a, *b, gear) < INDEX_TOLERANCE);
    // `dedup_by` only ever compares sorted-adjacent elements, so it can
    // never see the one wraparound pair that matters most here: a
    // position pinned at (or very near) `0` and one at `gear - epsilon`
    // land at opposite ends of the sorted `Vec`, not next to each other,
    // even though `ring_distance` (and the geometry) call them the same
    // tooth. Fold that last pair in separately.
    let wraps = match (positions.first(), positions.last()) {
        (Some(&first), Some(&last)) if positions.len() > 1 => {
            ring_distance(first, last, gear) < INDEX_TOLERANCE
        }
        _ => false,
    };
    if wraps {
        positions.pop();
    }
    positions
}

#[cfg(test)]
mod length_tests {
    use super::{ScheduleMeta, orbit_units, unit_len};

    /// The length of an orbit unit is computed in `u64` and held to the target's
    /// longest `usize`: on a 32-bit width (`u32::MAX`) the order `u32::MAX` doubled saturates
    /// instead of wrapping, and every length that fits comes out exact.
    #[test]
    fn the_unit_length_saturates_at_the_pointer_width_instead_of_wrapping() {
        let narrow = u64::from(u32::MAX);
        let widest = usize::try_from(narrow).unwrap_or(usize::MAX);
        assert_eq!(unit_len(u32::MAX, true, narrow), widest);
        assert_eq!(unit_len(u32::MAX, false, narrow), widest);
        assert_eq!(unit_len(u32::MAX / 2 + 1, true, narrow), widest);
        assert_eq!(unit_len(4, true, narrow), 8);
        assert_eq!(unit_len(4, false, narrow), 4);
        assert_eq!(unit_len(0, true, narrow), 0);
        assert_eq!(unit_len(720, true, u64::MAX), 1440);
    }

    /// `orbit_units` is total for a direct caller: the largest `u32` order (the
    /// edit path bounds it at 720) gives a unit of the order's length, or twice it for a mirrored
    /// off-axis residue, without overflow.
    #[test]
    fn orbit_units_with_an_unbounded_symmetry_order_does_not_overflow() {
        let order = usize::try_from(u32::MAX).unwrap_or(usize::MAX);
        for mirror in [false, true] {
            let meta = ScheduleMeta {
                gear_teeth: 96,
                symmetry_order: u32::MAX,
                mirror,
                ..ScheduleMeta::default()
            };
            let units = orbit_units(&[1.0], &meta);
            assert_eq!(units.len(), 1, "mirror {mirror}");
            let len = units[0].expected_len;
            assert!(
                len == order || (mirror && len == order.saturating_mul(2)),
                "mirror {mirror}: {len}"
            );
            assert!(!units[0].is_complete());
        }
    }
}
