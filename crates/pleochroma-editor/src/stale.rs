//! Design identities for results that keep a separate staleness badge.
//!
//! A result becomes stale when the open design falls outside its basis. Undo
//! can return to a design the result still describes.
//!
//! Every place that replaces the proposal stamps it.

use crate::{EditorSession, HistoryDesignId, ResultBasis, basis_is_stale};
use std::collections::BTreeMap;

/// The analysis result to track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResultKind {
    /// "Retarget for material"'s held proposal.
    Retarget,
    #[cfg(test)]
    Other,
}

/// The basis of each result that has a staleness badge.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaleStamps {
    stamps: BTreeMap<ResultKind, ResultBasis>,
}

impl StaleStamps {
    /// An empty registry (usable in a `const` context, e.g. a `thread_local!`).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stamps: BTreeMap::new(),
        }
    }

    /// Records the basis of the latest result of this kind.
    pub fn stamp(&mut self, kind: ResultKind, basis: ResultBasis) {
        self.stamps.insert(kind, basis);
    }

    /// Forgets `kind`'s stamp, so a badge can never outlive its result.
    pub fn clear(&mut self, kind: ResultKind) {
        self.stamps.remove(&kind);
    }

    /// Keeps every stamp that was current before an edit that cannot change its result, see
    /// [`ResultBasis::carry_over`].
    pub fn carry_over(&mut self, from: &HistoryDesignId, session: &EditorSession) {
        for basis in self.stamps.values_mut() {
            basis.carry_over(from, session);
        }
    }

    /// The basis of the current result of this kind.
    #[must_use]
    pub fn get(&self, kind: ResultKind) -> Option<&ResultBasis> {
        self.stamps.get(&kind)
    }

    /// Whether an existing result no longer describes the open design.
    #[must_use]
    pub fn is_stale(&self, kind: ResultKind, now: &HistoryDesignId) -> bool {
        basis_is_stale(self.get(kind), now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{one_tier, push_step};
    use pleochroma_cut_core::Edit;

    #[test]
    fn a_stamp_follows_an_edit_that_changes_nothing_it_reads() {
        let kind = ResultKind::Retarget;
        let mut session = one_tier();
        let mut stamps = StaleStamps::default();
        stamps.stamp(kind, ResultBasis::of(&session));

        let before = session.current_design_id();
        session
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the width applies");
        stamps.carry_over(&before, &session);
        assert!(!stamps.is_stale(kind, &session.current_design_id()));

        push_step(&mut session);
        assert!(stamps.is_stale(kind, &session.current_design_id()));

        let mut empty = StaleStamps::default();
        let before = session.current_design_id();
        empty.carry_over(&before, &session);
        assert_eq!(empty, StaleStamps::default());
    }

    #[test]
    fn a_retarget_result_is_stale_only_while_the_design_is_another() {
        let kind = ResultKind::Retarget;
        let mut session = one_tier();
        let mut stamps = StaleStamps::default();
        assert!(!stamps.is_stale(kind, &session.current_design_id()));
        stamps.stamp(kind, ResultBasis::of(&session));
        assert!(!stamps.is_stale(kind, &session.current_design_id()));

        push_step(&mut session);
        assert!(stamps.is_stale(kind, &session.current_design_id()));
        session.undo().unwrap().unwrap();
        assert!(!stamps.is_stale(kind, &session.current_design_id()));

        session.redo().unwrap().unwrap();
        let now = session.current_design_id();
        let basis = ResultBasis::of(&session);
        stamps.stamp(kind, basis.clone());
        assert_eq!(stamps.get(kind), Some(&basis));
        assert!(!stamps.is_stale(kind, &now));

        stamps.stamp(ResultKind::Other, basis.clone());
        stamps.clear(kind);
        assert_eq!(stamps.get(kind), None);
        assert_eq!(stamps.get(ResultKind::Other), Some(&basis));
        stamps.clear(ResultKind::Other);
        for kind in [kind, ResultKind::Other] {
            assert_eq!(stamps.get(kind), None);
            assert!(!stamps.is_stale(kind, &now));
        }
    }
}
