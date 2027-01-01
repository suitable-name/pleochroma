//! Angle handle boundaries and the shared drag fixture.

use super::*;

/// A session holding P1 (pinned at 0.5, angle -40) and P2 (meets P1 by name).
pub(super) fn drag_session() -> EditorSession {
    let mut session = EditorSession::fresh();
    let tiers = [
        tier(
            "P1",
            -40.0,
            &[0.0, 24.0],
            MeetConstraint::ScaleReference(0.5),
        ),
        tier(
            "P2",
            -42.0,
            &[0.0, 24.0],
            MeetConstraint::MeetNamed(vec!["P1".to_string()]),
        ),
    ];
    for (index, t) in tiers.into_iter().enumerate() {
        session.apply(Edit::AddTier { index, tier: t }).unwrap();
    }
    session
}

#[test]
fn the_angle_handle_stays_in_its_block_and_returns_from_both_stops() {
    for sign in [1.0_f64, -1.0] {
        let mut session = drag_session();
        if sign.is_sign_positive() {
            session.set_tier_angle_from_text(0, "+0").unwrap();
            session.set_tier_angle(0, 40.0, ms(0)).unwrap().unwrap();
        }
        session.mark_saved();
        let initial = session.design.clone();
        let depth = session.history_position();
        let generation = session.current_generation();
        let steps = [(91.0, 90.0), (89.5, 89.5), (-1.0, 0.0), (1.0, 1.0)];
        for (tick, (request, angle)) in (1..).zip(steps) {
            let wanted = request * sign;
            session
                .set_tier_angle(0, wanted, ms(10 * tick))
                .unwrap()
                .unwrap();
            assert_eq!(
                session.design.tiers[0].angle_deg.to_bits(),
                (angle * sign).to_bits()
            );
            let unchanged = super::saved::session_state(&session);
            assert_eq!(
                session
                    .set_tier_angle(0, wanted, ms(10 * tick + 1))
                    .unwrap(),
                None
            );
            assert_eq!(super::saved::session_state(&session), unchanged);
        }
        assert_eq!(session.current_generation(), generation + 4);
        assert_eq!(session.history_position(), depth + 1);
        session.undo().unwrap().unwrap();
        assert_eq!(session.design, initial);
        assert!(!session.is_dirty());
        session.redo().unwrap().unwrap();
        assert_eq!(session.design.tiers[0].angle_deg.to_bits(), sign.to_bits());
    }
}
