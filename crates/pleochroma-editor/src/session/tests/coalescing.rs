//! The coalescing boundary of one nudge or drag run.

use super::*;

/// `C1` at 34.5 and `P1` at -40.0, added in two undo steps.
fn crown_and_pavilion() -> EditorSession {
    let mut session = EditorSession::fresh();
    for (index, name, angle) in [(0, "C1", 34.5), (1, "P1", -40.0)] {
        session
            .apply(Edit::AddTier {
                index,
                tier: tier(name, angle, &[], MeetConstraint::ScaleReference(0.5)),
            })
            .unwrap();
    }
    session
}

/// The angle each row shows, the sign left out.
fn shown(session: &EditorSession) -> [f64; 2] {
    [0, 1].map(|row| session.design.tiers[row].angle_deg.abs())
}

fn assert_shown(session: &EditorSession, want: [f64; 2]) {
    let got = shown(session);
    assert!(
        got.iter().zip(want).all(|(got, want)| (got - want).abs() < 1e-9),
        "shown {got:?}, want {want:?}"
    );
    assert!(session.design.tiers[1].angle_deg.is_sign_negative());
}

#[test]
fn an_opened_session_merges_like_a_fresh_one() {
    let add = |session: &mut EditorSession| {
        session
            .apply(Edit::AddTier {
                index: 0,
                tier: tier("P1", -40.0, &[], MeetConstraint::ScaleReference(0.5)),
            })
            .unwrap();
    };
    let mut source = EditorSession::fresh();
    add(&mut source);
    let opened = EditorSession::opened(source.design);
    assert!(!opened.is_dirty());
    assert_eq!(opened.history_position(), 0);
    let mut fresh = EditorSession::fresh();
    add(&mut fresh);

    for mut session in [opened, fresh] {
        let mut position = session.history_position();
        let gained: Vec<usize> = [0, 1_500, 3_001, 4_500]
            .into_iter()
            .map(|at| {
                session
                    .nudge_displayed_angles(&[0], 0.5, ms(at))
                    .unwrap()
                    .unwrap();
                let gained = session.history_position() - position;
                position = session.history_position();
                gained
            })
            .collect();
        assert_eq!(gained, [1, 0, 1, 0]);
    }
}

#[test]
fn each_typed_offset_is_a_step_of_its_own() {
    let mut session = crown_and_pavilion();
    session
        .nudge_displayed_angles(&[0, 1], 0.5, ms(0))
        .unwrap()
        .unwrap();
    assert_shown(&session, [35.0, 40.5]);
    session.offset_displayed_angles(&[0, 1], 0.5).unwrap().unwrap();
    assert_shown(&session, [35.5, 41.0]);
    session.offset_displayed_angles(&[0, 1], -0.2).unwrap().unwrap();
    assert_shown(&session, [35.3, 40.8]);
    session
        .nudge_displayed_angles(&[0, 1], 0.5, ms(100))
        .unwrap()
        .unwrap();
    assert_shown(&session, [35.8, 41.3]);
    assert_eq!(session.history_position(), 6);

    for want in [[35.3, 40.8], [35.5, 41.0], [35.0, 40.5], [34.5, 40.0]] {
        session.undo().unwrap().unwrap();
        assert_shown(&session, want);
    }
}

#[test]
fn an_offset_stops_at_flat_and_refuses_what_it_cannot_do() {
    let mut session = crown_and_pavilion();
    let first = session
        .offset_displayed_angles(&[0], -90.0)
        .unwrap()
        .unwrap();
    assert!(first.change.is_some());
    assert_eq!(first.stops.len(), 1);
    assert_eq!(session.design.tiers[0].angle_deg.to_bits(), 0.0_f64.to_bits());
    let again = session
        .offset_displayed_angles(&[0], -90.0)
        .unwrap()
        .unwrap();
    assert!(again.change.is_none());
    assert_eq!(again.stops.len(), 1);

    let rows: [(&[usize], f64); 4] = [(&[0], 0.0), (&[0], f64::NAN), (&[9], 1.0), (&[], 1.0)];
    for (targets, delta) in rows {
        let mut session = crown_and_pavilion();
        assert_eq!(
            session.offset_displayed_angles(targets, delta).unwrap(),
            None,
            "{targets:?} by {delta}"
        );
        assert_eq!(session.history_position(), 2);
    }

    let mut repeated = crown_and_pavilion();
    repeated
        .offset_displayed_angles(&[0, 0], 1.0)
        .unwrap()
        .unwrap();
    assert_shown(&repeated, [35.5, 40.0]);

    let mut followed = crown_and_pavilion();
    followed
        .set_tier_relation(1, "[C1] + 50")
        .unwrap()
        .unwrap();
    let before = followed.design.clone();
    assert!(followed.offset_displayed_angles(&[0], 10.0).is_err());
    assert_eq!(followed.design, before);
}

#[test]
fn a_tier_operation_ends_the_nudge_run() {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("P1", -40.0, &[], MeetConstraint::ScaleReference(0.5)),
        })
        .unwrap();
    session.nudge_angles(&[0], -0.5, ms(0)).unwrap().unwrap();
    assert_eq!(session.history_position(), 2, "the add and one nudge run");

    // An inline-cell commit that parses to the current angle bit for bit spends no undo
    // step and ends the run, though it is well inside the coalescing window.
    assert_eq!(
        session.set_tier_angle_from_text(0, "40.5").unwrap(),
        InlineAngle::NoChange
    );
    assert_eq!(session.history_position(), 2, "the commit spends no step");
    session.nudge_angles(&[0], -0.5, ms(100)).unwrap().unwrap();
    assert_eq!(
        session.history_position(),
        3,
        "the next nudge opens a new undo step"
    );

    // Undo takes back only the second run; the first nudge stays.
    session.undo().unwrap().unwrap();
    assert!((session.design.tiers[0].angle_deg + 40.5).abs() < 1e-9);
    session.undo().unwrap().unwrap();
    assert!((session.design.tiers[0].angle_deg + 40.0).abs() < 1e-9);
}
