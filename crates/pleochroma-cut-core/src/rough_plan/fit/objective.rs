//! What a fit pass maximises, and the candidates it ranks by it.
//!
//! The plain and the Required fits maximise the volume, which is the scale `k` of a pose
//! (`k^3 * volume` is monotone in `k`). A Preferred rule's scored pass maximises the delivered
//! value, volume times the rule's factor of the pose. The weight `factor^(1/3)` puts that value
//! on the scale axis: `(k * weight)^3 * volume = k^3 * volume * factor`. Every stage that ranks
//! poses (screening, basins, pruning, polish) compares this key, never the raw scale.

use super::{BASIN_ALIGNMENT, orient::Quat};
use crate::rough_plan::orientation::ResolvedRule;

/// What a fit pass maximises.
#[derive(Clone, Copy)]
pub(super) enum Objective<'a> {
    /// The volume of the stone: the key of a pose is its scale, untouched.
    Volume,
    /// The volume times the factor of the rule for the pose.
    Scored(&'a ResolvedRule),
}

impl Objective<'_> {
    /// The weight `factor^(1/3)` of a pose with caliper-frame `axes`, `None` for the volume
    /// objective (which never multiplies, so its keys are the scales bit for bit).
    pub(super) fn scored_weight(self, axes: &[[f64; 3]; 3]) -> Option<f64> {
        match self {
            Self::Volume => None,
            Self::Scored(rule) => Some(rule.factor_for_exact_axes(axes).cbrt()),
        }
    }

    /// The weight of a pose: `1.0` for the volume objective.
    #[cfg(test)]
    pub(super) fn weight(self, axes: &[[f64; 3]; 3]) -> f64 {
        self.scored_weight(axes).unwrap_or(1.0)
    }

    /// The key of a pose of scale `k` with `axes`: `k` itself for the volume objective, `k` times
    /// the weight for a scored one. `key^3 * volume` is the value the pose delivers.
    pub(super) fn key(self, k: f64, axes: &[[f64; 3]; 3]) -> f64 {
        weighted(k, self.scored_weight(axes))
    }
}

/// `k` times `weight`; `k` itself, with no operation, when there is no weight.
pub(super) fn weighted(k: f64, weight: Option<f64>) -> f64 {
    weight.map_or(k, |weight| k * weight)
}

/// An orientation held by a search: its ranking `key`, its true scale `k`, the rotation and the
/// stone's centre. For the volume objective `key == k`.
#[derive(Clone, Copy)]
pub(super) struct OrientCandidate {
    /// The value the candidate is ranked by (see [`Objective::key`]).
    pub(super) key: f64,
    /// The scale of the pose.
    pub(super) k: f64,
    /// The orientation.
    pub(super) quat: Quat,
    /// The stone's centre.
    pub(super) center: [f64; 3],
}

impl OrientCandidate {
    /// A candidate of scale `k` whose key is `k` times `weight` (`k` when there is no weight).
    pub(super) fn new(k: f64, weight: Option<f64>, quat: Quat, center: [f64; 3]) -> Self {
        Self {
            key: weighted(k, weight),
            k,
            quat,
            center,
        }
    }
}

/// Whether two orientations lie in one basin (closer than about 15 degrees).
fn same_basin(first: Quat, second: Quat) -> bool {
    first.alignment(second) >= BASIN_ALIGNMENT
}

/// Whether [`insert_candidate`] would change `kept` for `candidate`: the tests it applies
/// before it modifies anything. A candidate with a smaller key never enters when this
/// one does not, so the mesh check is only worth running for a candidate that passes.
pub(super) fn would_enter(
    kept: &[OrientCandidate],
    candidate: OrientCandidate,
    cap: usize,
) -> bool {
    if kept.len() >= cap && kept.last().is_some_and(|worst| candidate.key <= worst.key) {
        return false;
    }
    !kept
        .iter()
        .any(|held| held.key >= candidate.key && same_basin(held.quat, candidate.quat))
}

/// Adds `candidate` to `kept`, the best orientation of each basin sorted by key
/// descending, holding at most `cap` basins.
///
/// A candidate in the basin of a held orientation that is at least as good is dropped; one
/// that is better replaces every held orientation of its basin (a candidate between two
/// held basins can be in both). Otherwise it takes a free slot or, when `kept` is full,
/// the place of the worst held basin if it beats that one. The held orientations are
/// therefore always pairwise in different basins. A candidate that does not beat the worst
/// key of a full `kept` never changes it.
pub(super) fn insert_candidate(
    kept: &mut Vec<OrientCandidate>,
    candidate: OrientCandidate,
    cap: usize,
) {
    if kept.len() >= cap && kept.last().is_some_and(|worst| candidate.key <= worst.key) {
        return;
    }
    if kept
        .iter()
        .any(|held| held.key >= candidate.key && same_basin(held.quat, candidate.quat))
    {
        return;
    }
    kept.retain(|held| !same_basin(held.quat, candidate.quat));
    if kept.len() >= cap {
        kept.pop();
    }
    kept.push(candidate);
    kept.sort_by(|item_a, item_b| item_b.key.total_cmp(&item_a.key));
}
