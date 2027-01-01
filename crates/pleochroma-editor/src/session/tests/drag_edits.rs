//! Committed handle edits and signed and displayed nudges.

use super::{
    drag::drag_session,
    saved::{seed_pending_notice, session_state},
    *,
};

#[test]
fn an_angle_drag_is_one_undo_step_and_undo_restores_the_angle_bit_for_bit() {
    let mut session = drag_session();
    let original = session.design.tiers[0].angle_deg;
    for (step, angle) in [-40.5, -41.0, -41.3].into_iter().enumerate() {
        let change = session
            .set_tier_angle(0, angle, ms(10 * step as u64))
            .unwrap()
            .expect("the angle changed");
        assert!(!change.tier_count_changed());
    }
    assert_eq!(session.design.tiers[0].angle_deg, -41.3);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(
        session.design.tiers[0].angle_deg.to_bits(),
        original.to_bits()
    );
    assert_eq!(session.design.tiers.len(), 2, "the drag was ONE step");
    // The next undo removes P2, so the three drag calls really were a single step.
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design.tiers.len(), 1);
}

#[test]
fn set_tier_angle_clamps_at_zero_and_ignores_unchanged_or_missing_tiers() {
    let mut session = drag_session();
    session.set_tier_angle(0, 5.0, ms(0)).unwrap();
    let angle = session.design.tiers[0].angle_deg;
    assert!(angle == 0.0 && angle.is_sign_negative(), "{angle}");
    assert_eq!(session.set_tier_angle(0, 5.0, ms(10)).unwrap(), None);
    assert_eq!(session.set_tier_angle(9, -1.0, ms(10)).unwrap(), None);
    assert_eq!(session.set_tier_angle(0, -0.0, ms(10)).unwrap(), None);
}

/// The tier table prints an angle without its sign, so every edit that starts from what
/// the cutter sees (a typed magnitude, an arrow nudge, a handle drag that reports a
/// magnitude) must leave a pavilion tier on the negative side: the sign is the only thing
/// that says the tier is a pavilion.
#[test]
fn every_direct_angle_edit_leaves_a_pavilion_tier_negative() {
    let mut session = drag_session();
    let negative = |session: &EditorSession| session.design.tiers[0].angle_deg.is_sign_negative();

    // The inline cell: the table shows `40`, the cutter types `41`.
    assert!(matches!(
        session.set_tier_angle_from_text(0, "41").unwrap(),
        InlineAngle::Applied(_)
    ));
    assert_eq!(session.design.tiers[0].angle_deg, -41.0);

    // Arrow nudges, up and down.
    session.nudge_angles(&[0], 0.25, ms(0)).unwrap();
    assert_eq!(session.design.tiers[0].angle_deg, -40.75);
    session.nudge_angles(&[0], -0.25, ms(5000)).unwrap();
    assert_eq!(session.design.tiers[0].angle_deg, -41.0);

    // A handle drag reports a value; one on the other side of zero is held on the side.
    session.set_tier_angle(0, 43.0, ms(10_000)).unwrap();
    assert!(
        negative(&session),
        "a handle value on the crown side is clamped to minus zero"
    );
    session.set_tier_angle(0, -43.0, ms(20_000)).unwrap();
    assert_eq!(session.design.tiers[0].angle_deg, -43.0);

    // A nudge that would cross the girdle stops at minus zero.
    session.nudge_angles(&[0], 500.0, ms(30_000)).unwrap();
    assert!(negative(&session), "a nudge past zero stops at minus zero");

    // A tier at minus zero is still a pavilion tier for the next typed value.
    session.set_tier_angle_from_text(0, "5").unwrap();
    assert_eq!(session.design.tiers[0].angle_deg, -5.0);

    // Undo walks back through negative angles only.
    while session.undo().unwrap().is_some() {
        if session.design.tiers.len() == 2 {
            assert!(negative(&session), "{}", session.design.tiers[0].angle_deg);
        }
    }
}

#[test]
fn pinning_a_meet_tier_reports_and_undo_restores_the_replaced_meet() {
    let mut session = drag_session();
    let outcome = session
        .pin_tier_mast(1, 0.7, ms(0))
        .unwrap()
        .expect("the constraint changed");
    assert_eq!(
        outcome.replaced,
        Some(DepthRule::Meet(MeetConstraint::MeetNamed(vec![
            "P1".to_string()
        ])))
    );
    assert_eq!(
        session.design.tiers[1].constraint,
        MeetConstraint::ScaleReference(0.7)
    );
    // A later call of the same drag finds the tier already pinned.
    let again = session.pin_tier_mast(1, 0.75, ms(10)).unwrap().unwrap();
    assert_eq!(again.replaced, None);
    assert_eq!(session.pin_tier_mast(1, 0.75, ms(20)).unwrap(), None);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(
        session.design.tiers[1].constraint,
        MeetConstraint::MeetNamed(vec!["P1".to_string()])
    );
    assert_eq!(session.pin_tier_mast(9, 0.7, ms(30)).unwrap(), None);
}

