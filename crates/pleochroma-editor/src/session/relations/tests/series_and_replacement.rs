//! Linked step series, whole-schedule replacement and the removal notice.

use super::*;
use crate::session::tests::saved::{seed_pending_notice, session_state};

#[test]
fn a_pavilion_tier_keeps_its_side_through_a_relation() {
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
    session.nudge_angles(&[0], -1.0, ms(0)).unwrap();
    assert_eq!(angles(&session), vec![-41.0, -36.0]);
}

#[test]
fn a_linked_step_series_follows_its_first_tier() {
    let mut session = EditorSession::fresh();
    let series = session
        .generate_step_series_linked("S", "40", "2", 3, "0 12", "")
        .unwrap();
    assert_eq!((series.start_index, series.added), (0, 3));
    assert_eq!(angles(&session), vec![40.0, 42.0, 44.0]);
    assert!(!session.is_driven(0));
    assert_eq!(session.drivers_of(1), vec![0]);
    assert_eq!(session.drivers_of(2), vec![0]);

    // Moving the first tier moves the ladder, in one undo step.
    session.nudge_angles(&[0], 1.0, ms(0)).unwrap();
    assert_eq!(angles(&session), vec![41.0, 43.0, 45.0]);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(angles(&session), vec![40.0, 42.0, 44.0]);

    // The series and its relations are one step too.
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design.tiers.len(), 0);
    assert!(session.design.tier_relations.is_empty());
}

#[test]
fn a_linked_ladder_refuses_the_second_and_third_rungs_when_both_round_to_forty() {
    // At 1.2e-12 and 2.4e-12 both offsets survive normalization. Only the two
    // evaluated followers lie within 1e-12 of 40, on opposite sides of it.
    for (start, step) in [
        ("39.9999999999982", "1.2e-12"),
        ("-39.9999999999982", "-1.2e-12"),
    ] {
        let mut session = crown_session();
        session.multi_selected.insert(1);
        session.mark_saved();
        seed_pending_notice(&mut session);
        let before = session_state(&session);
        let error = session
            .generate_step_series_linked("S", start, step, 3, "0 12", "")
            .unwrap_err();
        assert_eq!(
            error,
            crate::loading::StepSeriesError::CoincidentAngles {
                first: 2,
                second: 3,
            }
            .to_string()
        );
        assert_eq!(session_state(&session), before);

        let series = session
            .generate_step_series("S", start, step, 3, "0 12", "")
            .unwrap();
        let added = &session.design.tiers[series.start_index..];
        assert_eq!(added.len(), 3);
        assert!(added[0].angle_deg.abs() < added[1].angle_deg.abs());
        assert!(added[1].angle_deg.abs() < 40.0);
        assert!(added[2].angle_deg.abs() > 40.0);
    }
}

#[test]
fn a_linked_pavilion_series_steps_away_from_the_girdle() {
    let mut session = EditorSession::fresh();
    session
        .generate_step_series_linked("S", "-40", "-2", 3, "0 12", "")
        .unwrap();
    assert_eq!(angles(&session), vec![-40.0, -42.0, -44.0]);
    session.nudge_angles(&[0], -1.0, ms(0)).unwrap();
    assert_eq!(angles(&session), vec![-41.0, -43.0, -45.0]);
}

#[test]
fn a_linked_series_with_a_rung_at_90_degrees_is_refused_whole() {
    let mut session = EditorSession::fresh();
    let before = session_state(&session);
    let error = session
        .generate_step_series_linked("S", "80", "5", 3, "0 12", "")
        .unwrap_err();
    assert_eq!(
        error,
        RelationError::GirdleTier { tier: "S3".into() }.to_string()
    );
    assert_eq!(session.design.tiers.len(), 0);
    assert_eq!(session.current_generation(), 0);
    assert_eq!(session_state(&session), before);

    session
        .generate_step_series("S", "80", "5", 3, "0 12", "")
        .unwrap();
    assert_eq!(angles(&session), [80.0, 85.0, 90.0]);
    assert!(session.design.tier_relations.is_empty());
    let mut descending = EditorSession::fresh();
    descending
        .generate_step_series_linked("D", "90", "-5", 2, "0 12", "")
        .unwrap();
    assert_eq!(angles(&descending), [90.0, 85.0]);
    assert!(!descending.is_driven(0));
    assert_eq!(descending.drivers_of(1), [0]);
}

