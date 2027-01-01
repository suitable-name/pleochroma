//! Reading the undo history as a list and moving through it by position.
//!
//! The History panel shows every step the session has taken (the done ones and the undone
//! ones), lets the cutter jump to any of them, and draws a small picture of the design at
//! each. This module is the plain-data half of that:
//!
//! - [`EditorSession::history_entries`], [`EditorSession::history_entries_ref`] and
//!   [`EditorSession::history_revisions`] read the list;
//! - [`EditorSession::undo_hint`] and [`EditorSession::redo_hint`] name the step the next
//!   undo takes back or the next redo brings back, in the same forward words the list shows;
//! - [`EditorSession::jump_to`] moves the design to a position in one call. It is only
//!   walking along the history (the same undos and redos), so it is not itself a step: the
//!   steps it walks over stay where they are and a jump back is another jump. Making an
//!   edit after a jump back drops the undone steps, exactly as after an ordinary undo;
//! - [`EditorSession::design_at`], [`EditorSession::designs_along`] and [`HistorySnapshot`]
//!   work out a copy of the design at another position without touching the session, so a
//!   worker thread can draw it;
//! - [`EditorSession::history_identities`], [`EditorSession::history_identity_at`] and
//!   [`EditorSession::history_position_of`] turn between positions and the stable
//!   [`HistoryDesignId`] of the design at each position, and [`HistorySnapshot`] answers
//!   the same for the history it was taken with.
//!
//! # Shared steps
//!
//! The session and every [`HistorySnapshot`] share one list of immutable step records (the
//! words, the revision and the replay edits of each step). Taking a snapshot shares that
//! list instead of copying the history, its words or its edits. The first change after a
//! snapshot takes a new list of the same shared records for the session alone, so the
//! snapshot keeps answering for the moment it was taken. A merge into the newest step (a
//! coalesced nudge or drag) builds one new record for that step and leaves every earlier
//! record shared.
//!
//! # Generation
//!
//! A jump that moves at least one step advances generation once and expires the
//! previous notice, even if a later step fails. The final history revision
//! determines whether the design is saved. Selections follow tiers from the
//! starting position to the last position reached, including tiers temporarily
//! absent at intermediate steps.

use super::{EditChange, EditorSession, TierIndexMap, TierRows, saved::Point};
use pleochroma_cut_core::{Design, EditError, HistoryEntry, JumpError};
use std::{fmt, sync::Arc};

mod identity;
mod steps;
pub use identity::HistoryDesignId;
pub(super) use identity::design_now;
pub use steps::SharedSteps;
#[cfg(test)]
mod identity_tests;
#[cfg(test)]
mod label_tests;
#[cfg(test)]
mod sharing_tests;

/// What [`EditorSession::jump_to`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JumpOutcome {
    /// What changed, for refreshing the display; `None` when the design already stood at
    /// the position and nothing moved.
    pub change: Option<EditChange>,
    /// The step the design stands at now.
    pub position: usize,
    /// Whether every step the jump walked (either direction) was finish-only
    /// ([`pleochroma_cut_core::Edit::keeps_masts`]), so a solve that was current before the
    /// jump is still the design's solve. `true` when nothing moved. A failed replay carries
    /// no such flag: treat it as stale.
    pub finish_only: bool,
    /// Whether every step the jump walked changes neither geometry nor look
    /// ([`pleochroma_cut_core::Edit::changes_no_look`]). `true` when nothing moved.
    pub no_look: bool,
}

/// Why [`EditorSession::jump_to`] did not reach the position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpFailure {
    /// The reason. For [`JumpError::Replay`], `at` is the step the design stands at now.
    pub error: JumpError,
    /// What changed before the failure, if some steps were walked: the display must be
    /// refreshed for it. `None` when nothing moved.
    pub change: Option<EditChange>,
}

impl fmt::Display for JumpFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.error, f)
    }
}

