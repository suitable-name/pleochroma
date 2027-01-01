//! Tier identity across reinsertions, replay and partial jumps.

use super::*;
use pleochroma_cut_core::{History, JumpError};

#[test]
fn a_concave_insertion_keeps_the_selected_id_on_apply_undo_and_redo() {
    let mut session = session(2, 2);
    let id = session.design.concave_tier_ids[1];
    session.selected_concave = Some(1);
    let map = mapped(
        &mut session,
        Edit::AddConcaveTier {
            index: 1,
            tier: groove(3),
        },
    );
    assert_eq!(map.map_concave(1), Some(2));
    assert_eq!(session.selected_concave, Some(2));
    assert_eq!(session.design.concave_tier_ids[2], id);
    let (_, undo) = session.undo_mapped().unwrap().unwrap();
    assert_eq!(undo.map_concave(2), Some(1));
    assert_eq!(session.selected_concave, Some(1));
    assert_eq!(session.design.concave_tier_ids[1], id);
    let (_, redo) = session.redo_mapped().unwrap().unwrap();
    assert_eq!(redo.map_concave(1), Some(2));
    assert_eq!(session.selected_concave, Some(2));
    assert_eq!(session.design.concave_tier_ids[2], id);
}

#[test]
fn variant_replacement_follows_a_reinserted_concave_tier_through_replay() {
    let mut current = Design::concave_fixture();
    current.ensure_tier_ids();
    current.next_tier_id = current.next_tier_id.max(80);
    let selected_id = current.concave_tier_ids[1];
    let mut variant = current.clone();
    variant.concave_tiers.reverse();
    variant.concave_tier_ids.reverse();
    variant.concave_tier_ids[1] = TierId(variant.next_tier_id);
    variant.next_tier_id += 1;
    let edit = crate::variants::replacement_edit(&current, &variant)
        .unwrap()
        .unwrap();
    let mut session = EditorSession::with_history(current, History::new());
    session.selected_concave = Some(1);
    let map = mapped(&mut session, edit);
    assert_eq!([0, 1].map(|i| map.map_concave(i)), [None, Some(0)]);
    assert_eq!(session.selected_concave, Some(0));
    assert_eq!(session.design.concave_tier_ids[0], selected_id);

    let (_, undo) = session.undo_mapped().unwrap().unwrap();
    assert_eq!([0, 1].map(|i| undo.map_concave(i)), [Some(1), None]);
    assert_eq!(session.selected_concave, Some(1));
    assert_eq!(session.design.concave_tier_ids[1], selected_id);
    let (_, redo) = session.redo_mapped().unwrap().unwrap();
    assert_eq!(redo, map);
    assert_eq!(session.selected_concave, Some(0));
    assert_eq!(session.design.concave_tier_ids[0], selected_id);
}

#[test]
fn coalescing_tracks_a_nested_replacement_with_new_and_removed_rows() {
    let mut session = session(3, 3);
    session.multi_selected.extend([0, 2]);
    session.selected_concave = Some(2);
    let mut state = ScheduleState::of(&session.design);
    state.tiers.reverse();
    state.tier_ids.reverse();
    state.tiers[2] = tier("New");
    state.tier_ids[2] = TierId(state.next_tier_id);
    state.next_tier_id += 1;
    let batch = Edit::Batch(vec![
        Edit::Batch(vec![Edit::ReplaceSchedule(Box::new(state))]),
        Edit::RemoveConcaveTier { index: 1 },
        Edit::MoveConcaveTier { from: 1, to: 0 },
        Edit::AddConcaveTier {
            index: 2,
            tier: groove(9),
        },
    ]);
    session
        .try_apply_coalescing(batch, 1, Duration::ZERO)
        .unwrap();
    assert_eq!(session.multi_selected, BTreeSet::from([0]));
    assert_eq!(session.selected_concave, Some(0));
    let (_, undo) = session.undo_mapped().unwrap().unwrap();
    assert_eq!(session.multi_selected, BTreeSet::from([2]));
    assert_eq!(session.selected_concave, Some(2));
    assert_eq!(undo.map(2), None);
    assert_eq!(undo.map_concave(2), None);
    let (_, redo) = session.redo_mapped().unwrap().unwrap();
    assert_eq!([0, 1, 2].map(|i| redo.map(i)), [None, Some(1), Some(0)]);
    assert_eq!(
        [0, 1, 2].map(|i| redo.map_concave(i)),
        [Some(1), None, Some(0)]
    );
    assert_eq!(session.multi_selected, BTreeSet::from([0]));
    assert_eq!(session.selected_concave, Some(0));
}

