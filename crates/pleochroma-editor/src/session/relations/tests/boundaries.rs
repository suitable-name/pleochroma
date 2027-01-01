//! Relation boundaries for signed results, linked steps and Optimize adoption.

use super::*;
use crate::{
    loading::StepSeriesError,
    session::tests::saved::{outcome_fixture, seed_pending_notice, session_state},
};

const C2_GIRDLE: &str = "C2 would come out at 90.00°. A relation must give an angle greater than 0° and less than 90°, outside the girdle tolerance.";

#[test]
fn a_relation_result_of_90_degrees_is_out_of_range() {
    let mut session = crown_session();
    session.set_tier_angle(0, 41.0, ms(0)).unwrap();
    session.mark_saved();
    session.multi_selected.insert(1);
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    let error = session.set_tier_relation(1, "C1 + 49").unwrap_err();
    assert_eq!(
        error,
        SessionEditError::Relation(RelationError::OutOfRange {
            tier: "C2".to_owned(),
            value: 90.0,
        })
    );
    assert_eq!(error.to_string(), C2_GIRDLE);
    assert_eq!(session_state(&session), before);
}

#[test]
fn a_driver_edit_cannot_move_a_later_follower_onto_the_girdle() {
    let mut session = crown_session();
    session.set_tier_relation(1, "C1 + 2").unwrap();
    session.set_tier_relation(2, "C2 + 47").unwrap();
    assert_eq!(angles(&session), [40.0, 42.0, 89.0]);
    session.mark_saved();
    session.multi_selected.extend([0, 1, 2]);
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    let error = session.nudge_angles(&[0], 1.0, ms(0)).unwrap_err();
    assert_eq!(error.reason, EditRefusal::RelationUnsatisfied);
    assert_eq!(error.to_string(), C2_GIRDLE.replace("C2", "C3"));
    assert_eq!(session_state(&session), before);
    let mut state = ScheduleState::of(&session.design);
    state.tiers[0].angle_deg = 41.0;
    let refused = session
        .try_apply(Edit::ReplaceSchedule(Box::new(state)))
        .unwrap_err();
    assert_eq!(refused.to_string(), error.to_string());
    assert_eq!(session_state(&session), before);
}

#[test]
fn relation_limits_on_either_side_include_the_girdle_tolerance() {
    for sign in [1.0_f64, -1.0] {
        let mut session = crown_session();
        session.design.tiers[1].angle_deg *= sign;
        let before = session_state(&session);
        for (text, value) in [
            ("C1 - 40", 0.0),
            ("C1 + 49.99995", 89.99995),
            ("C1 + 50", 90.0),
            ("C1 + 51", 91.0),
        ] {
            let error = session.set_tier_relation(1, text).unwrap_err();
            assert_eq!(
                error,
                SessionEditError::Relation(RelationError::OutOfRange {
                    tier: "C2".into(),
                    value,
                }),
                "{text}"
            );
            assert_eq!(session_state(&session), before);
        }
        session.set_tier_relation(1, "C1 + 49.9999").unwrap();
        assert_eq!(session.design.tiers[1].angle_deg, sign * 89.9999);
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.0, -1.0] {
        assert!(!valid_relation_magnitude(value));
    }
}

#[test]
fn the_form_refuses_a_horizontal_rung_before_linking() {
    let mut session = crown_session();
    session.multi_selected.insert(1);
    let before = session_state(&session);
    let error = session
        .generate_step_series_linked("S", "10", "-5", 3, "0 12", "")
        .unwrap_err();
    assert_eq!(
        error,
        crate::loading::StepSeriesError::AngleOutOfRange {
            tier: 3,
            angle_deg: 0.0,
        }
        .to_string()
    );
    assert_eq!(session_state(&session), before);
}

#[test]
fn linked_one_ulp_steps_collapse_but_unlinked_steps_remain_distinct() {
    for sign in [1.0_f64, -1.0] {
        let start = if sign < 0.0 { "-40" } else { "40" };
        let step = if sign < 0.0 {
            "-7.105427357601002e-15"
        } else {
            "7.105427357601002e-15"
        };
        let mut session = crown_session();
        session.multi_selected.insert(0);
        session.mark_saved();
        seed_pending_notice(&mut session);
        let before = session_state(&session);
        let error = session
            .generate_step_series_linked("S", start, step, 2, "0 12", "")
            .unwrap_err();
        assert_eq!(
            error,
            StepSeriesError::CoincidentAngles {
                first: 1,
                second: 2
            }
            .to_string()
        );
        assert_eq!(session_state(&session), before);

        session
            .generate_step_series("S", start, step, 2, "0 12", "")
            .unwrap();
        let added = &session.design.tiers[3..];
        assert_eq!(added[0].angle_deg, sign * 40.0);
        assert_eq!(added[1].angle_deg, sign * 40.0_f64.next_up());
        assert!(session.design.tier_relations.is_empty());
    }
}