#[test]
fn a_linked_series_that_would_leave_the_range_refuses_the_edit_that_does_it() {
    let mut session = EditorSession::fresh();
    session
        .generate_step_series_linked("S", "75", "5", 3, "0 12", "")
        .unwrap();
    assert_eq!(angles(&session), vec![75.0, 80.0, 85.0]);
    session.multi_selected.insert(1);
    seed_pending_notice(&mut session);
    session.mark_saved();
    let before = session_state(&session);
    let error = session.nudge_angles(&[0], 6.0, ms(0)).unwrap_err();
    assert_eq!(error.reason, EditRefusal::RelationUnsatisfied);
    let typed = session
        .try_apply(Edit::RetargetAngles {
            changes: vec![(0, 75.0, 81.0)],
        })
        .unwrap_err();
    assert_eq!(error.to_string(), typed.to_string());
    assert_eq!(
        typed,
        SessionEditError::Relation(RelationError::OutOfRange {
            tier: "S3".into(),
            value: 91.0,
        })
    );
    assert!(error.to_string().contains("91.00°"));
    assert_eq!(session_state(&session), before);
    assert_eq!(angles(&session), vec![75.0, 80.0, 85.0]);
}

#[test]
fn a_linked_series_after_existing_tiers_reads_its_own_first_tier() {
    let mut session = crown_session();
    let series = session
        .generate_step_series_linked("S", "20", "1", 2, "0 12", "")
        .unwrap();
    assert_eq!((series.start_index, series.added), (3, 2));
    assert_eq!(session.drivers_of(4), vec![3]);
    assert!(!session.is_driven(3));
    assert!(!session.is_driven(1));
    // A one-tier series has nothing to link.
    let single = session
        .generate_step_series_linked("T", "25", "1", 1, "0 12", "")
        .unwrap();
    assert_eq!(single.added, 1);
    assert!(!session.is_driven(5));
}

#[test]
fn the_plain_step_series_is_unchanged_and_links_nothing() {
    let mut session = EditorSession::fresh();
    session
        .generate_step_series("S", "40", "2", 3, "0 12", "")
        .unwrap();
    assert_eq!(angles(&session), vec![40.0, 42.0, 44.0]);
    assert!(session.design.tier_relations.is_empty());
}

#[test]
fn the_notice_text_is_plain_english() {
    let notice = RelationNotice {
        cleared: vec![ClearedRelation {
            tier: "P2".to_string(),
            relation: "P1 - 2".to_string(),
        }],
    };
    assert!(
        notice
            .to_string()
            .starts_with("P2 (was P2 = P1 - 2) no longer follows")
    );
    let error = SessionEditError::from(EditError::at(3, 2));
    assert_eq!(
        error.to_string(),
        "Tier 4 is out of range: the design has 2 tiers."
    );
    assert!(std::error::Error::source(&error).is_some());
}

// --- a whole-schedule replacement replaces the relations too ----------------------------

/// The state of `session`'s design with the tier angles set to `new_angles`, in order.
fn state_with_angles(session: &EditorSession, new_angles: [f64; 3]) -> ScheduleState {
    let mut state = ScheduleState::of(&session.design);
    for (tier, angle) in state.tiers.iter_mut().zip(new_angles) {
        tier.angle_deg = angle;
    }
    state
}

fn replace(state: ScheduleState) -> Edit {
    Edit::ReplaceSchedule(Box::new(state))
}

#[test]
fn replacing_the_schedule_may_move_the_tiers_that_follow_a_relation() {
    let mut session = chained_session();
    let before = session.design.clone();
    let steps = session.history_entries().len();
    let state = state_with_angles(&session, [42.0, 37.0, 34.0]);

    session
        .try_apply(replace(state))
        .expect("a replacement that carries its own relations is not refused");
    assert_eq!(angles(&session), vec![42.0, 37.0, 34.0]);
    assert!(session.is_driven(1) && session.is_driven(2));
    assert_eq!(session.tier_relation_display(1).as_deref(), Some("C1 - 5"));
    assert_eq!(session.history_entries().len(), steps + 1, "one undo step");

    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before, "undo is exact");
    assert!(session.redo().unwrap().is_some());
    assert_eq!(angles(&session), vec![42.0, 37.0, 34.0]);
}