/// The middle position has neither selected tier. Both return with the
/// same ID at a new position, and the flat list is one row longer.
fn reinsert_both(session: &mut EditorSession) {
    let flat = Edit::InsertTier {
        index: 0,
        tier: session.design.tiers[1].clone(),
        id: session.design.tier_ids[1],
    };
    let concave = Edit::InsertConcaveTier {
        index: 0,
        tier: session.design.concave_tiers[1].clone(),
        id: session.design.concave_tier_ids[1],
    };
    session
        .apply(Edit::Batch(vec![
            Edit::RemoveTier { index: 1 },
            Edit::RemoveConcaveTier { index: 1 },
        ]))
        .unwrap();
    session
        .apply(Edit::Batch(vec![
            flat,
            concave,
            Edit::AddTier {
                index: 3,
                tier: tier("Extra"),
            },
        ]))
        .unwrap();
    session.multi_selected.insert(0);
    session.selected_concave = Some(0);
}

#[test]
fn a_jump_matches_the_endpoints_across_an_absence_in_both_directions() {
    let mut session = session(3, 2);
    let start = session.history_position();
    reinsert_both(&mut session);
    let (back, map) = session.jump_to_mapped(start);
    assert_eq!(back.unwrap().position, start);
    assert_eq!(map.map(0), Some(1));
    assert_eq!(map.map_table_row(4, 4, 3, 2), Some(4));
    assert_eq!(map.map(3), None);
    assert_eq!(session.multi_selected, BTreeSet::from([1]));
    assert_eq!(session.selected_concave, Some(1));

    let (forward, map) = session.jump_to_mapped(start + 2);
    assert_eq!(forward.unwrap().position, start + 2);
    assert_eq!(map.map(1), Some(0));
    assert_eq!(map.map_table_row(4, 3, 4, 2), Some(4));
    assert_eq!(session.multi_selected, BTreeSet::from([0]));
    assert_eq!(session.selected_concave, Some(0));
}

#[test]
fn a_failed_jump_maps_only_the_successful_prefix_once() {
    let mut session = session(3, 2);
    session
        .apply(Edit::AddTier {
            index: 3,
            tier: tier("Missing"),
        })
        .unwrap();
    // Simulate a loaded history whose next inverse removes a missing tier.
    session.design.tiers.truncate(3);
    session.design.tier_ids.truncate(3);
    let stop = session.history_position();
    reinsert_both(&mut session);
    let generation = session.current_generation();
    let (result, map) = session.jump_to_mapped(0);
    let failure = result.unwrap_err();
    assert!(matches!(failure.error, JumpError::Replay { at, .. } if at == stop));
    assert_eq!(failure.change.unwrap().generation, generation + 1);
    assert_eq!(session.current_generation(), generation + 1);
    assert_eq!(session.history_position(), stop);
    assert_eq!(map.map(0), Some(1));
    assert_eq!(map.map(3), None);
    assert_eq!(map.map_concave(0), Some(1));
    assert_eq!(session.multi_selected, BTreeSet::from([1]));
    assert_eq!(session.selected_concave, Some(1));
    let (retry, identity) = session.jump_to_mapped(0);
    assert_eq!(retry.unwrap_err().change, None);
    assert_eq!(identity, TierIndexMap::default());
    assert_eq!(session.multi_selected, BTreeSet::from([1]));
    assert_eq!(session.selected_concave, Some(1));
    assert_eq!(session.current_generation(), generation + 1);
}
