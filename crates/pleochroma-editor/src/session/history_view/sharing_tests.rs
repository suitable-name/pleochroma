//! Shared history records and one-pass replay: snapshots share the immutable step records
//! with the live history view, an edit or a coalesced change while a snapshot is held keeps
//! earlier steps shared, and the walk replays each step once.

use super::{steps, *};
use crate::test_support::tier_with_indices as tier;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Edit};
use std::{sync::Arc, time::Duration};

fn flat(name: &str, angle_deg: f64) -> ConstraintTier {
    tier(name, angle_deg, &[], MeetConstraint::ScaleReference(0.5))
}

fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

fn add_flat(index: usize, name: &str, angle: f64) -> Edit {
    Edit::AddTier {
        index,
        tier: flat(name, angle),
    }
}

/// A session with three tiers added (steps 1 to 3) and the design after each step
/// (`designs[0]` is the design before any).
fn three_adds() -> (EditorSession, Vec<Design>) {
    let mut session = EditorSession::fresh();
    let mut designs = vec![session.design.clone()];
    for (index, (name, angle)) in [("P1", -40.0), ("P2", -35.0), ("C1", 30.0)]
        .into_iter()
        .enumerate()
    {
        session.apply(add_flat(index, name, angle)).unwrap();
        designs.push(session.design.clone());
    }
    (session, designs)
}

/// The shared records list the same steps, words, revisions and undone flags as the
/// dependency's history, in both the owned and the borrowed view.
fn assert_mirror_matches_history(session: &EditorSession) {
    let expected = session.history().entries();
    assert_eq!(session.history_entries(), expected);
    let borrowed = session.history_entries_ref();
    assert_eq!(borrowed.len(), expected.len());
    for (seen, oracle) in borrowed.iter().zip(&expected) {
        assert_eq!(seen.label, oracle.label);
        assert_eq!(seen.position, oracle.position);
        assert_eq!(seen.revision, oracle.revision);
        assert_eq!(seen.undone, oracle.undone);
    }
    let revisions: Vec<u64> = expected.iter().map(|entry| entry.revision).collect();
    assert_eq!(session.history_revisions(), revisions);
}

/// Alternates the first tier's angle between -40 and -41 degrees as one independent step.
fn push_step(session: &mut EditorSession) {
    let old = session.design.tiers[0].angle_deg;
    let new = if old < -40.0 { -40.0 } else { -41.0 };
    session
        .apply(Edit::RetargetAngles {
            changes: vec![(0, old, new)],
        })
        .unwrap();
}

/// The number of steps the bounded history holds before it evicts.
fn capacity_of_history() -> usize {
    let mut session = EditorSession::fresh();
    session.apply(add_flat(0, "P1", -40.0)).unwrap();
    for depth in 1..10_000 {
        push_step(&mut session);
        if session.history_position() == depth {
            return depth;
        }
    }
    panic!("the bounded history never evicted an independent step");
}

/// A session with P1 added and one nudge run started, with the design after the add and
/// after the first nudge.
fn nudging() -> (EditorSession, Design, Design) {
    let mut session = EditorSession::fresh();
    session.apply(add_flat(0, "P1", -40.0)).unwrap();
    let after_add = session.design.clone();
    session.nudge_angles(&[0], -0.5, ms(0)).unwrap().unwrap();
    let after_first = session.design.clone();
    (session, after_add, after_first)
}

