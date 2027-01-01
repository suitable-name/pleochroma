//! [`same_position_set`], the index-wheel position-set test every compare view shares, and
//! [`diff_concave_tiers`], a positional before/after comparison of concave tiers.

use crate::design::ConcaveTier;

/// Two index-wheel positions closer than this are the same position.
const POSITION_TOLERANCE: f64 = 1e-6;

/// Whether `a` and `b` hold the same positions, in any order (within 1e-6). The one position-set
/// comparison of the compare views (`pleochroma_editor::snapshot::compare_rows`).
#[must_use]
pub fn same_position_set(a: &[f64], b: &[f64]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let sorted = |list: &[f64]| {
        let mut list = list.to_vec();
        list.sort_by(f64::total_cmp);
        list
    };
    sorted(a)
        .iter()
        .zip(sorted(b))
        .all(|(x, y)| (x - y).abs() < POSITION_TOLERANCE)
}

/// One concave tier's before/after comparison, position by position -- see
/// [`diff_concave_tiers`].
#[derive(Debug, Clone, PartialEq)]
pub struct ConcaveTierDelta {
    /// Position in both [`crate::design::Design::concave_tiers`] lists.
    pub position: usize,
    /// The tier in `before`, or `None` when it was added.
    pub before: Option<ConcaveTier>,
    /// The tier in `after`, or `None` when it was removed.
    pub after: Option<ConcaveTier>,
}

impl ConcaveTierDelta {
    /// `true` iff the tier exists on both sides and differs in any field
    /// (tool code, θ, displacement, diameter, angle, motion, facet angle,
    /// indices, name).
    #[must_use]
    pub fn changed(&self) -> bool {
        matches!((&self.before, &self.after), (Some(b), Some(a)) if b != a)
    }
}

/// Compares two concave tier lists position by position and reports only the
/// positions that differ.
///
/// A tier present on one side only (added or removed) or present on both with
/// any field changed is reported. Unchanged positions are left out, so two
/// designs that agree on every concave tier compare as an empty list.
///
/// Positional: inserting a tier shifts every later position. Without this, a compare between
/// two snapshots that differ only in a concave tier would read as "no change".
#[must_use]
pub fn diff_concave_tiers(before: &[ConcaveTier], after: &[ConcaveTier]) -> Vec<ConcaveTierDelta> {
    (0..before.len().max(after.len()))
        .filter_map(|position| {
            let (b, a) = (before.get(position), after.get(position));
            (b != a).then(|| ConcaveTierDelta {
                position,
                before: b.cloned(),
                after: a.cloned(),
            })
        })
        .collect()
}