#[test]
fn rotating_indices_by_zero_is_nothing_and_a_drag_of_turns_is_one_undo_step() {
    let mut session = drag_session();
    assert_eq!(session.rotate_tier_indices(0, 0, ms(0)).unwrap(), None);
    let before = session.design.tiers[0].indices.clone();
    session.rotate_tier_indices(0, 1, ms(0)).unwrap().unwrap();
    session.rotate_tier_indices(0, 2, ms(10)).unwrap().unwrap();
    assert_eq!(session.design.tiers[0].indices, vec![3.0, 27.0]);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design.tiers[0].indices, before);
    assert_eq!(session.design.tiers.len(), 2);
    assert!(session.rotate_tier_indices(9, 1, ms(20)).is_err());
}

#[test]
fn drags_of_different_handles_or_tiers_do_not_merge() {
    let mut session = drag_session();
    session.set_tier_angle(0, -41.0, ms(0)).unwrap();
    session.pin_tier_mast(0, 0.6, ms(10)).unwrap();
    session.set_tier_angle(1, -43.0, ms(20)).unwrap();
    session.undo().unwrap();
    assert_eq!(session.design.tiers[1].angle_deg, -42.0);
    assert_eq!(session.design.tiers[0].angle_deg, -41.0);
    session.undo().unwrap();
    assert_eq!(
        session.design.tiers[0].constraint,
        MeetConstraint::ScaleReference(0.5)
    );
}

fn angle_session(tiers: &[(&str, f64)]) -> EditorSession {
    let mut design = EditorSession::fresh().design;
    for &(name, angle) in tiers {
        design
            .tiers
            .push(tier(name, angle, &[], MeetConstraint::ScaleReference(0.5)));
    }
    design.ensure_tier_ids();
    EditorSession::with_history(
        design,
        History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
    )
}

fn stop(label: &str, at: AngleStop) -> NudgeStop {
    NudgeStop {
        label: label.to_owned(),
        at,
    }
}

fn angles(session: &EditorSession) -> Vec<u64> {
    session
        .design
        .tiers
        .iter()
        .map(|t| t.angle_deg.to_bits())
        .collect()
}

#[test]
fn a_nudge_past_ninety_stops_at_ninety_and_says_so() {
    let mut session = angle_session(&[("Name", 89.5)]);
    let outcome = session
        .nudge_displayed_angles(&[0], 1.0, ms(0))
        .unwrap()
        .unwrap();
    assert_eq!(angles(&session), [90.0_f64.to_bits()]);
    assert_eq!(outcome.change.unwrap().generation, 1);
    assert_eq!(outcome.stops, [stop("tier 1 (Name)", AngleStop::Ninety)]);
    assert_eq!(
        nudge_stop_message(&outcome).as_deref(),
        Some("tier 1 (Name) stopped at 90° -- a facet angle is at most 90°.")
    );
    session.mark_saved();
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    let again = session
        .nudge_displayed_angles(&[0], 1.0, ms(1))
        .unwrap()
        .unwrap();
    assert_eq!(again.change, None);
    assert_eq!(again.stops, outcome.stops);
    assert_eq!(session_state(&session), before);

    let back = session
        .nudge_displayed_angles(&[0], -1.0, ms(2))
        .unwrap()
        .unwrap();
    assert_eq!(back.change.unwrap().generation, 2);
    assert_eq!(nudge_stop_message(&back), None);
    assert_eq!(angles(&session), [89.0_f64.to_bits()]);
    assert_eq!(session.history_position(), 2);
    session.undo().unwrap().unwrap();
    assert_eq!(angles(&session), [90.0_f64.to_bits()]);
    assert!(!session.is_dirty());
}

