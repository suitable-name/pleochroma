//! The printed proportions of the open design and their history.
//!
//! The figures describe the published source, not the cut, so they are not a field of
//! `Design`: comparing and replaying designs must not react to them. The session keeps them
//! beside the history. A change is an empty history step whose revision keys the figures
//! before and after it, so Undo, Redo and History jumps move them.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::Edit;

use super::{EditChange, EditorSession, SessionEditError};

/// The figures, or `None` for a design that states none.
type Printed = Option<ExternalProportions>;

/// The figures on both sides of one history step.
#[derive(Clone, Copy)]
struct PrintedChange {
    before: Printed,
    after: Printed,
}

/// The figures of the current position and the changes held by history steps.
#[derive(Default)]
pub(super) struct PrintedHistory {
    now: Printed,
    changes: BTreeMap<u64, PrintedChange>,
    just_changed: bool,
}

/// Each figure's bits, so that equal means bit equal.
fn figure_bits(p: ExternalProportions) -> [Option<u64>; 5] {
    [p.vol_w3, p.lw, p.cw, p.pw, p.hw].map(|figure| figure.map(f64::to_bits))
}

fn same_figures(a: Printed, b: Printed) -> bool {
    a.map(figure_bits) == b.map(figure_bits)
}

/// `printed`, or `None` for a record without a single figure.
fn stated(printed: Printed) -> Printed {
    printed.filter(|p| {
        [p.vol_w3, p.lw, p.cw, p.pw, p.hw]
            .iter()
            .any(Option::is_some)
    })
}

impl PrintedHistory {
    /// The figures at `position`, where `revisions` holds the revision of every history
    /// step and step `i` leads to position `i + 1`.
    fn at(&self, revisions: &[u64], position: usize) -> Printed {
        let (done, undone) = revisions.split_at(position.min(revisions.len()));
        done.iter()
            .rev()
            .find_map(|revision| self.changes.get(revision))
            .map(|change| change.after)
            .or_else(|| {
                undone
                    .iter()
                    .find_map(|revision| self.changes.get(revision))
                    .map(|change| change.before)
            })
            .unwrap_or(self.now)
    }

    /// Moves the figures to `position` after an undo, redo or jump.
    fn replayed(&mut self, revisions: &[u64], position: usize) {
        let now = self.at(revisions, position);
        self.just_changed = !same_figures(self.now, now);
        self.now = now;
    }

    /// Records that the step just applied did not touch the figures.
    pub(super) const fn edited(&mut self) {
        self.just_changed = false;
    }
}

impl EditorSession {
    /// The printed proportions of the design at the current position.
    #[must_use]
    pub const fn printed_proportions(&self) -> Option<ExternalProportions> {
        self.printed.now
    }

    /// Takes what a loaded design states. No history step, and it counts as saved.
    pub fn seed_printed_proportions(&mut self, printed: Option<ExternalProportions>) {
        self.printed = PrintedHistory {
            now: stated(printed),
            ..PrintedHistory::default()
        };
    }

    /// Changes the printed proportions as one history step. A record without a figure is
    /// `None`. `Ok(None)` when the figures are bit equal to the current ones.
    ///
    /// # Errors
    ///
    /// The session's refusal of the history step; nothing changes then.
    pub fn set_printed_proportions(
        &mut self,
        after: Option<ExternalProportions>,
    ) -> Result<Option<EditChange>, SessionEditError> {
        let after = stated(after);
        let before = self.printed.now;
        if same_figures(before, after) {
            return Ok(None);
        }
        let (change, _) = self.try_apply_mapped(
            Edit::Batch(Vec::new()),
            Some("Change printed proportions"),
        )?;
        if let Some(revision) = self.steps.newest_done_revision() {
            let held: BTreeSet<u64> = self.history_revisions().into_iter().collect();
            self.printed.changes.retain(|key, _| held.contains(key));
            self.printed
                .changes
                .insert(revision, PrintedChange { before, after });
        }
        self.printed.now = after;
        self.printed.just_changed = true;
        Ok(Some(change))
    }

    /// Whether the last edit, undo, redo or jump changed the printed proportions.
    #[must_use]
    pub const fn printed_proportions_just_changed(&self) -> bool {
        self.printed.just_changed
    }

    /// Follows the history after an undo, redo or jump.
    pub(super) fn replay_printed_proportions(&mut self) {
        let revisions = self.history_revisions();
        let position = self.history_position();
        self.printed.replayed(&revisions, position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lw(value: f64) -> ExternalProportions {
        ExternalProportions {
            lw: Some(value),
            ..ExternalProportions::default()
        }
    }

    fn held(session: &EditorSession) -> Option<f64> {
        session.printed_proportions().and_then(|p| p.lw)
    }

    fn set(session: &mut EditorSession, value: f64) {
        session
            .set_printed_proportions(Some(lw(value)))
            .expect("the step applies")
            .expect("the figures differ");
    }

    fn girdle(session: &mut EditorSession, mm: f64) {
        session
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(mm),
            })
            .expect("the width applies");
    }

