//! The identity, order and field comparisons used by snapshots, cutting sheets and trials.

mod matching;
#[cfg(test)]
mod tests;

use std::fmt::Write;

use matching::{Pairing, Positions};
use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
use pleochroma_cut_core::{
    AlignedMasts, ConstraintTier, Design, design::ConcaveTier, same_position_set,
};

/// Two known mast values that differ by at most this much count as equal.
pub const MAST_DIFF_TOLERANCE: f64 = 1e-4;

const ANGLE_TOLERANCE_DEG: f64 = 1e-9;

/// The most significant difference between two versions of a tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffStatus {
    /// Only the new design has this tier.
    Added,
    /// Only the old design has this tier.
    Removed,
    /// Content changed, possibly along with position.
    Changed,
    /// Only the position changed.
    Moved,
    /// Both position and content agree.
    Same,
}

impl DiffStatus {
    /// Text of the comparison badge.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Removed => "Removed",
            Self::Changed => "Changed",
            Self::Moved => "Moved",
            Self::Same => "Same",
        }
    }
}

/// One row, with zero-based positions in each design's own tier family.
pub struct Comparison<'a, T> {
    pub(crate) before_index: Option<usize>,
    pub(crate) after_index: Option<usize>,
    pub(crate) before: Option<&'a T>,
    pub(crate) after: Option<&'a T>,
    pub(crate) mast_before: Option<f64>,
    pub(crate) mast_after: Option<f64>,
    pub(crate) status: DiffStatus,
    pub(crate) detail: String,
    pub(crate) angle_changed: bool,
    pub(crate) indices_changed: bool,
}

#[derive(Default)]
struct Changes {
    angle_changed: bool,
    indices_changed: bool,
    fields: Vec<&'static str>,
}

impl Changes {
    fn geometry(&mut self, angle_delta: f64, indices_changed: bool) {
        self.angle_changed = !angle_delta.is_finite() || angle_delta.abs() > ANGLE_TOLERANCE_DEG;
        self.indices_changed = indices_changed;
        self.record(self.angle_changed, "angle");
        self.record(indices_changed, "indices");
    }

    fn record(&mut self, changed: bool, label: &'static str) {
        if changed {
            self.fields.push(label);
        }
    }
}

fn compare<'a, T>(
    positions: Positions,
    before: &'a [T],
    after: &'a [T],
    mast_before: Option<f64>,
    mast_after: Option<f64>,
    describe: impl FnOnce(usize, usize, &mut Changes),
) -> Comparison<'a, T> {
    let mut changes = Changes::default();
    let mut detail = String::new();
    let status = match (positions.before, positions.after) {
        (None, _) => DiffStatus::Added,
        (Some(_), None) => DiffStatus::Removed,
        (Some(old), Some(new)) => {
            describe(old, new, &mut changes);
            detail = changes.fields.join(", ");
            if old != new {
                if !detail.is_empty() {
                    detail.push_str(", ");
                }
                let _ = write!(detail, "moved from row {} to row {}", old + 1, new + 1);
            }
            if !changes.fields.is_empty() {
                DiffStatus::Changed
            } else if old != new {
                DiffStatus::Moved
            } else {
                DiffStatus::Same
            }
        }
    };
    Comparison {
        before_index: positions.before,
        after_index: positions.after,
        before: positions.before.map(|i| &before[i]),
        after: positions.after.map(|i| &after[i]),
        mast_before,
        mast_after,
        status,
        detail,
        angle_changed: changes.angle_changed,
        indices_changed: changes.indices_changed,
    }
}

fn mast(solved: Option<&[SolvedTier]>, position: Option<usize>) -> Option<f64> {
    let row = solved?.get(position?)?;
    (row.mast.is_finite() && !matches!(row.strategy, SolveStrategy::Failed)).then_some(row.mast)
}

fn nonblank_name(tier: &ConstraintTier) -> Option<&str> {
    (!tier.name.trim().is_empty()).then_some(tier.name.as_str())
}