#[test]
fn a_replacement_brings_its_own_relations() {
    let mut session = chained_session();
    let before = session.design.clone();
    let mut state = state_with_angles(&session, [40.0, 36.0, 32.0]);
    let relation = session.design.parse_relation("C1 - 4").unwrap();
    state
        .tier_relations
        .insert(session.design.tier_ids[1], relation);

    session.try_apply(replace(state)).expect("applied");
    // C2 follows the new relation, and C3 (still C2 - 3) followed it in the same step.
    assert_eq!(session.tier_relation_display(1).as_deref(), Some("C1 - 4"));
    assert_eq!(angles(&session), vec![40.0, 36.0, 33.0]);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before);
    assert_eq!(session.tier_relation_display(1).as_deref(), Some("C1 - 5"));
}

#[test]
fn a_replacement_that_breaks_its_own_relations_is_made_true_in_the_same_step() {
    let mut session = chained_session();
    let before = session.design.clone();
    let steps = session.history_entries().len();
    // C2 and C3 carry angles their relations do not give.
    let state = state_with_angles(&session, [44.0, 50.0, 32.0]);

    session.try_apply(replace(state)).expect("applied");
    assert_eq!(angles(&session), vec![44.0, 39.0, 36.0]);
    assert_eq!(session.history_entries().len(), steps + 1, "still one step");
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before);
}

/// A design with no relation is the quick way out of `with_relations_folded`; a replacement
/// that brings relations must not take it, or its driven angles would stand as given.
#[test]
fn a_replacement_that_brings_relations_to_a_design_without_any_is_evaluated() {
    let mut session = crown_session();
    assert!(session.design.tier_relations.is_empty());
    let before = session.design.clone();
    let steps = session.history_entries().len();
    let mut state = ScheduleState::of(&session.design);
    let relation = session.design.parse_relation("C1 - 5").unwrap();
    state
        .tier_relations
        .insert(session.design.tier_ids[1], relation);
    // C2 stands at 38 in the state; its relation gives 35.
    assert_eq!(state.tiers[1].angle_deg, 38.0);

    session.try_apply(replace(state)).expect("applied");
    assert_eq!(angles(&session), vec![40.0, 35.0, 30.0]);
    assert!(session.is_driven(1));
    assert_eq!(session.history_entries().len(), steps + 1, "one undo step");
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before, "undo is exact");
}

#[test]
fn a_labelled_apply_words_the_step_and_reports_the_renumbering() {
    let mut session = chained_session();
    let words = "Open variant \"Wider crown\"";
    let state = state_with_angles(&session, [42.0, 37.0, 34.0]);

    let (change, renumbering) = session
        .try_apply_mapped(replace(state), Some(words))
        .expect("applied");
    assert_eq!(session.history_entries().last().unwrap().label, words);
    assert_eq!(session.history.undo_label(), Some(words));
    assert_eq!(session.undo_hint(), words, "the Undo hint says so too");
    assert_eq!(session.redo_hint(), "");
    assert_eq!(change.tier_count_after, 3);
    assert_eq!(
        [0, 1, 2].map(|row| renumbering.map(row)),
        [Some(0), Some(1), Some(2)],
        "an angle-only replacement keeps all three identities"
    );
    session.undo().unwrap().expect("undone");
    assert_eq!(session.redo_hint(), words, "and so does the Redo hint");
    session.redo().unwrap().expect("redone");

    // Without a label the step is worded by the edit, as `try_apply` always did.
    let state = state_with_angles(&session, [43.0, 38.0, 35.0]);
    session
        .try_apply_mapped(replace(state), None)
        .expect("applied");
    assert_eq!(
        session.history_entries().last().unwrap().label,
        "Edit instructions as text"
    );
    assert_eq!(session.history.undo_label(), None);
    assert_eq!(
        session.undo_hint(),
        "Edit instructions as text",
        "no words of its own: the edit's words, as before"
    );
}

/// The relation updates a replacement needs are folded into its step; the step keeps the
/// caller's words rather than reading "2 combined edits".
#[test]
fn a_labelled_replacement_that_needs_relation_updates_is_still_one_worded_step() {
    let mut session = chained_session();
    let steps = session.history_entries().len();
    let words = "Open variant \"Wider crown\"";
    // C2 and C3 carry angles their relations do not give.
    let state = state_with_angles(&session, [44.0, 50.0, 32.0]);

    session
        .try_apply_mapped(replace(state), Some(words))
        .expect("applied");
    assert_eq!(angles(&session), vec![44.0, 39.0, 36.0]);
    let entries = session.history_entries();
    assert_eq!(entries.len(), steps + 1, "one step");
    assert_eq!(entries.last().unwrap().label, words);
}