#[test]
fn nudging_two_tiers_at_both_limits_reports_both_stops() {
    let mut session = angle_session(&[("C", 89.8), ("P", -0.2)]);
    let original = session.design.clone();
    let outcome = session.nudge_angles(&[0, 1], 1.0, ms(0)).unwrap().unwrap();
    assert_eq!(outcome.change.unwrap().generation, 1);
    assert_eq!(angles(&session), [90.0, -0.0].map(f64::to_bits));
    assert_eq!(
        outcome.stops,
        [
            stop("tier 1 (C1)", AngleStop::Ninety),
            stop("tier 2 (P1)", AngleStop::Zero)
        ]
    );
    assert_eq!(
        nudge_stop_message(&outcome).as_deref(),
        Some(
            "tier 2 (P1) stopped at 0° -- nudging further would move it into the other block. \
              Type the angle directly (e.g. \"-0\") to cross blocks on purpose. \
              tier 1 (C1) stopped at 90° -- a facet angle is at most 90°."
        )
    );
    let before = session_state(&session);
    let again = session.nudge_angles(&[0, 1], 1.0, ms(20)).unwrap().unwrap();
    assert_eq!(again.change, None);
    // The label is the tier table's name at that nudge: after the first nudge the two
    // tiers sit at 90 degrees and minus zero, which the table shows as G1 and Culet.
    assert_eq!(
        again.stops,
        [
            stop("tier 1 (G1)", AngleStop::Ninety),
            stop("tier 2 (Culet)", AngleStop::Zero)
        ]
    );
    assert_eq!(session_state(&session), before);
    assert_eq!(session.history_position(), 1);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert!(!session.is_dirty());
    session.redo().unwrap().unwrap();
    assert_eq!(angles(&session), [90.0, -0.0].map(f64::to_bits));
    assert!(session.is_dirty());
}

#[test]
fn grouped_stops_keep_the_first_occurrence_of_each_target_on_each_side() {
    let mut session = angle_session(&[("", -89.5), ("A", 0.1), ("B", -90.0), ("C", 0.0)]);
    let original = session.design.clone();
    let outcome = session
        .nudge_angles(&[2, 3, 0, 2, 1, 0], -1.0, ms(0))
        .unwrap()
        .unwrap();
    assert_eq!(angles(&session), [-90.0, 0.0, -90.0, 0.0].map(f64::to_bits));
    assert_eq!(
        outcome.stops,
        [
            stop("tier 3 (G1)", AngleStop::Ninety),
            stop("tier 4 (T)", AngleStop::Zero),
            stop("tier 1 (P1)", AngleStop::Ninety),
            stop("tier 2 (C1)", AngleStop::Zero),
        ]
    );
    assert_eq!(
        nudge_stop_message(&outcome).as_deref(),
        Some(
            "tier 4 (T), tier 2 (C1) stopped at 0° -- nudging further would move it into the other block. \
              Type the angle directly (e.g. \"-0\") to cross blocks on purpose. \
              tier 3 (G1), tier 1 (P1) stopped at 90° -- a facet angle is at most 90°."
        )
    );
    let back = session
        .nudge_angles(&[0, 1, 2, 3], 0.5, ms(1))
        .unwrap()
        .unwrap();
    assert_eq!(back.change.unwrap().generation, 2);
    assert_eq!(back.stops, [] as [NudgeStop; 0]);
    assert_eq!(angles(&session), [-89.5, 0.5, -89.5, 0.5].map(f64::to_bits));
    assert_eq!(session.history_position(), 1);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    session.redo().unwrap().unwrap();
    assert_eq!(angles(&session), [-89.5, 0.5, -89.5, 0.5].map(f64::to_bits));
}

#[test]
fn displayed_nudges_move_both_magnitudes_and_preserve_signed_zero() {
    let mut session = angle_session(&[("C", 0.0), ("P", -0.0)]);
    let before = session_state(&session);
    for delta in [0.0, -0.0] {
        assert_eq!(session.nudge_angles(&[0, 1], delta, ms(0)).unwrap(), None);
        assert_eq!(
            session
                .nudge_displayed_angles(&[0, 1], delta, ms(0))
                .unwrap(),
            None
        );
    }
    let down = session
        .nudge_displayed_angles(&[0, 1], -0.5, ms(0))
        .unwrap()
        .unwrap();
    assert_eq!(down.change, None);
    assert_eq!(
        down.stops,
        [
            stop("tier 1 (T)", AngleStop::Zero),
            stop("tier 2 (Culet)", AngleStop::Zero)
        ]
    );
    assert_eq!(session_state(&session), before);
    assert_eq!(angles(&session), [0.0, -0.0].map(f64::to_bits));
    let up = session
        .nudge_displayed_angles(&[0, 1], 90.0, ms(1))
        .unwrap()
        .unwrap();
    assert!(
        up.stops.is_empty(),
        "reaching a limit exactly is not a clamp"
    );
    assert_eq!(angles(&session), [90.0, -90.0].map(f64::to_bits));
    let past = session
        .nudge_displayed_angles(&[0, 1], 0.5, ms(2))
        .unwrap()
        .unwrap();
    assert_eq!(past.change, None);
    // Both tiers now sit at 90 degrees, where the tier table shows them as girdle tiers.
    assert_eq!(
        past.stops,
        [
            stop("tier 1 (G1)", AngleStop::Ninety),
            stop("tier 2 (G2)", AngleStop::Ninety)
        ]
    );
    let back = session
        .nudge_displayed_angles(&[1, 0], -1.0, ms(3))
        .unwrap()
        .unwrap();
    assert_eq!(back.change.unwrap().generation, 2);
    assert_eq!(angles(&session), [89.0, -89.0].map(f64::to_bits));
    session.undo().unwrap().unwrap();
    assert_eq!(angles(&session), [0.0, -0.0].map(f64::to_bits));
}

