//! Stable identities of history positions: they follow a design through eviction,
//! undo and redo, and are replaced by a coalesced merge or a new branch, and stay
//! bound to their document.
use super::*;
use crate::test_support::{add_flat, ms, one_tier, push_step};
use pleochroma_cut_core::Edit;
use std::collections::HashMap;

#[test]
fn undo_and_redo_give_the_design_its_old_identity_back() {
    fn check(session: &EditorSession, watch: &crate::DesignWatch) -> HistoryDesignId {
        let now = session.current_design_id();
        assert_eq!(watch.now(), now);
        assert_eq!(session.history_identity_at(session.history_position()), Some(now.clone()));
        now
    }

    let mut session = EditorSession::fresh();
    let watch = session.design_watch();
    let start = check(&session, &watch);
    assert_eq!(session.design_before_last_change(), None);

    session.apply(add_flat(0, "P1", -40.0)).unwrap();
    let first = check(&session, &watch);
    assert_eq!(session.design_before_last_change(), Some(&start));
    push_step(&mut session);
    let second = check(&session, &watch);
    assert_eq!(session.design_before_last_change(), Some(&first));
    assert!(first.same_document(&second));

    session.undo().unwrap().unwrap();
    assert_eq!(check(&session, &watch), first);
    assert_eq!(session.design_before_last_change(), Some(&second));
    session.redo().unwrap().unwrap();
    assert_eq!(check(&session, &watch), second);
    assert_eq!(session.design_before_last_change(), Some(&first));

    session.undo().unwrap().unwrap();
    assert_eq!(check(&session, &watch), first);
    assert_eq!(session.design_before_last_change(), Some(&second));
    push_step(&mut session);
    let branch = check(&session, &watch);
    assert_ne!(branch, first);
    assert_ne!(branch, second);
    assert_eq!(session.design_before_last_change(), Some(&first));

    session.jump_to(0).unwrap();
    assert_eq!(check(&session, &watch), start);
    assert_eq!(session.design_before_last_change(), Some(&branch));
    assert!(
        session
            .apply(Edit::RetargetAngles { changes: vec![(9, 0.0, 1.0)] })
            .is_err()
    );
    assert_eq!(check(&session, &watch), start);
    assert_eq!(session.design_before_last_change(), Some(&branch));
    assert!(session.undo().unwrap().is_none());
    assert_eq!(check(&session, &watch), start);
    assert_eq!(session.design_before_last_change(), Some(&branch));

    session.replace_with(one_tier());
    let replacement = check(&session, &watch);
    assert!(!replacement.same_document(&start));
    assert_eq!(session.design_before_last_change(), None);
    push_step(&mut session);
    assert_ne!(check(&session, &watch), replacement);
    assert_eq!(session.design_before_last_change(), Some(&replacement));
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

#[test]
fn a_dropped_step_keeps_the_other_pictures() {
    let capacity = capacity_of_history();
    let mut session = one_tier();
    for _ in 1..capacity {
        push_step(&mut session);
    }
    assert_eq!(session.history_position(), capacity);
    let old_ids = session.history_identities();
    assert_eq!(old_ids.len(), capacity + 1);
    assert_eq!(
        old_ids[0].revision(),
        None,
        "the base before any eviction is the start"
    );
    let watched = [0, 1, 2, capacity - 1, capacity];
    let old_designs = session.designs_along(&watched).unwrap();
    for (position, design) in watched.iter().zip(&old_designs) {
        assert_eq!(&session.design_at(*position).unwrap(), design);
        assert_eq!(
            session.history_identity_at(*position).as_ref(),
            Some(&old_ids[*position])
        );
    }
    let snapshot = session.history_snapshot();
    assert_eq!(snapshot.identities(), old_ids);
    for (position, id) in old_ids.iter().enumerate() {
        assert_eq!(session.history_position_of(id), Some(position));
        assert_eq!(snapshot.position_of(id), Some(position));
        assert_eq!(snapshot.identity_at(position).as_ref(), Some(id));
    }
    let old_base = old_ids[0].clone();
    // The pictures a cache holds, keyed by the old identities.
    let pictures: HashMap<HistoryDesignId, usize> = old_ids
        .iter()
        .enumerate()
        .map(|(position, id)| (id.clone(), position))
        .collect();

    push_step(&mut session);
    assert_eq!(session.history_position(), capacity);
    let new_ids = session.history_identities();
    assert_eq!(new_ids.len(), capacity + 1);
    let new_top = new_ids[capacity].clone();
    // The old start is discarded; the old position 1 is the freshly reachable start.
    assert_eq!(session.history_position_of(&old_base), None);
    assert_eq!(new_ids[0], old_ids[1]);
    assert_eq!(session.history_position_of(&old_ids[1]), Some(0));
    assert_eq!(session.history_identity_at(0), Some(new_ids[0].clone()));
    assert_eq!(new_ids[0], snapshot.identity_at(1).unwrap());
    // Every retained picture is found one position earlier.
    for position in 1..=capacity {
        assert_eq!(new_ids[position - 1], old_ids[position]);
        assert_eq!(
            session.history_position_of(&old_ids[position]),
            Some(position - 1)
        );
    }
    let looked_up: Vec<Option<usize>> =
        new_ids.iter().map(|id| pictures.get(id).copied()).collect();
    let mut expected = vec![None; capacity + 1];
    for position in 1..=capacity {
        expected[position - 1] = Some(position);
    }
    assert_eq!(
        looked_up, expected,
        "the old start is gone and the new top is new"
    );
    // The retained points map back to the designs they drew, including the new start.
    let retained = [0, 1, capacity - 2, capacity - 1];
    let designs_now = session.designs_along(&retained).unwrap();
    assert_eq!(designs_now, old_designs[1..].to_vec());
    assert_eq!(session.design_at(0).unwrap(), old_designs[1]);
    // The new top is distinct and maps to the pushed design.
    assert_eq!(session.history_position_of(&new_top), Some(capacity));
    assert!(!old_ids.contains(&new_top));
    assert_eq!(
        new_top.revision(),
        Some(old_ids[capacity].revision().unwrap() + 1)
    );
    assert_eq!(session.design_at(capacity).unwrap(), session.design);
    assert_eq!(session.history_identity_at(capacity + 1), None);
    // The detached snapshot keeps the old history, including its base and dropped step.
    assert_eq!(snapshot.identities(), old_ids);
    assert_eq!(snapshot.position_of(&old_base), Some(0));
    assert_eq!(snapshot.position_of(&new_top), None);
    assert_eq!(snapshot.identity_at(capacity + 1), None);
    for (position, design) in watched.iter().zip(&old_designs) {
        assert_eq!(&snapshot.design_at(*position).unwrap(), design);
    }
}

#[test]
fn a_coalesced_merge_replaces_the_newest_steps_identity() {
    let mut session = one_tier();
    session.nudge_angles(&[0], -0.5, ms(0)).unwrap().unwrap();
    let before = session.history_identities();
    assert_eq!(before.len(), 3);
    assert_eq!(before[0].revision(), None);
    assert_eq!(before[1].revision(), Some(0));
    assert_eq!(before[2].revision(), Some(1));
    let merged = before[2].clone();
    session.nudge_angles(&[0], -0.5, ms(100)).unwrap().unwrap();
    assert_eq!(session.history_position(), 2, "the merge adds no step");
    let after = session.history_identities();
    assert_eq!(after.len(), 3);
    assert_eq!(after[0], before[0]);
    assert_eq!(after[1], before[1]);
    assert_ne!(after[2], merged);
    assert_eq!(after[2].revision(), Some(2));
    assert_eq!(session.history_position_of(&merged), None);
    assert_eq!(session.history_position_of(&after[2]), Some(2));
    // Undo and redo keep the merged step's identity.
    session.undo().unwrap().unwrap();
    assert_eq!(session.history_position_of(&after[2]), Some(2));
    assert_eq!(session.history_identity_at(2), Some(after[2].clone()));
    session.redo().unwrap().unwrap();
    assert_eq!(session.history_identity_at(2), Some(after[2].clone()));
    assert_eq!(session.history_position_of(&merged), None);
}

#[test]
fn a_replaced_branch_rejects_the_identities_it_dropped() {
    let mut session = one_tier();
    push_step(&mut session);
    push_step(&mut session);
    let before = session.history_identities();
    assert_eq!(before.len(), 4);
    let designs = session.designs_along(&[0, 1, 2, 3]).unwrap();
    let snapshot = session.history_snapshot();
    session.undo().unwrap().unwrap();
    assert_eq!(
        session.history_identities(),
        before,
        "undo keeps every identity"
    );
    assert_eq!(session.history_position_of(&before[2]), Some(2));
    session
        .apply(Edit::SetTierNote {
            index: 0,
            note: Some("branch".to_string()),
        })
        .unwrap();
    let after = session.history_identities();
    assert_eq!(after.len(), 4);
    assert_eq!(after[..3], before[..3]);
    assert_ne!(after[3], before[3], "the same position, a new identity");
    assert_eq!(session.history_position_of(&before[3]), None);
    assert_eq!(session.history_position_of(&after[3]), Some(3));
    assert_eq!(session.history_position_of(&before[2]), Some(2));
    // The snapshot keeps the dropped branch.
    assert_eq!(snapshot.identities(), before);
    assert_eq!(snapshot.position_of(&before[2]), Some(2));
    assert_eq!(snapshot.position_of(&before[3]), Some(3));
    assert_eq!(snapshot.position_of(&after[3]), None);
    assert_eq!(snapshot.design_at(2).unwrap(), designs[2]);
    assert_eq!(snapshot.design_at(3).unwrap(), designs[3]);
}

#[test]
fn two_documents_with_the_same_revisions_keep_separate_identities() {
    let mut first = one_tier();
    push_step(&mut first);
    let mut second = one_tier();
    push_step(&mut second);
    assert_eq!(first.history_revisions(), vec![0, 1]);
    assert_eq!(first.history_revisions(), second.history_revisions());
    let first_ids = first.history_identities();
    let second_ids = second.history_identities();
    assert_eq!(first_ids.len(), 3);
    for (left, right) in first_ids.iter().zip(&second_ids) {
        assert_ne!(left, right, "the same revision number in another document");
        assert_eq!(left.revision(), right.revision());
    }
    for id in &second_ids {
        assert_eq!(first.history_position_of(id), None);
        assert_eq!(first.history_snapshot().position_of(id), None);
    }
    for id in &first_ids {
        assert_eq!(second.history_position_of(id), None);
    }
    assert_ne!(
        EditorSession::fresh().history_identity_at(0),
        EditorSession::fresh().history_identity_at(0),
        "even two empty documents have separate starts"
    );
}

#[test]
fn replacing_a_session_rejects_the_old_documents_identities() {
    let mut session = one_tier();
    push_step(&mut session);
    let old_ids = session.history_identities();
    let old_snapshot = session.history_snapshot();
    session.replace_with(EditorSession::fresh());
    assert_eq!(
        session.history_identity_at(0).map(|id| id.revision()),
        Some(None)
    );
    for id in &old_ids {
        assert_eq!(session.history_position_of(id), None);
    }
    // The replacement numbers its own steps the same way; the old identities stay gone.
    session.apply(add_flat(0, "P1", -40.0)).unwrap();
    push_step(&mut session);
    assert_eq!(session.history_revisions(), vec![0, 1]);
    let new_ids = session.history_identities();
    for (old, new) in old_ids.iter().zip(&new_ids) {
        assert_ne!(old, new);
    }
    for id in &old_ids {
        assert_eq!(session.history_position_of(id), None);
    }
    // The snapshot of the replaced document still answers for its own history.
    assert_eq!(old_snapshot.identities(), old_ids);
    assert_eq!(old_snapshot.position_of(&old_ids[2]), Some(2));
    assert_eq!(old_snapshot.design_at(2).unwrap(), old_snapshot.design);
}