#[test]
fn a_batch_with_a_replacement_is_not_refused_but_a_later_move_of_a_driven_tier_is() {
    let mut session = chained_session();
    let state = state_with_angles(&session, [42.0, 37.0, 34.0]);
    let before = session.design.clone();

    // A replacement and an edit that touches nothing driven.
    let batch = Edit::Batch(vec![
        replace(state.clone()),
        Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(7.0),
        },
    ]);
    session.try_apply(batch).expect("applied");
    assert_eq!(angles(&session), vec![42.0, 37.0, 34.0]);
    assert_eq!(session.design.girdle_diameter_mm, Some(7.0));
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before);

    // The same replacement followed by a direct move of C2 from the NEW schedule.
    let mut moved = state.tiers[1].clone();
    moved.angle_deg = 20.0;
    let batch = Edit::Batch(vec![
        replace(state),
        Edit::ModifyTier {
            index: 1,
            tier: moved,
        },
    ]);
    let error = session.try_apply(batch).unwrap_err();
    assert!(matches!(&error, SessionEditError::Driven(refusal) if refusal.tier == 1));
    assert_eq!(session.design, before, "nothing changed");
}

#[test]
fn a_replacement_that_drops_a_tier_and_its_relation_is_clean() {
    let mut session = chained_session();
    // Without C1 (position 0) C2 cannot keep reading it: the state drops that relation and
    // keeps C3 = C2 - 3.
    let mut state = ScheduleState::of(&session.design);
    let c2 = state.tier_ids[1];
    state.tiers.remove(0);
    state.tier_ids.remove(0);
    state.tier_relations.remove(&c2);

    session.try_apply(replace(state)).expect("applied");
    assert_eq!(angles(&session), vec![35.0, 32.0]);
    assert!(!session.is_driven(0));
    assert!(session.is_driven(1));
    assert!(
        session.take_relation_notice().is_none(),
        "the replacement carries its relations whole, so nothing was cleared behind its back"
    );
}

// --- the notice of a removal does not outlive its command ----------------------------------

/// [`chained_session`] after removing C1 without taking the notice: C2 is freed.
fn session_with_untaken_notice() -> EditorSession {
    let mut session = chained_session();
    session.remove_tier(0).unwrap();
    assert!(session.relation_notice.is_some(), "a notice is waiting");
    session
}

#[test]
fn a_notice_nobody_took_is_dropped_by_the_next_edit() {
    let mut session = session_with_untaken_notice();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: crown("New", 20.0),
        })
        .unwrap();
    assert!(session.take_relation_notice().is_none());
}

#[test]
fn a_notice_nobody_took_is_dropped_by_an_undo_or_a_jump() {
    let mut session = session_with_untaken_notice();
    assert!(session.undo().unwrap().is_some());
    assert!(session.take_relation_notice().is_none());

    let mut session = session_with_untaken_notice();
    let position = session.history_position();
    session.jump_to(position - 1).expect("the jump works");
    assert!(session.take_relation_notice().is_none());

    seed_pending_notice(&mut session);
    assert!(session.redo().unwrap().is_some());
    assert!(session.take_relation_notice().is_none());
}

#[test]
fn a_refused_edit_keeps_the_waiting_notice() {
    let mut session = session_with_untaken_notice();
    session.multi_selected = [0, 1].into_iter().collect();
    session.mark_saved();
    let before = session_state(&session);
    let error = session.apply(Edit::RemoveTier { index: 9 }).unwrap_err();
    assert_eq!(error.reason, EditRefusal::OutOfRange);
    assert_eq!(error.index, 9);
    assert_eq!(session_state(&session), before);

    let batch = Edit::Batch(vec![
        Edit::RemoveTier { index: 0 },
        Edit::RemoveTier { index: 9 },
    ]);
    let error = session
        .try_apply_mapped(batch, Some("Remove tiers"))
        .unwrap_err();
    assert!(matches!(error, SessionEditError::Edit(edit) if edit.index == 9));
    assert_eq!(session_state(&session), before);
    assert!(session.take_relation_notice().is_some());
}

#[test]
fn a_failed_history_apply_keeps_the_notice_with_no_relations_left() {
    let mut session = session_with_untaken_notice();
    session.remove_tier(0).unwrap();
    assert!(session.design.tier_relations.is_empty());
    assert!(session.relation_notice.is_some());
    let before = session_state(&session);
    let edit = Edit::RemoveTier { index: 9 };
    assert!(matches!(
        session.try_apply_mapped(edit.clone(), None),
        Err(SessionEditError::Edit(error)) if error.index == 9
    ));
    assert_eq!(session_state(&session), before);
    assert!(matches!(
        session.try_apply_coalescing(edit, 1, ms(0)),
        Err(SessionEditError::Edit(error)) if error.index == 9
    ));
    assert_eq!(session_state(&session), before);
}