    #[test]
    fn printed_proportions_follow_every_way_along_the_history() {
        let mut session = EditorSession::fresh();
        set(&mut session, 1.1);
        girdle(&mut session, 5.0);
        set(&mut session, 1.2);

        let mut seen = Vec::new();
        for _ in 0..3 {
            session.undo().expect("undo").expect("a step");
            seen.push(held(&session));
        }
        for _ in 0..3 {
            session.redo().expect("redo").expect("a step");
            seen.push(held(&session));
        }
        for position in [1, 3, 0] {
            session.jump_to(position).expect("jumps");
            seen.push(held(&session));
        }
        session.jump_to_mapped(2).0.expect("jumps");
        seen.push(held(&session));
        session.undo_mapped().expect("undo").expect("a step");
        seen.push(held(&session));
        session.redo_mapped().expect("redo").expect("a step");
        seen.push(held(&session));
        assert_eq!(
            seen,
            [
                Some(1.1),
                Some(1.1),
                None,
                Some(1.1),
                Some(1.1),
                Some(1.2),
                Some(1.1),
                Some(1.2),
                None,
                Some(1.1),
                Some(1.1),
                Some(1.1),
            ]
        );

        session.jump_to(1).expect("jumps");
        set(&mut session, 1.3);
        assert!(session.redo().expect("redo").is_none());
        assert_eq!(held(&session), Some(1.3));
        assert!(session.jump_to(99).is_err());
        assert_eq!(held(&session), Some(1.3));
    }

    #[test]
    fn printed_proportions_are_a_step_and_a_saved_position() {
        let mut session = EditorSession::fresh();
        session.seed_printed_proportions(Some(lw(1.0)));
        assert_eq!(session.history_position(), 0);
        assert!(!session.is_dirty());
        assert_eq!(held(&session), Some(1.0));

        session.mark_saved();
        let same = session.set_printed_proportions(Some(lw(1.0)));
        assert!(same.expect("no error").is_none());
        assert_eq!(session.history_position(), 0);

        set(&mut session, 1.05);
        assert_eq!(session.undo_hint(), "Change printed proportions");
        assert!(session.is_dirty());
        let point = session.save_point();

        session.undo().expect("undo").expect("a step");
        assert_eq!(held(&session), Some(1.0));
        assert!(!session.is_dirty());

        session.mark_saved_at(point);
        assert!(session.is_dirty());

        session
            .set_printed_proportions(Some(ExternalProportions::default()))
            .expect("the step applies")
            .expect("the figures are cleared");
        assert!(session.printed_proportions().is_none());
        assert_eq!(session.history_position(), 1);
        assert_eq!(session.history_revisions().len(), 1);

        session.seed_printed_proportions(Some(ExternalProportions::default()));
        assert!(session.printed_proportions().is_none());
        assert_eq!(session.history_position(), 1);
        assert_eq!(session.history_revisions().len(), 1);
    }

    #[test]
    fn the_figures_of_a_position_are_read_from_the_held_changes() {
        let change = |before: f64, after: f64| PrintedChange {
            before: Some(lw(before)),
            after: Some(lw(after)),
        };
        let mut history = PrintedHistory {
            now: Some(lw(1.9)),
            changes: BTreeMap::from([(4, change(1.1, 1.2)), (7, change(1.2, 1.3))]),
            just_changed: false,
        };
        let revisions = [3, 4, 5, 7];
        let read = |history: &PrintedHistory, revisions: &[u64], position: usize| {
            history.at(revisions, position).and_then(|p| p.lw)
        };
        let seen: Vec<_> = (0..=4)
            .map(|position| read(&history, &revisions, position))
            .collect();
        assert_eq!(
            seen,
            [Some(1.1), Some(1.1), Some(1.2), Some(1.2), Some(1.3)]
        );

        history.changes.clear();
        assert_eq!(read(&history, &revisions, 2), Some(1.9));

        history.changes.insert(7, change(1.2, 1.3));
        assert_eq!(read(&history, &[5, 7], 0), Some(1.2));
    }

    #[test]
    fn a_full_history_keeps_the_figures_of_its_first_position() {
        let mut session = EditorSession::fresh();
        set(&mut session, 1.1);
        let mut len = session.history_revisions().len();
        for step in 0..10_000 {
            girdle(&mut session, if step % 2 == 0 { 5.0 } else { 6.0 });
            let now = session.history_revisions().len();
            if now == len {
                break;
            }
            len = now;
        }
        set(&mut session, 1.2);
        session.jump_to(0).expect("jumps");
        assert_eq!(held(&session), Some(1.1));
        assert_eq!(session.printed.changes.len(), 1);
    }

    #[test]
    fn only_the_move_over_the_figures_says_that_they_changed() {
        let mut session = EditorSession::fresh();
        let mut seen = vec![session.printed_proportions_just_changed()];
        session.seed_printed_proportions(Some(lw(1.0)));
        seen.push(session.printed_proportions_just_changed());
        girdle(&mut session, 5.0);
        seen.push(session.printed_proportions_just_changed());
        set(&mut session, 1.1);
        seen.push(session.printed_proportions_just_changed());
        session.undo().expect("undo").expect("a step");
        seen.push(session.printed_proportions_just_changed());
        session.redo().expect("redo").expect("a step");
        seen.push(session.printed_proportions_just_changed());
        girdle(&mut session, 6.0);
        seen.push(session.printed_proportions_just_changed());
        session.undo().expect("undo").expect("a step");
        seen.push(session.printed_proportions_just_changed());
        assert_eq!(seen, [false, false, false, true, true, true, false, false]);

        set(&mut session, 1.2);
        assert!(session.apply(Edit::RemoveTier { index: 0 }).is_err());
        assert!(session.printed_proportions_just_changed());
    }
}