#[test]
fn a_snapshot_shares_the_steps_with_the_history() {
    let (mut session, designs) = three_adds();
    assert_mirror_matches_history(&session);
    let snapshot = session.history_snapshot();
    let snapshot_entries = snapshot.entries();
    assert_eq!(snapshot.position(), 3);
    assert_eq!(snapshot_entries, session.history_entries());
    assert_eq!(snapshot.revisions(), session.history_revisions());
    assert_eq!(snapshot.entries_ref().len(), 3);
    for index in 0..3 {
        assert!(
            Arc::ptr_eq(&session.steps.done[index], &snapshot.steps.done[index]),
            "step {} is the shared record of the snapshot",
            index + 1
        );
    }

    // An edit while the snapshot is held leaves earlier steps shared.
    steps::reset_counters();
    session.apply(add_flat(3, "C2", 34.0)).unwrap();
    assert_mirror_matches_history(&session);
    let (records, list_copies, _) = steps::counters();
    assert_eq!(
        records, 1,
        "one record for the new step, none for older steps"
    );
    assert_eq!(list_copies, 1, "the live view takes its own pointer list");
    for index in 0..3 {
        assert!(
            Arc::ptr_eq(&session.steps.done[index], &snapshot.steps.done[index]),
            "earlier step {} stays shared after the edit",
            index + 1
        );
    }
    assert_eq!(session.steps.done.len(), 4);
    assert_eq!(snapshot.position(), 3, "the snapshot keeps its position");
    assert_eq!(snapshot.entries(), snapshot_entries);
    for (position, expected) in designs.iter().enumerate() {
        assert_eq!(&snapshot.design_at(position).unwrap(), expected);
    }

    // A coalesced change while the snapshot is held rewrites only the newest step's record.
    let (mut live, after_add, after_first) = nudging();
    assert_mirror_matches_history(&live);
    let held = live.history_snapshot();
    let held_entries = held.entries();
    let first_step = Arc::clone(&live.steps.done[0]);
    let held_top = Arc::clone(&live.steps.done[1]);
    steps::reset_counters();
    live.nudge_angles(&[0], -0.5, ms(100)).unwrap().unwrap();
    assert_mirror_matches_history(&live);
    let (records, list_copies, _) = steps::counters();
    assert_eq!(records, 1, "only the merged step gets a new record");
    assert_eq!(list_copies, 1, "the live view takes its own pointer list");
    assert!(Arc::ptr_eq(&live.steps.done[0], &first_step));
    assert!(Arc::ptr_eq(&live.steps.done[0], &held.steps.done[0]));
    assert!(
        !Arc::ptr_eq(&live.steps.done[1], &held_top),
        "the merged step is a new record"
    );
    assert_eq!(live.steps.done.len(), 2, "the merge added no step");
    assert_eq!(held.entries(), held_entries, "the snapshot keeps its words");
    assert_eq!(held.position(), 2);
    let now = live.history_entries();
    assert_ne!(now[1].label, held_entries[1].label);
    assert_ne!(now[1].revision, held_entries[1].revision);
    assert_eq!(held.design_at(1).unwrap(), after_add);
    assert_eq!(held.design_at(2).unwrap(), after_first);
}

#[test]
fn a_branch_drops_undone_steps_without_touching_the_snapshots_steps() {
    let (mut branch, branch_designs) = three_adds();
    let original = branch.history_snapshot();
    let original_entries = original.entries();
    branch.undo().unwrap().unwrap();
    branch.undo().unwrap().unwrap();
    assert_mirror_matches_history(&branch);
    let undone = branch.history_snapshot();
    assert_eq!(undone.position(), 1);
    let undone_entries = undone.entries();
    let words: Vec<(String, usize, u64)> = undone_entries
        .iter()
        .map(|entry| (entry.label.clone(), entry.position, entry.revision))
        .collect();
    let original_words: Vec<(String, usize, u64)> = original_entries
        .iter()
        .map(|entry| (entry.label.clone(), entry.position, entry.revision))
        .collect();
    assert_eq!(words, original_words, "the same steps in the same order");
    assert!(
        !undone_entries[0].undone && undone_entries[1].undone && undone_entries[2].undone,
        "the two steps undone after the snapshot are marked undone"
    );
    assert!(original_entries.iter().all(|entry| !entry.undone));
    assert_eq!(
        undone.designs_along(&[1, 2, 3]).unwrap(),
        branch_designs[1..].to_vec()
    );
    branch.apply(add_flat(1, "P2x", -36.0)).unwrap();
    assert_mirror_matches_history(&branch);
    let entries = branch.history_entries();
    assert_eq!(entries.len(), 2, "the undone steps are gone");
    assert!(entries.iter().all(|entry| !entry.undone));
    assert_eq!(branch.redo_hint(), "");
    assert!(Arc::ptr_eq(&branch.steps.done[0], &original.steps.done[0]));
    assert_eq!(original.entries(), original_entries);
    assert_eq!(branch.design_at(2).unwrap(), branch.design);
}