#[test]
fn folded_and_coalescing_refusals_preserve_the_saved_session_and_notice() {
    let mut session = session_with_untaken_notice();
    session.multi_selected = [0, 1].into_iter().collect();
    session.mark_saved();
    let before = session_state(&session);
    // C3 follows C2 - 3. A move of C2 to 3 degrees would put C3 at zero.
    let edit = Edit::RetargetAngles {
        changes: vec![(0, 35.0, 3.0)],
    };
    let expected = SessionEditError::Relation(RelationError::OutOfRange {
        tier: "C3".to_string(),
        value: 0.0,
    });
    let error = session
        .try_apply_mapped(edit.clone(), Some("Move C2"))
        .unwrap_err();
    assert_eq!(error, expected);
    assert_eq!(session_state(&session), before);

    let error = session
        .try_apply_coalescing(edit, angle_nudge_coalesce_key(&[0]), ms(0))
        .unwrap_err();
    assert_eq!(error, expected);
    assert_eq!(session_state(&session), before);
    assert!(session.take_relation_notice().is_some());
}

#[test]
fn an_empty_undo_redo_and_a_stationary_jump_keep_the_waiting_notice() {
    let mut empty = EditorSession::fresh();
    seed_pending_notice(&mut empty);
    let before = session_state(&empty);
    assert!(empty.undo().unwrap().is_none());
    assert_eq!(session_state(&empty), before);
    assert!(empty.take_relation_notice().is_some());

    let mut session = session_with_untaken_notice();
    let before = session_state(&session);
    assert!(session.redo().unwrap().is_none());
    assert_eq!(session_state(&session), before);
    let position = session.history_position();
    assert!(session.jump_to(position).unwrap().change.is_none());
    assert_eq!(session_state(&session), before);
    assert!(session.jump_to(position + 1).unwrap_err().change.is_none());
    assert_eq!(session_state(&session), before);
    assert!(session.take_relation_notice().is_some());
}

#[test]
fn a_second_removal_replaces_the_waiting_notice_and_a_nudge_clears_it() {
    let mut session = session_with_untaken_notice();
    session.remove_tier(0).unwrap();
    let notice = session.take_relation_notice().unwrap();
    assert_eq!(
        notice.cleared,
        vec![ClearedRelation {
            tier: "C3".to_string(),
            relation: "C2 - 3".to_string(),
        }]
    );

    let mut session = session_with_untaken_notice();
    session.nudge_angles(&[0], 1.0, ms(0)).unwrap().unwrap();
    assert!(session.take_relation_notice().is_none());
}

#[test]
fn a_notice_nobody_took_is_dropped_by_a_whole_schedule_replacement() {
    let mut session = session_with_untaken_notice();
    // C2 (free now) moves to 36; C3 still follows it.
    let mut state = ScheduleState::of(&session.design);
    state.tiers[0].angle_deg = 36.0;
    session.try_apply(replace(state)).expect("applied");
    assert_eq!(angles(&session), vec![36.0, 33.0]);
    assert!(session.take_relation_notice().is_none());
}

#[test]
fn a_notice_that_was_taken_is_not_left_behind() {
    let mut session = session_with_untaken_notice();
    assert!(session.take_relation_notice().is_some());
    assert!(session.take_relation_notice().is_none());
}

#[test]
fn removing_a_follower_with_the_tier_it_reads_reports_no_notice() {
    let mut session = crown_session();
    session.set_tier_relation(0, "C3 + 5").unwrap();
    session.multi_selected.extend([0, 2]);
    let removed = session.remove_multi_selected().unwrap().unwrap();
    assert_eq!(removed.count, 2);
    assert_eq!(removed.notice, None);
    assert_eq!(removed.sentence(), "Removed 2 tiers.");
    assert_eq!(angles(&session), [38.0]);
    assert!(session.take_relation_notice().is_none());
}