#[test]
fn the_zero_stop_detects_an_exact_change_of_sign_bit() {
    let mut session = angle_session(&[("P", -0.5)]);
    // Exact cancellation produces +0. The stored zero must still be negative.
    let outcome = session.nudge_angles(&[0], 0.5, ms(0)).unwrap().unwrap();
    assert_eq!(angles(&session), [(-0.0_f64).to_bits()]);
    assert_eq!(outcome.stops, [stop("tier 1 (P1)", AngleStop::Zero)]);
    assert_eq!(
        nudge_stop_message(&outcome).as_deref(),
        Some(
            "tier 1 (P1) stopped at 0° -- nudging further would move it into the other block. \
              Type the angle directly (e.g. \"-0\") to cross blocks on purpose."
        )
    );
    let back = session.nudge_angles(&[0], -0.25, ms(10)).unwrap().unwrap();
    assert_eq!(back.change.unwrap().generation, 2);
    assert_eq!(angles(&session), [(-0.25_f64).to_bits()]);
    assert_eq!(back.stops, [] as [NudgeStop; 0]);
    assert_eq!(session.history_position(), 1);
}

#[test]
fn a_group_stays_one_undo_step_while_only_one_tier_still_moves() {
    let mut session = angle_session(&[("C", 89.5), ("P", -41.0)]);
    let before = session.design.clone();
    // The first nudge clamps the crown tier to 90 degrees, which the tier table then shows as
    // a girdle tier, so the second nudge labels it G1 instead of C1.
    for (time, targets, label) in [
        (0, &[0, 1, 0][..], "tier 1 (C1)"),
        (10, &[1, 0][..], "tier 1 (G1)"),
    ] {
        let outcome = session
            .nudge_displayed_angles(targets, 1.0, ms(time))
            .unwrap()
            .unwrap();
        assert_eq!(outcome.stops, [stop(label, AngleStop::Ninety)]);
        assert!(outcome.change.is_some());
    }
    assert_eq!(angles(&session), [90.0, -43.0].map(f64::to_bits));
    assert_eq!(session.current_generation(), 2);
    assert_eq!(session.history_position(), 1);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, before);
    assert!(!session.is_dirty());
    session.redo().unwrap().unwrap();
    assert_eq!(angles(&session), [90.0, -43.0].map(f64::to_bits));
    assert_eq!(session.current_generation(), 4);
}

#[test]
fn a_non_finite_angle_leaves_the_tier_alone() {
    let mut session = angle_session(&[("P", -40.0)]);
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    for bad in [f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(session.set_tier_angle(0, bad, ms(0)).unwrap(), None);
        assert_eq!(angles(&session), [(-40.0_f64).to_bits()]);
        assert_eq!(session_state(&session), before);
        assert_eq!(session.history_position(), 0);
        assert_eq!(session.current_generation(), 0);
        assert!(!session.is_dirty());
    }
}

#[test]
fn a_nan_angle_leaves_a_pavilion_tier_alone() {
    let mut session = drag_session();
    session.mark_saved();
    let before = session_state(&session);
    for bad in [f64::NAN, -f64::NAN] {
        assert_eq!(session.set_tier_angle(0, bad, ms(0)).unwrap(), None);
        assert_eq!(
            session.design.tiers[0].angle_deg.to_bits(),
            (-40.0_f64).to_bits()
        );
        assert_eq!(session_state(&session), before);
    }
}

#[test]
fn an_invalid_group_nudge_leaves_all_rows_and_history_alone() {
    for action in [
        EditorSession::nudge_angles,
        EditorSession::nudge_displayed_angles,
    ] {
        let mut session = angle_session(&[("C", 89.8), ("P", -40.0)]);
        session.multi_selected.extend([0, 1]);
        seed_pending_notice(&mut session);
        let before = session_state(&session);
        for bad in [f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(action(&mut session, &[0, 1], bad, ms(0)).unwrap(), None);
            assert_eq!(session_state(&session), before);
        }
        assert_eq!(action(&mut session, &[0, 1, 9], 1.0, ms(1)).unwrap(), None);
        assert_eq!(session_state(&session), before);

        // A finite delta can overflow when added to a malformed stored angle.
        let mut huge = angle_session(&[("C", 89.8), ("X", f64::MAX)]);
        let original = session_state(&huge);
        assert_eq!(action(&mut huge, &[0, 1], f64::MAX, ms(2)).unwrap(), None);
        assert_eq!(session_state(&huge), original);
    }
}