#[test]
fn a_full_history_evicts_its_oldest_step_and_keeps_retained_records_shared() {
    let capacity = capacity_of_history();
    let mut full = EditorSession::fresh();
    full.apply(add_flat(0, "P1", -40.0)).unwrap();
    while full.history_position() < capacity {
        push_step(&mut full);
    }
    assert_mirror_matches_history(&full);
    let filled = full.history_snapshot();
    let filled_entries = filled.entries();
    assert_eq!(filled_entries.len(), capacity);
    steps::reset_counters();
    push_step(&mut full);
    assert_mirror_matches_history(&full);
    let (records, list_copies, _) = steps::counters();
    assert_eq!(records, 1);
    assert_eq!(list_copies, 1);
    assert_eq!(full.history_position(), capacity);
    for index in 0..capacity - 1 {
        assert!(
            Arc::ptr_eq(&full.steps.done[index], &filled.steps.done[index + 1]),
            "retained step {} stays shared",
            index + 1
        );
    }
    assert_eq!(
        filled.entries(),
        filled_entries,
        "the snapshot keeps the evicted step"
    );
    assert_ne!(
        full.history_entries()[0].revision,
        filled_entries[0].revision
    );

    // A coalesced run at capacity: the first nudge pushes and evicts one more step, and
    // the next nudges merge into that newest record alone.
    full.nudge_angles(&[0], -0.1, ms(0)).unwrap().unwrap();
    assert_mirror_matches_history(&full);
    let top = Arc::clone(&full.steps.done[capacity - 1]);
    let second = Arc::clone(&full.steps.done[capacity - 2]);
    steps::reset_counters();
    full.nudge_angles(&[0], -0.1, ms(100)).unwrap().unwrap();
    assert_mirror_matches_history(&full);
    let (records, list_copies, _) = steps::counters();
    assert_eq!(records, 1, "the merge builds one new record");
    assert_eq!(list_copies, 0, "the live list is already its own");
    assert_eq!(full.history_position(), capacity, "the merge adds no step");
    assert!(Arc::ptr_eq(&full.steps.done[capacity - 2], &second));
    assert!(!Arc::ptr_eq(&full.steps.done[capacity - 1], &top));

    steps::reset_counters();
    let picked = full.designs_along(&[0, capacity / 2, capacity]).unwrap();
    assert_eq!(steps::counters().2, capacity, "each step replayed once");
    for (position, design) in [0, capacity / 2, capacity].into_iter().zip(picked) {
        assert_eq!(design, full.design_at(position).unwrap());
    }
    assert_eq!(filled.design_at(capacity).unwrap(), filled.design);
}