impl std::error::Error for JumpFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// A detached copy of a design and its history, from which the design at any step can be
/// worked out on another thread while the session goes on being edited.
///
/// The snapshot shares the session's immutable step records: taking it copies the design
/// and shares the history's words, revisions and edits, never copying them. The design is
/// its own copy, standing at [`Self::position`]. It keeps the document's identity and the
/// history's base at the moment it was taken, so its position identities stay the ones of
/// the history it holds after the session moves on.
#[derive(Debug, Clone)]
pub struct HistorySnapshot {
    design: Design,
    steps: Arc<SharedSteps>,
    position: usize,
    document: Arc<()>,
    base: Point,
}

impl HistorySnapshot {
    /// The steps the snapshot's history holds, oldest first -- see
    /// [`pleochroma_cut_core::History::entries`].
    #[must_use]
    pub fn entries(&self) -> Vec<HistoryEntry> {
        self.steps.entries()
    }

    /// [`Self::entries`] with each step's words borrowed from the shared record, so no
    /// label is copied out.
    #[must_use]
    pub fn entries_ref(&self) -> Vec<HistoryEntryRef<'_>> {
        self.steps.entry_refs()
    }

    /// The revision of every step, oldest first, without copying any words.
    #[must_use]
    pub fn revisions(&self) -> Vec<u64> {
        self.steps.revisions()
    }

    /// The step the snapshot's design stands at.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.position
    }

    /// A copy of the design at `position` -- see [`EditorSession::design_at`].
    ///
    /// # Errors
    ///
    /// [`JumpError::OutOfRange`] when `position` is past the last step;
    /// [`JumpError::Replay`] when a step cannot be replayed.
    pub fn design_at(&self, position: usize) -> Result<Design, JumpError> {
        let mut designs = self.designs_along(&[position])?;
        Ok(designs.remove(0))
    }

    /// A copy of the design at each position in `positions`, replayed from the snapshot's
    /// design without changing it -- see [`EditorSession::designs_along`].
    ///
    /// # Errors
    ///
    /// [`JumpError::OutOfRange`] when a position is past the last step;
    /// [`JumpError::Replay`] when a step between the snapshot's design and a requested
    /// position cannot be replayed.
    pub fn designs_along(&self, positions: &[usize]) -> Result<Vec<Design>, JumpError> {
        steps::designs_along(&self.design, &self.steps, positions)
    }
}

/// One step of the history as a borrowed view: its words are not copied out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryEntryRef<'a> {
    /// What the step did, worded forwards -- see [`HistoryEntry::label`].
    pub label: &'a str,
    /// See [`HistoryEntry::position`].
    pub position: usize,
    /// See [`HistoryEntry::revision`].
    pub revision: u64,
    /// See [`HistoryEntry::undone`].
    pub undone: bool,
}

/// What [`EditorSession::coalescing_probe`] read from the description log before a coalescing
/// call: the log's length and the address of its first entry's text.
#[derive(Clone, Copy)]
pub struct CoalescingProbe {
    len: usize,
    first: Option<*const u8>,
}

impl EditorSession {
    /// Every step of the history, oldest first, the undone ones last -- see
    /// [`pleochroma_cut_core::History::entries`]. Entry `i` is at position `i + 1`.
    #[must_use]
    pub fn history_entries(&self) -> Vec<HistoryEntry> {
        self.steps.entries()
    }