#[test]
fn removing_a_read_tier_reports_the_surviving_follower() {
    let mut session = crown_session();
    session.set_tier_relation(0, "C3 + 5").unwrap();
    session.multi_selected.insert(2);
    seed_pending_notice(&mut session);
    let removed = session.remove_multi_selected().unwrap().unwrap();
    assert_eq!(removed.count, 1);
    let notice = removed.notice.as_ref().expect("C1 was freed");
    assert_eq!(
        notice.cleared,
        [ClearedRelation {
            tier: "C1".into(),
            relation: "C3 + 5".into(),
        }]
    );
    assert_eq!(removed.sentence(), format!("Removed 1 tier. {notice}"));
    assert_eq!(angles(&session), [35.0, 38.0]);
    assert!(!session.is_driven(0));
    assert!(session.take_relation_notice().is_none());

    // A stray notice no longer survives the next edit.
    seed_pending_notice(&mut session);
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: crown("New", 20.0),
        })
        .unwrap();
    assert!(session.take_relation_notice().is_none());
}

/// An Optimize result applied to a design with relations (the path the desktop and the
/// web app take) is ONE step named by the core's `optimize_label` for the tiers it changed,
/// followers included, not "N combined edits". Runs on the Rich Teaching Design in Quartz,
/// whose crown main follows its pavilion main, with a short certified Low Windowing run.
#[test]
fn an_optimize_result_applied_with_relations_is_listed_as_optimize() {
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::{
        CANONICAL_LIGHTING_PRESET, ObjectivePreset, OptimizeConfig, OptimizeOptions, SearchHooks,
        design::tier_hinge_points,
        optimize::{free_tier_indices_with, optimize_design_with, optimize_label},
        templates::TEMPLATES,
    };

    let spec = &TEMPLATES[4];
    let mut session =
        EditorSession::from_template(spec.fresh_spec(spec.default_material_selection()), 5);
    assert_eq!(session.design.tiers[0].name, "Pavilion Main");
    assert_eq!(session.design.tiers[2].name, "Crown Main");
    // Relations read magnitudes. The crown and pavilion slopes sum to 74.5 degrees.
    session
        .set_tier_relation(2, "74.5 - [Pavilion Main]")
        .expect("the relation reads")
        .expect("applied");
    assert!(session.is_driven(2));
    assert_eq!(angles(&session)[2], 34.5);

    let design = session.design.clone();
    let solved = design.solve().expect("the stone solves");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(&design, &solved),
        keep_candidates: 2,
        candidate_separation_deg: Some(0.5),
        min_girdle_fraction: Some(0.5),
        ..OptimizeOptions::default()
    };
    for index in free_tier_indices_with(&design, &options) {
        let angle = design.tiers[index].angle_deg;
        options
            .angle_bounds
            .insert(index, (angle - 5.0, angle + 5.0));
    }
    let config = OptimizeConfig {
        weights: ObjectivePreset::LowWindowing.weights(),
        seed: 0,
        max_evaluations: 100,
        starts: 8,
        max_lanes: 1,
        lighting: CANONICAL_LIGHTING_PRESET,
        ..OptimizeConfig::default()
    };
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz resolves");
    let result = optimize_design_with(&design, &quartz, &config, &options, &SearchHooks::default())
        .expect("the stone optimizes");
    assert!(
        !result.outcome.changes.is_empty(),
        "the run must change something to apply"
    );

    seed_pending_notice(&mut session);
    session.mark_saved();
    let generation = session.current_generation();
    let steps = session.history_entries().len();
    let applied = session
        .apply_optimize_outcome(&result.outcome)
        .expect("a certified outcome applies");
    let after = angles(&session);
    assert_ne!(after[0].to_bits(), design.tiers[0].angle_deg.to_bits());
    assert_ne!(after[2].to_bits(), design.tiers[2].angle_deg.to_bits());
    assert_eq!(after[2].to_bits(), (74.5 - after[0].abs()).to_bits());
    assert_eq!(
        applied,
        design
            .tiers
            .iter()
            .zip(&session.design.tiers)
            .filter(|(a, b)| a != b)
            .count()
    );
    assert_eq!(session.current_generation(), generation + 1);
    assert!(session.is_dirty());
    assert!(session.take_relation_notice().is_none());
    assert!(applied >= 2, "driver and follower");
    assert_eq!(session.history_entries().len(), steps + 1, "one step");
    assert_eq!(
        session.history.undo_label(),
        Some(optimize_label(applied).as_str())
    );
    assert_eq!(
        session.history_entries().last().unwrap().label,
        optimize_label(applied)
    );
    session
        .undo()
        .unwrap()
        .expect("one undo restores both tiers");
    assert_eq!(session.design, design);
    assert_eq!(session.current_generation(), generation + 2);
    assert!(!session.is_dirty());
}