#[test]
fn a_failed_replay_is_reported_like_design_at_and_changes_nothing() {
    let (mut failing, snapshots) = three_adds();
    let before_truncation = failing.design.clone();
    let held = failing.history_snapshot();
    failing.design.tiers.truncate(2);
    let generation = failing.current_generation();
    let history_before = failing.history.clone();
    let error = failing.designs_along(&[0]).unwrap_err();
    assert_eq!(error, failing.design_at(0).unwrap_err());
    assert!(
        matches!(error, JumpError::Replay { at: 3, .. }),
        "{error:?}"
    );
    assert_eq!(
        failing.designs_along(&[3]).unwrap(),
        vec![failing.design.clone()]
    );
    assert_eq!(failing.design.tiers.len(), 2);
    assert_eq!(failing.history, history_before);
    assert_eq!(failing.current_generation(), generation);
    assert_eq!(failing.history_position(), 3);
    assert_eq!(held.design, before_truncation);
    for (position, expected) in snapshots.iter().enumerate() {
        assert_eq!(
            &held.design_at(position).unwrap(),
            expected,
            "the held snapshot replays its own design",
        );
    }

    // A forward (redo) failure is reported at the position it starts from too.
    let (mut forward, _) = three_adds();
    forward.undo().unwrap().unwrap();
    forward.design.tiers.truncate(1);
    let error = forward.designs_along(&[3]).unwrap_err();
    assert_eq!(error, forward.design_at(3).unwrap_err());
    assert!(
        matches!(error, JumpError::Replay { at: 2, .. }),
        "{error:?}"
    );
}

#[test]
fn a_preloaded_history_shares_its_steps_and_replays_done_and_redo_positions() {
    let (mut source, source_designs) = three_adds();
    source.undo().unwrap().unwrap();
    let source_entries = source.history_entries();
    let supplied = source.history().clone();
    let mut loaded = EditorSession::with_history(source.design.clone(), supplied.clone());
    assert_mirror_matches_history(&loaded);
    assert_eq!(loaded.history_entries(), source_entries);
    assert_eq!(
        loaded.history(),
        &supplied,
        "the history is kept as supplied"
    );
    assert_eq!(loaded.history_position(), 2);
    assert_eq!(loaded.history().len_redo(), 1);
    let snapshot = loaded.history_snapshot();
    for (position, expected) in source_designs.iter().enumerate() {
        assert_eq!(&loaded.design_at(position).unwrap(), expected);
        assert_eq!(&loaded.designs_along(&[position]).unwrap()[0], expected);
        assert_eq!(&snapshot.design_at(position).unwrap(), expected);
    }
    for (live, held) in loaded.steps.done.iter().zip(&snapshot.steps.done) {
        assert!(Arc::ptr_eq(live, held));
    }
    for (live, held) in loaded.steps.undone.iter().zip(&snapshot.steps.undone) {
        assert!(Arc::ptr_eq(live, held));
    }
    loaded.undo().unwrap().unwrap();
    assert_mirror_matches_history(&loaded);
    assert_eq!(loaded.design, source_designs[1]);
    assert_eq!(loaded.redo_hint(), "Add tier P2");
    loaded.redo().unwrap().unwrap();
    loaded.redo().unwrap().unwrap();
    assert_mirror_matches_history(&loaded);
    assert_eq!(loaded.design, source_designs[3]);
    assert_eq!(loaded.undo_hint(), "Add tier C1");
    assert_eq!(loaded.redo_hint(), "");
    loaded
        .apply(Edit::SetTierNote {
            index: 0,
            note: Some("note".to_string()),
        })
        .unwrap();
    assert_mirror_matches_history(&loaded);
    assert_eq!(loaded.history_entries().len(), 4);
    assert_eq!(loaded.undo_hint(), "Set note for P1");
}

#[test]
fn a_mismatched_supplied_history_lists_its_words_and_reports_replay_failure() {
    let (mut source, _) = three_adds();
    source.undo().unwrap().unwrap();
    let source_entries = source.history_entries();
    let supplied = source.history().clone();
    let fresh = EditorSession::fresh();
    let mismatched = EditorSession::with_history(fresh.design, supplied);
    assert_eq!(mismatched.history_entries(), source_entries);
    assert_eq!(mismatched.undo_hint(), "Add tier P2");
    assert!(matches!(
        mismatched.designs_along(&[0]),
        Err(JumpError::Replay { .. })
    ));
}