/// Compare every flat tier, including unchanged rows. Each supplied solve must belong to
/// that exact design in that exact order. `AlignedMasts` checks length only, since a
/// `SolvedTier` carries no tier identity.
pub fn compare_flat<'a>(
    before: &'a Design,
    before_solved: Option<&[SolvedTier]>,
    after: &'a Design,
    after_solved: Option<&[SolvedTier]>,
) -> Vec<Comparison<'a, ConstraintTier>> {
    let before_solved = before_solved.filter(|rows| AlignedMasts::new(before, rows).is_some());
    let after_solved = after_solved.filter(|rows| AlignedMasts::new(after, rows).is_some());
    let mut pairs = Pairing::new(before.tiers.len(), after.tiers.len());
    pairs.reserve_by(|i| before.tier_id_at(i), |i| after.tier_id_at(i));
    pairs.reserve_by(
        |i| nonblank_name(&before.tiers[i]),
        |i| nonblank_name(&after.tiers[i]),
    );
    pairs
        .ordered()
        .into_iter()
        .map(|positions| {
            let was = mast(before_solved, positions.before);
            let now = mast(after_solved, positions.after);
            compare(
                positions,
                &before.tiers,
                &after.tiers,
                was,
                now,
                |old, new, changes| {
                    let left = &before.tiers[old];
                    let right = &after.tiers[new];
                    changes.geometry(
                        left.angle_deg - right.angle_deg,
                        !same_position_set(&left.indices, &right.indices),
                    );
                    changes.record(
                        was.zip(now)
                            .is_some_and(|(a, b)| (a - b).abs() > MAST_DIFF_TOLERANCE),
                        "mast",
                    );
                    flat_details(before, old, after, new, changes);
                },
            )
        })
        .collect()
}

fn flat_details(before: &Design, old: usize, after: &Design, new: usize, changes: &mut Changes) {
    let left = &before.tiers[old];
    let right = &after.tiers[new];
    changes.record(left.constraint != right.constraint, "meets");
    changes.record(left.imported_meet != right.imported_meet, "imported meet");
    changes.record(left.name != right.name, "name");
    changes.record(
        before.tier_notes.get(&old) != after.tier_notes.get(&new),
        "note",
    );
    changes.record(
        left.original_notes != right.original_notes,
        "original notes",
    );
    changes.record(
        !same_position_set(&left.detached, &right.detached),
        "detached facets",
    );
    changes.record(
        before.cheater_offsets_deg.get(&old) != after.cheater_offsets_deg.get(&new),
        "cheater",
    );
    let old_frosting = before
        .tier_id_at(old)
        .and_then(|id| before.tier_frosting.get(&id));
    let new_frosting = after
        .tier_id_at(new)
        .and_then(|id| after.tier_frosting.get(&id));
    changes.record(old_frosting != new_frosting, "frosting");
    changes.record(before.tier_target(old) != after.tier_target(new), "target");
    changes.record(
        before.tier_relation(old) != after.tier_relation(new),
        "relation",
    );
    changes.record(
        before.tier_surface(old) != after.tier_surface(new),
        "surface finish",
    );
    changes.record(
        before.tier_meet_pick(old) != after.tier_meet_pick(new),
        "meet point",
    );
}

/// Concave names never establish identity. Keep unchanged pairs for callers to filter.
pub fn compare_concave<'a>(
    before: &'a Design,
    after: &'a Design,
) -> Vec<Comparison<'a, ConcaveTier>> {
    let left = &before.concave_tiers;
    let right = &after.concave_tiers;
    let mut pairs = Pairing::new(left.len(), right.len());
    pairs.reserve_by(
        |i| before.concave_tier_ids.get(i),
        |i| after.concave_tier_ids.get(i),
    );
    pairs
        .ordered()
        .into_iter()
        .map(|positions| {
            compare(positions, left, right, None, None, |old, new, changes| {
                let a = &left[old];
                let b = &right[new];
                changes.geometry(
                    a.angle_deg - b.angle_deg,
                    !same_position_set(&a.indices, &b.indices),
                );
                changes.record(a.name != b.name, "name");
                changes.record(a.instructions != b.instructions, "instructions");
                changes.record(a.tool != b.tool, "tool");
                changes.record(a.tool_azimuth_deg != b.tool_azimuth_deg, "tool azimuth");
                changes.record(a.displacement != b.displacement, "displacement");
                changes.record(a.diameter_ratio != b.diameter_ratio, "tool diameter");
                changes.record(a.tool_angle_deg != b.tool_angle_deg, "tool angle");
                changes.record(a.motion != b.motion, "motion");
            })
        })
        .collect()
}
