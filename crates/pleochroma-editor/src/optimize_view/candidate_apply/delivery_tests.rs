//! A valid geometry certificate can carry an angle the editor refuses for a follower.

use super::*;
use crate::{
    optimize_view::{
        build_optimize_preview_design, candidate_outcome,
        test_support::{
            GIRDLE_CASES, GIRDLE_REFUSAL, brilliant_with_wall, certify_change, sample_result,
        },
    },
    session::tests::saved::{seed_pending_notice, session_state},
};
use pleochroma_cut_core::{
    EditRefusal, History, OptimizeOutcome,
    optimize::{materialize_candidate, materialize_outcome},
};

/// Exercise the delivery gate even when no batch would reach the session's own fold.
fn certified_wall(
    angle: f64,
    relation: Option<&str>,
    move_table: bool,
) -> (EditorSession, Design, OptimizeCandidate, OptimizeOutcome) {
    let (source, moved) = brilliant_with_wall(angle, relation);
    let expected = if move_table { moved } else { source.clone() };
    let (source, expected, candidate) = certify_change(source, expected);
    let outcome = candidate_outcome(&sample_result().outcome, &candidate);
    for (delivered, _, count) in [
        materialize_candidate(&source, &candidate).expect("certified candidate"),
        materialize_outcome(&source, &outcome).expect("certified outcome"),
    ] {
        assert_eq!(count, usize::from(move_table));
        assert_eq!(delivered, expected);
        assert!(delivered.tier_ids_eq(&expected));
    }
    let mut session = EditorSession::with_history(source, History::new());
    session.multi_selected.extend([0, 4, 6]);
    session.mark_saved();
    seed_pending_notice(&mut session);
    (session, expected, candidate, outcome)
}

#[test]
fn a_certified_outcome_cannot_preview_or_apply_a_driven_girdle() {
    for (angle, text) in GIRDLE_CASES {
        for move_table in [false, true] {
            let (mut session, _, _, outcome) = certified_wall(angle, Some(text), move_table);
            let before = session_state(&session);
            assert_eq!(
                build_optimize_preview_design(&session.design, &outcome).unwrap_err(),
                GIRDLE_REFUSAL
            );
            assert_eq!(session_state(&session), before);
            let error = session.apply_optimize_outcome(&outcome).unwrap_err();
            assert_eq!(error.reason, EditRefusal::RelationUnsatisfied);
            assert_eq!(error.detail.as_deref(), Some(GIRDLE_REFUSAL));
            assert_eq!(session_state(&session), before);
        }
    }
}

#[test]
fn a_certified_candidate_cannot_preview_or_apply_a_driven_girdle() {
    for (angle, text) in GIRDLE_CASES {
        for move_table in [false, true] {
            let (mut session, _, candidate, _) = certified_wall(angle, Some(text), move_table);
            let before = session_state(&session);
            assert_eq!(
                build_candidate_preview_design(&session.design, &candidate).unwrap_err(),
                format!("Cannot preview this candidate: {GIRDLE_REFUSAL}")
            );
            assert_eq!(session_state(&session), before);
            assert_eq!(
                apply_candidate(&mut session, &candidate).unwrap_err(),
                GIRDLE_REFUSAL
            );
            assert_eq!(session_state(&session), before);
        }
    }
}

#[test]
fn both_optimize_deliveries_accept_the_same_literal_girdle() {
    for (angle, _) in GIRDLE_CASES {
        for move_table in [false, true] {
            for use_outcome in [false, true] {
                let (mut session, expected, candidate, outcome) =
                    certified_wall(angle, None, move_table);
                let before = session_state(&session);
                let preview = if use_outcome {
                    build_optimize_preview_design(&session.design, &outcome)
                } else {
                    build_candidate_preview_design(&session.design, &candidate)
                };
                assert_eq!(preview.unwrap(), expected);
                assert_eq!(session_state(&session), before);
                let changes = if use_outcome {
                    session.apply_optimize_outcome(&outcome).unwrap()
                } else {
                    apply_candidate(&mut session, &candidate).unwrap()
                };
                assert_eq!(changes, usize::from(move_table));
                assert_eq!(session.design, expected);
                assert!(session.design.tier_ids_eq(&expected));
                if move_table {
                    assert_eq!(session.history().len_undo(), 1);
                    assert_eq!(session.current_generation(), 1);
                    assert!(session.is_dirty());
                } else {
                    assert_eq!(session_state(&session), before);
                }
            }
        }
    }
}