/// Five steps: three tiers added, then two notes on the first tier.
fn five_steps() -> EditorSession {
    let (mut session, _) = three_adds();
    for note in ["a", "b"] {
        session
            .apply(Edit::SetTierNote {
                index: 0,
                note: Some(note.to_string()),
            })
            .unwrap();
    }
    session
}

#[test]
fn walking_the_history_visits_every_position_once() {
    let mut session = five_steps();
    assert_eq!(session.history_position(), 5);
    assert_mirror_matches_history(&session);
    let expected: Vec<Design> = (0..=5)
        .map(|position| session.design_at(position).unwrap())
        .collect();
    let design_before = session.design.clone();
    let history_before = session.history.clone();
    let generation = session.current_generation();
    let dirty = session.is_dirty();

    steps::reset_counters();
    let walked = session.designs_along(&[0, 1, 2, 3, 4, 5]).unwrap();
    assert_eq!(walked, expected, "every position matches design_at");
    assert_eq!(
        steps::counters().2,
        5,
        "five steps replayed once each, not 5 + 4 + 3 + 2 + 1"
    );
    assert_eq!(session.design, design_before);
    assert_eq!(session.history, history_before);
    assert_eq!(session.current_generation(), generation);
    assert_eq!(session.is_dirty(), dirty);
    assert_eq!(session.history_position(), 5, "the walk moved nothing");

    // A middle position stops the walk there and keeps the step it passes.
    steps::reset_counters();
    let middle = session.designs_along(&[2, 4]).unwrap();
    assert_eq!(middle, vec![expected[2].clone(), expected[4].clone()]);
    assert_eq!(
        steps::counters().2,
        3,
        "steps 5, 4 and 3 replay once each; step 4 is kept on the way"
    );

    // Undone (redo) positions walk forwards from the current position.
    session.undo().unwrap().unwrap();
    session.undo().unwrap().unwrap();
    assert_eq!(session.history_position(), 3);
    steps::reset_counters();
    let mixed = session.designs_along(&[1, 4, 5]).unwrap();
    let mixed_expected = vec![
        expected[1].clone(),
        expected[4].clone(),
        expected[5].clone(),
    ];
    assert_eq!(mixed, mixed_expected);
    assert_eq!(steps::counters().2, 4, "two steps back and two forwards");
    steps::reset_counters();
    let both_ways = session.designs_along(&[5, 0]).unwrap();
    assert_eq!(
        both_ways,
        vec![expected[5].clone(), expected[0].clone()],
        "results follow the request order"
    );
    assert_eq!(steps::counters().2, 5, "three steps back and two forwards");
    steps::reset_counters();
    let repeated = session.designs_along(&[2, 2]).unwrap();
    assert_eq!(repeated, vec![expected[2].clone(), expected[2].clone()]);
    assert_eq!(steps::counters().2, 1, "one step from position 3 down to 2");
    assert_eq!(session.designs_along(&[]).unwrap(), Vec::<Design>::new());
    assert_eq!(
        session.designs_along(&[1, 9]),
        Err(JumpError::OutOfRange {
            position: 9,
            steps: 5
        })
    );
}

#[test]
fn a_snapshot_walks_its_own_design_the_same_way() {
    let mut session = five_steps();
    let expected: Vec<Design> = (0..=5)
        .map(|position| session.design_at(position).unwrap())
        .collect();
    session.undo().unwrap().unwrap();
    session.undo().unwrap().unwrap();
    let snapshot = session.history_snapshot();
    steps::reset_counters();
    let walked = snapshot.designs_along(&[0, 2, 4, 5]).unwrap();
    let wanted = vec![
        expected[0].clone(),
        expected[2].clone(),
        expected[4].clone(),
        expected[5].clone(),
    ];
    assert_eq!(walked, wanted);
    assert_eq!(
        steps::counters().2,
        5,
        "three steps down from 3 and two up again"
    );
    for (position, expected) in expected.iter().enumerate() {
        assert_eq!(&snapshot.design_at(position).unwrap(), expected);
    }
}
