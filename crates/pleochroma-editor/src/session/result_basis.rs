use super::{EditorSession, HistoryDesignId};

/// The designs a result describes: the one it was made for and those reached
/// by changes that leave the result valid.
///
/// A result that also depends on a custom material, light or setting must
/// compare that input's key separately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultBasis {
    designs: Vec<HistoryDesignId>,
}

impl ResultBasis {
    /// Records the session's current design.
    #[must_use]
    pub fn of(session: &EditorSession) -> Self {
        Self::at(session.current_design_id())
    }

    /// Records the identity of the design the result was made for.
    #[must_use]
    pub fn at(design: HistoryDesignId) -> Self {
        Self { designs: vec![design] }
    }

    /// Whether this result describes the supplied design.
    #[must_use]
    pub fn describes(&self, design: &HistoryDesignId) -> bool {
        self.designs.contains(design)
    }

    /// Whether this result belongs to the supplied design's document.
    #[must_use]
    pub fn same_document(&self, design: &HistoryDesignId) -> bool {
        self.designs.first().is_some_and(|id| id.same_document(design))
    }

    /// Extends a result valid before an edit to the current design in the same document.
    /// Drops identities that are no longer reachable through history.
    pub fn carry_over(&mut self, from: &HistoryDesignId, session: &EditorSession) -> bool {
        let now = session.current_design_id();
        if !self.describes(from) || !from.same_document(&now) {
            return false;
        }
        self.designs
            .retain(|id| session.history_position_of(id).is_some());
        if !self.describes(&now) {
            self.designs.push(now);
        }
        true
    }
}

/// Whether an existing result no longer describes the open design.
#[must_use]
pub fn basis_is_stale(result: Option<&ResultBasis>, now: &HistoryDesignId) -> bool {
    result.is_some_and(|basis| !basis.describes(now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ms, one_tier, push_step};
    use pleochroma_cut_core::Edit;

    #[test]
    fn a_result_is_current_again_after_undo_and_stays_current_through_a_carried_edit() {
        let mut session = one_tier();
        let mut basis = ResultBasis::of(&session);
        assert!(basis.describes(&session.current_design_id()));
        push_step(&mut session);
        assert!(!basis.describes(&session.current_design_id()));
        session.undo().unwrap().unwrap();
        assert!(basis.describes(&session.current_design_id()));

        let before = set_note(&mut session, "n");
        assert!(basis.carry_over(&before, &session));
        assert!(basis.describes(&session.current_design_id()));
        session.undo().unwrap().unwrap();
        assert!(basis.describes(&session.current_design_id()));
        session.redo().unwrap().unwrap();
        assert!(basis.describes(&session.current_design_id()));

        push_step(&mut session);
        let untouched = basis.clone();
        let before = set_note(&mut session, "m");
        assert!(!basis.carry_over(&before, &session));
        assert_eq!(basis, untouched);

        let mut fresh = ResultBasis::of(&session);
        let before = set_note(&mut session, "k");
        assert!(fresh.carry_over(&before, &session));
        assert!(fresh.carry_over(&before, &session));
        assert_eq!(fresh.designs.len(), 2);

        let mut run = ResultBasis::of(&session);
        for n in 0..300 {
            let before = session.current_design_id();
            session.nudge_angles(&[0], -0.01, ms(n)).unwrap().unwrap();
            assert!(run.carry_over(&before, &session));
        }
        assert!(run.describes(&session.current_design_id()));
        assert_eq!(run.designs.len(), 2);

        let before = session.current_design_id();
        let untouched = run.clone();
        session.replace_with(one_tier());
        let now = session.current_design_id();
        assert!(!run.carry_over(&before, &session));
        assert_eq!(run, untouched);
        assert!(!run.same_document(&now));
        assert!(!run.describes(&now));
        assert!(!basis_is_stale(None, &now));
        assert!(basis_is_stale(Some(&run), &now));
        assert_eq!(ResultBasis::at(now), ResultBasis::of(&session));
    }

    fn set_note(session: &mut EditorSession, note: &str) -> HistoryDesignId {
        let before = session.current_design_id();
        session
            .apply(Edit::SetTierNote { index: 0, note: Some(note.into()) })
            .unwrap();
        before
    }
}