    /// [`Self::history_entries`] with each step's words borrowed from the shared record, so
    /// no label is copied out.
    #[must_use]
    pub fn history_entries_ref(&self) -> Vec<HistoryEntryRef<'_>> {
        self.steps.entry_refs()
    }

    /// The revision of every step, oldest first, without copying any words.
    #[must_use]
    pub fn history_revisions(&self) -> Vec<u64> {
        self.steps.revisions()
    }

    /// The words for the Undo hint: the step the next undo takes back, worded as the
    /// History list words it -- what the step did. An ordinary edit's sentence comes from
    /// [`pleochroma_cut_core::Edit::describe`]; a step given its own words (for instance
    /// opening a saved variant through [`Self::try_apply_mapped`]) keeps them. Empty when
    /// there is nothing to undo.
    #[must_use]
    pub fn undo_hint(&self) -> String {
        self.steps
            .done
            .last()
            .map_or_else(String::new, |step| step.label.to_string())
    }

    /// [`Self::undo_hint`] for the step the next redo brings back. Empty when there is
    /// nothing to redo.
    #[must_use]
    pub fn redo_hint(&self) -> String {
        self.steps
            .undone
            .last()
            .map_or_else(String::new, |step| step.label.to_string())
    }

    /// The current position, from the oldest reachable design (0) to the last step.
    /// Eviction shifts these positions: for work keyed to a design rather than a position
    /// number use [`Self::history_identity_at`] and [`Self::history_position_of`], and
    /// [`Self::save_point`] to identify a save.
    #[must_use]
    pub const fn history_position(&self) -> usize {
        self.history.len_undo()
    }

    /// A copy of the design at `position` (0 is the oldest reachable design),
    /// worked out by replaying the steps between here and there on the copy. The session is
    /// not touched: this is what a "save this step as a variant" or a thumbnail uses.
    ///
    /// # Errors
    ///
    /// [`JumpError::OutOfRange`] when `position` is past the last step;
    /// [`JumpError::Replay`] when a step cannot be replayed.
    pub fn design_at(&self, position: usize) -> Result<Design, JumpError> {
        self.history.design_at(&self.design, position)
    }

    /// A copy of the design at each position in `positions`, replayed from the design now.
    /// The session is not touched.
    ///
    /// The walk replays each step between the current position and the furthest requested
    /// position once: backwards through the done steps down to the lowest requested position
    /// at or below the current one, and forwards through the undone (redo) steps up to the
    /// highest requested position above it. A design is kept at every requested position the
    /// walk passes. The results come in the order `positions` gives them.
    ///
    /// # Errors
    ///
    /// [`JumpError::OutOfRange`] when a position is past the last step;
    /// [`JumpError::Replay`] when a step on the way cannot be replayed.
    pub fn designs_along(&self, positions: &[usize]) -> Result<Vec<Design>, JumpError> {
        steps::designs_along(&self.design, &self.steps, positions)
    }

    /// A detached copy of the design and its history -- see [`HistorySnapshot`]. The
    /// snapshot shares the immutable step records with this session; only the design is
    /// copied.
    #[must_use]
    pub fn history_snapshot(&self) -> HistorySnapshot {
        HistorySnapshot {
            design: self.design.clone(),
            steps: Arc::clone(&self.steps),
            position: self.history_position(),
            document: Arc::clone(self.saved.document()),
            base: self.saved.base(),
        }
    }

    /// Records a newly pushed step after `History::apply`, `apply_labeled` or a coalescing
    /// push accepted its edit: the edit's forward words, its revision and its inverse.
    pub(crate) fn record_pushed_step(&mut self, label: String) {
        let history = &self.history;
        Arc::make_mut(&mut self.steps).push_step(label, history);
    }

    /// What a coalescing call can show about the description log before it runs: the log's
    /// length and the address of its first entry's text. [`Self::record_coalesced_step`]
    /// compares them after the call to tell a pushed step from a merge into the newest step.
    pub(crate) fn coalescing_probe(&self) -> CoalescingProbe {
        let log = self.history.description_log();
        CoalescingProbe {
            len: log.len(),
            first: log.first().map(|text| text.as_ptr()),
        }
    }

    /// Records the step a coalescing call pushed or merged into, after `History` accepted its
    /// edit. A push appends to the description log (shifting its oldest entry out once the
    /// log is full); a merge only rewrites the log's last entry. At the cap a push therefore
    /// moves another entry's text into first place, while a merge leaves the first entry's
    /// text where it was.
    pub(crate) fn record_coalesced_step(&mut self, label: String, probe: CoalescingProbe) {
        let pushed = {
            let log = self.history.description_log();
            let first_moved = match (probe.first, log.first()) {
                (Some(before), Some(after)) => !std::ptr::eq(before, after.as_ptr()),
                (None, None) => false,
                _ => true,
            };
            log.len() > probe.len || (probe.len > 1 && first_moved)
        };
        let history = &self.history;
        let record = Arc::make_mut(&mut self.steps);
        if pushed {
            record.push_step(label, history);
        } else {
            record.merge_step(label);
        }
    }

    /// [`pleochroma_cut_core::History::undo`], moving the shared step record with it.
    pub(crate) fn undo_recorded(&mut self) -> Result<bool, EditError> {
        let moved = self.history.undo(&mut self.design)?;
        if moved {
            let history = &self.history;
            Arc::make_mut(&mut self.steps).moved_undo(history);
        }
        Ok(moved)
    }

    /// [`pleochroma_cut_core::History::redo`], moving the shared step record with it.
    pub(crate) fn redo_recorded(&mut self) -> Result<bool, EditError> {
        let moved = self.history.redo(&mut self.design)?;
        if moved {
            let history = &self.history;
            Arc::make_mut(&mut self.steps).moved_redo(history);
        }
        Ok(moved)
    }

    /// Moves the design to `position` -- as many undos or redos as it takes -- and bumps the
    /// generation once if anything moved. See this module's documentation: a jump is not
    /// itself a step, so you can jump back.
    ///
    /// # Errors
    ///
    /// [`JumpFailure`] with [`JumpError::OutOfRange`] before anything moves when `position`
    /// is past the last step. With [`JumpError::Replay`] when a step cannot be replayed: the
    /// design is left at the last step that worked, the failure's `change` says what moved
    /// before it, and the history agrees with the design.
    pub fn jump_to(&mut self, position: usize) -> Result<JumpOutcome, JumpFailure> {
        self.jump_to_mapped(position).0
    }

    /// [`Self::jump_to`], also returning how the steps it replayed renumbered the tier
    /// rows from the initial position to the last successful step, for a caller
    /// that keeps a row selection of its own and must make it follow
    /// its tier the way [`Self::multi_selected`] does. See [`TierIndexMap::map_table_row`]
    /// and, for the counts it needs, [`JumpOutcome::change`].
    pub fn jump_to_mapped(
        &mut self,
        position: usize,
    ) -> (Result<JumpOutcome, JumpFailure>, TierIndexMap) {
        let steps = self.history.len_total();
        if position > steps {
            let failure = JumpFailure {
                error: JumpError::OutOfRange { position, steps },
                change: None,
            };
            return (Err(failure), TierIndexMap::default());
        }
        let start = self.history_position();
        let before = (start != position).then(|| TierRows::capture(&self.design, None));
        let mut finish_only = true;
        let mut no_look = true;
        let failure = loop {
            let current = self.history.len_undo();
            if current == position {
                break None;
            }
            let forward = position > current;
            // The edit the step replays is the one `keeps_masts` classifies, as for a single
            // undo or redo.
            let next = if forward {
                self.history.peek_redo()
            } else {
                self.history.peek_undo()
            };
            finish_only &= next.is_some_and(pleochroma_cut_core::Edit::keeps_masts);
            no_look &= next.is_some_and(pleochroma_cut_core::Edit::changes_no_look);
            let step = if forward {
                self.redo_recorded()
            } else {
                self.undo_recorded()
            };
            match step {
                Ok(true) => {}
                // Nothing left to replay in that direction, which the range check above
                // rules out; stop rather than loop.
                Ok(false) => break None,
                Err(error) => break Some(error),
            }
        };
        let (change, map) = match before {
            Some(rows) if self.history_position() != start => {
                let (change, map) = self.record_replay(&rows);
                (Some(change), map)
            }
            _ => (None, TierIndexMap::default()),
        };
        let result = match failure {
            None => Ok(JumpOutcome {
                change,
                position: self.history.len_undo(),
                finish_only,
                no_look,
            }),
            Some(error) => Err(JumpFailure {
                error: JumpError::Replay {
                    at: self.history.len_undo(),
                    error,
                },
                change,
            }),
        };
        (result, map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        session::tests::saved::seed_pending_notice, test_support::tier_with_indices as tier,
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::Edit;
    use std::time::Duration;

    /// A session with three tiers added (steps 1 to 3) and the design after each step
    /// (`snapshots[0]` is the design before any).
    fn three_adds() -> (EditorSession, Vec<Design>) {
        let mut session = EditorSession::fresh();
        let mut snapshots = vec![session.design.clone()];
        for (index, (name, angle)) in [("P1", -40.0), ("P2", -35.0), ("C1", 30.0)]
            .into_iter()
            .enumerate()
        {
            session
                .apply(Edit::AddTier {
                    index,
                    tier: tier(name, angle, &[], MeetConstraint::ScaleReference(0.5)),
                })
                .expect("add must apply");
            snapshots.push(session.design.clone());
        }
        (session, snapshots)
    }

    #[test]
    fn jump_to_reaches_every_step_and_bumps_the_generation_once() {
        let (mut session, snapshots) = three_adds();
        for target in [0, 2, 3, 3, 1, 3, 0] {
            let before = session.current_generation();
            let moved = session.history_position() != target;
            let outcome = session.jump_to(target).expect("jump must succeed");
            assert_eq!(outcome.position, target);
            assert_eq!(session.history_position(), target);
            assert_eq!(session.design, snapshots[target], "the design at {target}");
            assert_eq!(
                session.current_generation(),
                before + u64::from(moved),
                "one bump per jump that moved, however many steps it walked"
            );
            assert_eq!(outcome.change.is_some(), moved);
            if let Some(change) = outcome.change {
                assert_eq!(change.generation, session.current_generation());
                assert_eq!(change.tier_count_after, snapshots[target].tiers.len());
                assert!(change.tier_count_changed());
            }
        }
        assert_eq!(
            session.history_entries().len(),
            3,
            "a jump never loses a step"
        );
    }

    /// Steps 1 to 3: add a tier (geometry), then two finish-only edits.
    fn add_then_two_finishes() -> EditorSession {
        let mut session = EditorSession::fresh();
        session
            .apply(Edit::AddTier {
                index: 0,
                tier: tier("P1", -40.0, &[], MeetConstraint::ScaleReference(0.5)),
            })
            .unwrap();
        session
            .apply(Edit::SetTierNote {
                index: 0,
                note: Some("a".to_string()),
            })
            .unwrap();
        session
            .apply(Edit::SetTierNote {
                index: 0,
                note: Some("b".to_string()),
            })
            .unwrap();
        session
    }

    #[test]
    fn a_jump_over_finish_steps_only_reports_finish_only_both_ways() {
        let mut session = add_then_two_finishes();
        let back = session.jump_to(1).unwrap();
        assert!(back.finish_only, "backward over two finish steps");
        let forward = session.jump_to(3).unwrap();
        assert!(forward.finish_only, "forward over two finish steps");
    }

    #[test]
    fn a_jump_over_a_geometry_step_is_not_finish_only() {
        let mut session = add_then_two_finishes();
        assert!(
            !session.jump_to(0).unwrap().finish_only,
            "back over the add"
        );
        assert!(
            !session.jump_to(2).unwrap().finish_only,
            "forward over the add"
        );
        let (mut session, _) = three_adds();
        assert!(!session.jump_to(1).unwrap().finish_only);
    }

    #[test]
    fn a_jump_reports_whether_it_crossed_a_look() {
        let mut session = add_then_two_finishes();
        for value in [1.1, 1.2] {
            session
                .set_printed_proportions(Some(
                    pleochroma::geometry::stone_metrics::ExternalProportions {
                        lw: Some(value),
                        ..Default::default()
                    },
                ))
                .expect("the step applies")
                .expect("the figures differ");
        }
        let seen: Vec<_> = [3, 5, 2, 2, 0]
            .into_iter()
            .map(|position| {
                let outcome = session.jump_to(position).expect("jumps");
                (outcome.no_look, outcome.finish_only)
            })
            .collect();
        assert_eq!(
            seen,
            [
                (true, true),
                (true, true),
                (false, true),
                (true, true),
                (false, false),
            ]
        );
    }

    #[test]
    fn a_jump_that_moves_nothing_is_finish_only() {
        let mut session = add_then_two_finishes();
        let outcome = session.jump_to(3).unwrap();
        assert_eq!(outcome.change, None);
        assert!(outcome.finish_only);
    }

    #[test]
    fn a_jump_is_not_a_step_so_it_can_be_jumped_back() {
        let (mut session, snapshots) = three_adds();
        session.jump_to(1).unwrap();
        assert!(session.history.can_redo());
        assert_eq!(session.history.len_redo(), 2);
        session.jump_to(3).unwrap();
        assert_eq!(session.design, snapshots[3]);
    }

    #[test]
    fn jumping_to_where_the_design_stands_changes_nothing() {
        let (mut session, _) = three_adds();
        let generation = session.current_generation();
        let outcome = session.jump_to(3).unwrap();
        assert_eq!(outcome.change, None);
        assert_eq!(outcome.position, 3);
        assert_eq!(session.current_generation(), generation);
    }

    #[test]
    fn jumping_past_the_last_step_is_refused_and_changes_nothing() {
        let (mut session, snapshots) = three_adds();
        let generation = session.current_generation();
        let failure = session.jump_to(4).unwrap_err();
        assert_eq!(
            failure.error,
            JumpError::OutOfRange {
                position: 4,
                steps: 3
            }
        );
        assert_eq!(failure.change, None);
        assert_eq!(session.design, snapshots[3]);
        assert_eq!(session.current_generation(), generation);
        assert!(failure.to_string().contains("no step 4"), "{failure}");
    }

    #[test]
    fn a_failed_replay_leaves_the_design_at_the_last_good_step() {
        let (mut session, _) = three_adds();
        // Behind the history's back the design loses its newest tier, so undoing step 3
        // (which removes tier 2) cannot work.
        session.design.tiers.truncate(2);
        session.mark_saved();
        seed_pending_notice(&mut session);
        let generation = session.current_generation();
        let failure = session.jump_to(0).unwrap_err();
        assert!(matches!(failure.error, JumpError::Replay { at: 3, .. }));
        assert_eq!(failure.change, None, "nothing moved before the failure");
        assert_eq!(session.history_position(), 3);
        assert_eq!(session.current_generation(), generation);
        assert!(!session.is_dirty());
        assert!(session.take_relation_notice().is_some());
    }

    #[test]
    fn a_jump_that_fails_after_walking_steps_reports_the_change_once() {
        let mut session = EditorSession::fresh();
        for (index, (name, angle)) in [("P1", -40.0), ("P2", -35.0)].into_iter().enumerate() {
            session
                .apply(Edit::AddTier {
                    index,
                    tier: tier(name, angle, &[], MeetConstraint::ScaleReference(0.5)),
                })
                .unwrap();
        }
        // Simulate an imported history missing tier 1. Its add cannot be undone,
        // but the newer angle change still replays back to this saved design.
        session.design.tiers.truncate(1);
        session.design.tier_ids.truncate(1);
        let saved = session.design.clone();
        session.mark_saved();
        session
            .apply(Edit::ModifyTier {
                index: 0,
                tier: tier("P1", -41.0, &[], MeetConstraint::ScaleReference(0.5)),
            })
            .unwrap();
        assert!(session.is_dirty());
        seed_pending_notice(&mut session);
        let generation = session.current_generation();
        let failure = session.jump_to(0).unwrap_err();
        assert!(matches!(failure.error, JumpError::Replay { at: 2, .. }));
        let change = failure.change.expect("one step was walked");
        assert_eq!(change.generation, generation + 1);
        assert_eq!(session.current_generation(), generation + 1);
        assert_eq!(session.history_position(), 2);
        assert!((session.design.tiers[0].angle_deg + 40.0).abs() < 1e-9);
        assert_eq!(session.design, saved);
        assert!(!session.is_dirty());
        assert!(session.take_relation_notice().is_none());
    }

    #[test]
    fn the_selection_follows_its_tiers_across_a_jump() {
        let (mut session, _) = three_adds();
        // P2 (row 1) is selected; removing P1 above it shifts it to row 0.
        session.multi_selected = std::iter::once(1).collect();
        session.apply(Edit::RemoveTier { index: 0 }).unwrap();
        assert_eq!(session.multi_selected, std::iter::once(0).collect());
        // Jumping back over the removal puts P1 back above it, so P2 is row 1 again.
        session.jump_to(3).unwrap();
        assert_eq!(session.multi_selected, std::iter::once(1).collect());
        // Jumping all the way back removes P2 and the selection goes with it.
        session.jump_to(0).unwrap();
        assert_eq!(session.multi_selected, std::collections::BTreeSet::new());
    }

    #[test]
    fn design_at_equals_the_design_real_undos_reach_and_touches_nothing() {
        let (mut session, snapshots) = three_adds();
        session.undo().unwrap();
        let generation = session.current_generation();
        let history = session.history.clone();
        let design = session.design.clone();
        for (position, snapshot) in snapshots.iter().enumerate() {
            assert_eq!(&session.design_at(position).unwrap(), snapshot);
        }
        assert_eq!(session.design, design);
        assert_eq!(session.history, history);
        assert_eq!(session.current_generation(), generation);
        assert_eq!(
            session.design_at(9),
            Err(JumpError::OutOfRange {
                position: 9,
                steps: 3
            })
        );
    }

    #[test]
    fn a_snapshot_keeps_answering_for_the_moment_it_was_taken() {
        let (mut session, snapshots) = three_adds();
        let snapshot = session.history_snapshot();
        session.jump_to(0).unwrap();
        session
            .apply(Edit::AddTier {
                index: 0,
                tier: tier("X", -20.0, &[], MeetConstraint::ScaleReference(0.5)),
            })
            .unwrap();
        assert_eq!(snapshot.position(), 3);
        assert_eq!(snapshot.entries().len(), 3);
        for (position, expected) in snapshots.iter().enumerate() {
            assert_eq!(&snapshot.design_at(position).unwrap(), expected);
        }
    }

    #[test]
    fn merged_nudges_are_one_entry_with_a_new_revision_each_time() {
        let mut session = EditorSession::fresh();
        session
            .apply(Edit::AddTier {
                index: 0,
                tier: tier("P1", -40.0, &[], MeetConstraint::ScaleReference(0.5)),
            })
            .unwrap();
        let mut seen = Vec::new();
        for step in 0..3 {
            session
                .nudge_angles(&[0], -0.25, Duration::from_millis(100 * step))
                .unwrap();
            seen.push(session.history_entries().last().unwrap().revision);
        }
        assert_eq!(
            session.history_entries().len(),
            2,
            "the add and one nudge run"
        );
        assert!(seen[0] != seen[1] && seen[1] != seen[2], "{seen:?}");
        assert_ne!(session.history_entries()[1].label, "");
    }
}
