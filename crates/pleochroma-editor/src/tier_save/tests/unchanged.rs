//! A form that describes the tier as it is plans no edit; every change beside it is planned.

use super::*;

/// Saves `angle` for `C2` and checks that the history, the generation and the relation stay.
fn nothing_made(session: &mut EditorSession, angle: &str) -> Result<(), TierSaveError> {
    let steps = session.history().len_undo();
    let generation = session.current_generation();
    let relation = session.design.tier_relation(1).cloned();
    let result = save_angle_form(session, 1, angle);
    assert_eq!(session.history().len_undo(), steps, "{angle}");
    assert_eq!(session.current_generation(), generation, "{angle}");
    assert_eq!(
        session.design.tier_relation(1),
        relation.as_ref(),
        "{angle}"
    );
    result.map(|planned| assert_eq!(planned, None, "{angle}"))
}

#[test]
fn a_form_that_describes_the_tier_as_it_is_plans_nothing() {
    let mut session = driven_session();
    for angle in ["=C1 + 2", "=C1+2", "32"] {
        assert_eq!(nothing_made(&mut session, angle), Ok(()));
    }
    let (at, edit) = save_angle_form(&mut session, 1, "=C1 + 4")
        .expect("the changed relation saves")
        .expect("a new relation is a change");
    assert_eq!(at, 1);
    assert!(
        matches!(edit, Edit::SetTierRelation { index: 1, .. }),
        "{edit:?}"
    );
    assert_eq!(session.design.tiers[1].angle_deg, 34.0);
    session.undo().unwrap().expect("one undo step");
    assert!(matches!(
        nothing_made(&mut session, "=C1 + 2)"),
        Err(TierSaveError::Session(_))
    ));

    session.clear_tier_relation(1).unwrap().expect("C2 was driven");
    assert_eq!(nothing_made(&mut session, "32"), Ok(()));
    let (_, edit) = save_angle_form(&mut session, 1, "33")
        .expect("a free tier takes an angle")
        .expect("a new angle is a change");
    assert!(
        matches!(edit, Edit::ModifyTier { index: 1, .. }),
        "{edit:?}"
    );
    assert!(
        save_angle_form(&mut session, 1, "=C1 + 2")
            .expect("the relation saves")
            .is_some()
    );
}

#[test]
fn a_new_or_a_changed_tier_is_always_planned() {
    let mut session = session_with_a_dependant();
    session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(6.5),
        })
        .unwrap();
    let design = &session.design;
    let stored = design.tiers[2].clone();
    let plan = |index: i32, tier: ConstraintTier, target: Option<TierTarget>| {
        plan_tier_save(design, index, tier, None, target, None)
    };
    let mut renamed = stored.clone();
    renamed.name = "N".to_owned();
    assert!(matches!(
        plan(-1, renamed, None),
        Ok(Some((3, Edit::AddTier { .. })))
    ));
    assert_eq!(plan(2, stored.clone(), None), Ok(None));
    assert!(matches!(
        plan(2, stored.clone(), Some(TierTarget::DepthMm(1.0))),
        Ok(Some((_, Edit::Batch(_))))
    ));
    let mut moved = stored.clone();
    moved.indices = vec![0.0, 24.0];
    assert!(matches!(
        plan(2, moved, None),
        Ok(Some((_, Edit::ModifyTier { .. })))
    ));
    assert!(!matches!(plan(9, stored, None), Ok(None)));

    let mut table_session = EditorSession::fresh();
    let mut table = tier_with_indices("T", 0.0, &[], MeetConstraint::ScaleReference(0.3));
    table_session
        .apply(Edit::AddTier {
            index: 0,
            tier: table.clone(),
        })
        .unwrap();
    table.angle_deg = -0.0;
    assert!(matches!(
        plan_tier_save(&table_session.design, 0, table, None, None, None),
        Ok(Some((_, Edit::ModifyTier { .. })))
    ));
}
