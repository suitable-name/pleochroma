//! Completing a tier's orbit is a single session action.

use super::{
    saved::{seed_pending_notice, session_state},
    *,
};
use pleochroma_cut_core::design::RelationError;

#[test]
fn the_orbit_warning_appears_only_when_the_order_does_not_divide_the_gear() {
    let mut session = EditorSession::fresh();
    assert_eq!(session.orbit_step_warning(), None, "96 teeth, order 8");
    session.design.meta.symmetry_order = 7;
    assert!(session.orbit_step_warning().is_some(), "96 teeth, order 7");
}

fn orbit_session() -> EditorSession {
    let mut spec = fresh_spec();
    spec.mirror = false;
    spec.symmetry_order = 4;
    let mut session = EditorSession::from_spec(spec);
    // The second unit will add 27, which is already present on another tier.
    let first = tier(
        "C1",
        36.0,
        &[3.0, 27.0, 51.0, 75.0],
        MeetConstraint::ScaleReference(0.5),
    );
    let second = tier("C2", 34.0, &[1.0, 3.0], MeetConstraint::ScaleReference(0.5));
    for (index, tier) in [first, second].into_iter().enumerate() {
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    let detach = session.design.detach_orbit_member(1, 3.0).unwrap();
    session.apply(detach).unwrap();
    session
        .apply(Edit::AddConcaveTier {
            index: 0,
            tier: Design::concave_fixture().concave_tiers.remove(0),
        })
        .unwrap();
    session.multi_selected.extend([0, 1]);
    session.selected_concave = Some(0);
    session.mark_saved();
    seed_pending_notice(&mut session);
    session
}

fn assert_selection(session: &EditorSession) {
    assert_eq!(session.multi_selected, BTreeSet::from([0, 1]));
    assert_eq!(session.selected_concave, Some(0));
}

#[test]
fn completing_an_orbit_is_one_undo_step() {
    let mut session = orbit_session();
    let original = session.design.clone();
    let depth = session.history_position();
    let generation = session.current_generation();
    let change = session.complete_orbit(1).unwrap().unwrap();
    assert_eq!(
        change,
        EditChange {
            generation: generation + 1,
            tier_count_before: 2,
            tier_count_after: 2,
            concave_count_before: 1,
            concave_count_after: 1,
        }
    );
    assert_eq!(session.current_generation(), generation + 1);
    assert_eq!(session.history_position(), depth + 1);
    assert!(session.is_dirty());
    assert_selection(&session);
    assert_eq!(session.take_relation_notice(), None);
    let completed = session.design.clone();
    let mut members = completed.tiers[1].indices.clone();
    members.sort_by(f64::total_cmp);
    assert_eq!(members, [1.0, 3.0, 25.0, 27.0, 49.0, 51.0, 73.0, 75.0]);
    let mut expected = original.clone();
    expected.tiers[1]
        .indices
        .clone_from(&completed.tiers[1].indices);
    assert_eq!(completed, expected);
    assert_eq!(completed.tiers[1].detached, [3.0]);

    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert_eq!(session.current_generation(), generation + 2);
    assert_eq!(session.history_position(), depth);
    assert!(!session.is_dirty());
    assert_selection(&session);

    session.redo().unwrap().unwrap();
    assert_eq!(session.design, completed);
    assert_eq!(session.current_generation(), generation + 3);
    assert_eq!(session.history_position(), depth + 1);
    assert!(session.is_dirty());
    assert_selection(&session);
}

#[test]
fn an_orbit_that_cannot_complete_changes_nothing() {
    let mut session = orbit_session();
    session.nudge_angles(&[0], 1.0, ms(0)).unwrap().unwrap();
    session.undo().unwrap().unwrap();
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    assert_eq!(
        session.complete_orbit(9),
        Err(SessionEditError::Edit(EditError::at(9, 2)))
    );
    assert_eq!(session_state(&session), before);

    let failure = EditError::at(7, 2).with_detail("second unit refused");
    let mut calls = 0;
    let result = session.complete_orbit_with(1, |trial, index, position| {
        calls += 1;
        if calls == 1 {
            return trial.add_orbit_member(index, position);
        }
        let units = trial.orbit_units(index).unwrap();
        assert_eq!(units.len(), 2);
        assert_eq!(units.iter().filter(|unit| unit.is_complete()).count(), 1);
        assert_eq!(trial.tiers[index].indices.len(), 5);
        assert_eq!(trial.tiers[index].detached, [3.0]);
        Err(failure.clone())
    });
    assert_eq!(calls, 2);
    assert_eq!(result, Err(SessionEditError::Edit(failure)));
    assert_eq!(session_state(&session), before);
    session.redo().unwrap().unwrap();
    assert_eq!(session.design.tiers[0].angle_deg, 37.0);
}

#[test]
fn the_final_orbit_edit_preserves_a_relation_refusal() {
    let mut source = orbit_session();
    source.set_tier_relation(1, "C1 - 2").unwrap().unwrap();
    // Model a loaded design whose relation would put C2 at zero.
    let mut design = source.design;
    design.tiers[0].angle_deg = 2.0;
    let mut session = EditorSession::with_history(design, History::new());
    session.multi_selected.insert(1);
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    assert_eq!(
        session.complete_orbit(1),
        Err(SessionEditError::Relation(RelationError::OutOfRange {
            tier: "C2".to_owned(),
            value: 0.0,
        }))
    );
    assert_eq!(session_state(&session), before);
}

#[test]
fn a_complete_orbit_preserves_the_notice_and_redo_step() {
    let mut session = orbit_session();
    session.complete_orbit(1).unwrap().unwrap();
    let completed = session.design.clone();
    session.undo().unwrap().unwrap();
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    assert_eq!(session.complete_orbit(0), Ok(None));
    assert_eq!(session_state(&session), before);
    session.redo().unwrap().unwrap();
    assert_eq!(session.design, completed);
    let before = session_state(&session);
    assert_eq!(session.complete_orbit(1), Ok(None));
    assert_eq!(session_state(&session), before);
}