#[test]
fn linked_decimal_increments_keep_their_side_and_normalized_offsets() {
    for (start, step, sign) in [("40", "0.1", 1.0), ("-40", "-0.1", -1.0)] {
        let mut session = EditorSession::fresh();
        session
            .generate_step_series_linked("D", start, step, 4, "0 12", "")
            .unwrap();
        assert_eq!(angles(&session), [40.0, 40.1, 40.2, 40.3].map(|v| v * sign));
        assert_eq!(session.drivers_of(3), [0]);
        session.undo().unwrap().unwrap();
        assert_eq!(
            session.design.tiers,
            [] as [pleochroma_cut_core::ConstraintTier; 0]
        );
    }
}

/// An Optimize outcome without operation provenance is refused on a pavilion ladder with a
/// relation: a relation is not provenance, and the ladder keeps its signed angles.
#[test]
fn an_uncertified_optimize_outcome_cannot_move_a_pavilion_ladder() {
    use pleochroma_cut_core::{AngleChange, ObjectiveComponents, OptimizeOutcome};

    let mut session = EditorSession::fresh();
    for (index, (name, angle)) in [("P1", -40.0), ("P2", -38.0)].into_iter().enumerate() {
        session
            .apply(Edit::AddTier {
                index,
                tier: crown(name, angle),
            })
            .unwrap();
    }
    session.set_tier_relation(1, "P1 - 5").unwrap();
    assert_eq!(angles(&session), vec![-40.0, -35.0]);

    let components = ObjectiveComponents {
        windowing_pct: 0.0,
        extinction_pct: 0.0,
        tilt_brilliance_pct: 0.0,
    };
    let outcome = OptimizeOutcome {
        provenance: None,
        before: components,
        before_score: 1.0,
        before_yield_loss_pct: 0.0,
        after: components,
        after_score: 0.5,
        after_yield_loss_pct: 0.0,
        evaluations: 1,
        changes: vec![AngleChange {
            index: 0,
            from_deg: -40.0,
            to_deg: -41.5,
        }],
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    };
    session.multi_selected = [0, 1].into_iter().collect();
    seed_pending_notice(&mut session);
    session.mark_saved();
    let generation_before = session.current_generation();
    let before = session_state(&session);
    let cause = preservation_refusal(&session, &outcome);
    let error = session.apply_optimize_outcome(&outcome).unwrap_err();
    assert_eq!(error.reason, EditRefusal::WholeDesign);
    assert_eq!(error.detail.as_deref(), Some(cause.as_str()));
    assert_eq!(session.current_generation(), generation_before);
    assert!(!session.is_dirty());
    assert_eq!(session_state(&session), before);
    assert_eq!(angles(&session), vec![-40.0, -35.0]);
}

fn preservation_refusal(
    session: &EditorSession,
    outcome: &pleochroma_cut_core::OptimizeOutcome,
) -> String {
    use pleochroma_cut_core::optimize::{MaterializeError, materialize_outcome};

    let cause = materialize_outcome(&session.design, outcome).unwrap_err();
    assert!(matches!(cause, MaterializeError::Preservation(_)));
    cause.to_string()
}

#[test]
fn a_stale_certified_outcome_with_relations_preserves_the_session() {
    let (mut session, _, outcome) = outcome_fixture(true, 1.03);
    assert!(session.is_driven(1));
    assert!(outcome.provenance.is_some());
    let mut renamed = session.design.tiers[4].clone();
    renamed.name = "Edited since search".into();
    session
        .apply(Edit::ModifyTier {
            index: 4,
            tier: renamed,
        })
        .unwrap();
    session.multi_selected = [1, 4].into_iter().collect();
    seed_pending_notice(&mut session);
    session.mark_saved();
    let before = session_state(&session);
    let cause = preservation_refusal(&session, &outcome);
    let error = session.apply_optimize_outcome(&outcome).unwrap_err();
    assert_eq!(error.reason, EditRefusal::WholeDesign);
    assert_eq!(error.detail.as_deref(), Some(cause.as_str()));
    assert_eq!(session_state(&session), before);
}

#[test]
fn a_certified_outcome_with_no_relation_changes_keeps_the_waiting_notice() {
    let (mut session, accepted, outcome) = outcome_fixture(true, 1.0);
    assert!(session.is_driven(1));
    assert!(outcome.provenance.is_some());
    assert_eq!(session.design, accepted);
    session.multi_selected = [0, 1].into_iter().collect();
    seed_pending_notice(&mut session);
    session.mark_saved();
    let before = session_state(&session);
    assert_eq!(session.apply_optimize_outcome(&outcome).unwrap(), 0);
    assert_eq!(session_state(&session), before);
}
