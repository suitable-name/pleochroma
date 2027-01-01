//! Session-only fixtures and caller-supplied time offsets.

use super::{Edit, EditChange, EditorSession, MeetConstraint, TierIndexMap};
use std::time::Duration;

pub(super) use crate::test_support::{fresh_spec, tier_with_indices as tier};

pub(super) const fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A session of five pavilion tiers named `P0` to `P4`, in that order.
pub(super) fn five_tier_session() -> EditorSession {
    let mut session = EditorSession::fresh();
    for index in 0..5 {
        session
            .apply(Edit::AddTier {
                index,
                tier: tier(
                    &format!("P{index}"),
                    -40.0,
                    &[],
                    MeetConstraint::ScaleReference(0.5),
                ),
            })
            .unwrap();
    }
    session
}

pub(super) fn tier_names(session: &EditorSession) -> Vec<&str> {
    session
        .design
        .tiers
        .iter()
        .map(|t| t.name.as_str())
        .collect()
}

/// Where a caller's own selected table row sits after `change`, as the desktop works it
/// out from the map an undo, redo or jump returns.
pub(super) fn row_after(
    row: usize,
    change: &EditChange,
    renumbering: &TierIndexMap,
    session: &EditorSession,
) -> Option<usize> {
    renumbering.map_table_row(
        row,
        change.tier_count_before,
        change.tier_count_after,
        session.design.concave_tiers.len(),
    )
}
