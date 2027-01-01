//! Existing references keep their original targets, even through undo and redo.

use super::*;
use pleochroma::geometry::meet_solver::{MeetNameResolver, TokenResolution};

fn session_meeting_rim() -> EditorSession {
    let mut session = session_with_two_tiers();
    session.design.tiers.extend([
        tier("Rim", 90.0, MeetConstraint::ScaleReference(1.0)),
        tier("Upper", 35.0, named(&["G1"])),
    ]);
    session.design.ensure_tier_ids();
    session
}

fn assert_rim_binding(session: &EditorSession, original: &Design, offset: usize) {
    let design = &session.design;
    let rim = 2 + offset;
    let upper = 3 + offset;
    assert_eq!(design.tier_ids[rim], original.tier_ids[2]);
    assert_eq!(design.tier_ids[upper], original.tier_ids[3]);
    assert_eq!(design.tiers[rim], original.tiers[2]);
    assert_eq!(design.tiers[upper], original.tiers[3]);
    assert_eq!(
        design.tiers[upper].meet_target_indices(&design.tiers),
        [rim]
    );
}

fn assert_replay(session: &mut EditorSession, original: &Design, offset: usize) {
    assert_rim_binding(session, original, offset);
    let after = session.design.clone();
    session.undo().unwrap().unwrap();
    assert_eq!(&session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert_rim_binding(session, original, 0);
    assert!(!session.history.can_undo());
    session.redo().unwrap().unwrap();
    assert_eq!(session.design, after);
    assert_eq!(session.design.tier_ids, after.tier_ids);
    assert_rim_binding(session, original, offset);
}

#[test]
fn a_series_cannot_capture_another_tiers_girdle_synonym() {
    for linked in [false, true] {
        let mut session = session_meeting_rim();
        let original = session.design.clone();
        let series = if linked {
            session.generate_step_series_linked("G", "40", "2", 2, "0 12", "")
        } else {
            session.generate_step_series("G", "40", "2", 2, "0 12", "")
        }
        .unwrap();
        assert_eq!(&tier_names(&session)[series.start_index..], &["G2", "G3"]);
        assert_replay(&mut session, &original, 0);
    }
}

#[test]
fn a_series_keeps_an_imported_compound_partially_unresolved() {
    let mut session = session_meeting_rim();
    session.design.tiers[1].imported_meet = Some(named(&["Step1-G1"]));
    let original = session.design.clone();
    let check = |design: &Design| {
        assert_eq!(design.tiers[1].imported_meet, Some(named(&["Step1-G1"])));
        assert_eq!(
            MeetNameResolver::new(&design.meet_tier_inputs()).resolve_token("Step1-G1"),
            TokenResolution::Partial(vec![2])
        );
    };
    check(&original);
    session
        .generate_step_series("Step", "40", "2", 2, "0 12", "")
        .unwrap();
    assert_eq!(&tier_names(&session)[4..], &["Step2", "Step3"]);
    check(&session.design);
    assert_replay(&mut session, &original, 0);
    check(&session.design);
}

#[test]
fn a_copy_cannot_capture_an_unrelated_live_or_stored_meet() {
    let mut session = session_meeting_rim();
    session.design.tiers[0].name = "G".into();
    let original = session.design.clone();
    let mirror = session.mirror_tier_to_other_block(0, "1").unwrap().unwrap();
    assert_eq!(mirror.kept_meets, [] as [String; 0]);
    assert_eq!(mirror.label, "G12");
    assert_replay(&mut session, &original, 0);

    let mut session = session_meeting_rim();
    session.design.tiers[1].imported_meet = Some(named(&["C1 (2)"]));
    let original = session.design.clone();
    let copy = session.duplicate_tier(0).unwrap().unwrap();
    assert_eq!(copy.duplicate_label, "C1 (3)");
    assert_eq!(session.design.tier_ids[2], original.tier_ids[1]);
    assert_eq!(
        session.design.tiers[2].imported_meet,
        Some(named(&["C1 (2)"]))
    );
    assert_eq!(
        MeetNameResolver::new(&session.design.meet_tier_inputs()).resolve_token("C1 (2)"),
        TokenResolution::Unresolved
    );
    assert_replay(&mut session, &original, 1);
}

#[test]
fn a_first_girdle_that_would_bind_a_missing_meet_is_refused_without_an_edit() {
    for imported in [false, true] {
        let mut session = session_with_two_tiers();
        let meet = named(&["G1"]);
        if imported {
            session.design.tiers[0].imported_meet = Some(meet);
        } else {
            session.design.tiers[0].constraint = meet;
        }
        session.set_tier_angle_from_text(1, "43").unwrap();
        session.undo().unwrap().unwrap();
        session.multi_selected.insert(1);
        seed_pending_notice(&mut session);
        let before = session_state(&session);
        let reason = MeetPlanError::Binding {
            index: 0,
            token: "G1".into(),
        };
        let ladder = [
            tier("Band1", 88.0, MeetConstraint::MeetExisting),
            tier("Band2", 90.0, MeetConstraint::MeetExisting),
        ];
        assert_eq!(
            check_generated_insertion(&session.design, 2, &ladder),
            Err(reason.clone())
        );
        let message = session
            .generate_step_series("Band", "88", "2", 2, "0 12", "")
            .unwrap_err();
        assert_eq!(message, reason.to_string());
        assert_eq!(session_state(&session), before);
        let linked = session
            .generate_step_series_linked("Band", "88", "2", 2, "0 12", "")
            .unwrap_err();
        assert_eq!(linked, reason.to_string());
        assert_eq!(session_state(&session), before);
        session.redo().unwrap().unwrap();
        assert_eq!(session.design.tiers[1].angle_deg, -43.0);
    }
}

#[test]
fn a_literal_hyphenated_name_does_not_reserve_separate_components() {
    let mut session = session_with_two_tiers();
    session.design.tiers[0].name = "Step1-G1".into();
    session.design.tiers[1].imported_meet = Some(named(&["Step1-G1"]));
    session
        .generate_step_series("Step", "40", "2", 2, "0 12", "")
        .unwrap();
    assert_eq!(&tier_names(&session)[2..], &["Step1", "Step2"]);
    assert_eq!(
        MeetNameResolver::new(&session.design.meet_tier_inputs()).resolve_token("Step1-G1"),
        TokenResolution::Tiers(vec![0])
    );
}

#[test]
fn a_plain_first_girdle_needs_no_named_meet_rewrites() {
    let mut session = session_with_two_tiers();
    let before = session.design.clone();
    session
        .generate_step_series("Band", "90", "0", 1, "0 12", "")
        .unwrap();
    assert_eq!(tier_names(&session), ["C1", "P1", "Band1"]);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, before);
}
