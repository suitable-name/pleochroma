//! Tier relations driven by another tier: the edit plans, refusals and placeholder angles.

use super::*;

#[test]
fn a_changed_relation_and_a_renamed_tier_apply_as_one_edit() {
    let mut session = driven_session();
    let before = session.design.clone();
    let design = &session.design;
    let placeholder = relation_placeholder_angle_deg(design, 1, "=C1 + 3", "Main");
    let fields = crate::loading::TierFormFields {
        angle: "=C1 + 3",
        constraint_kind: 2,
        constraint_text: "0.65",
        name: "Main",
        indices: "0, 24",
        gear_teeth_abs: design.meta.gear_teeth_abs(),
        imported_meet: None,
        original_notes: None,
        other_tier_names: vec!["C1".to_owned(), "P1".to_owned()],
    };
    let (tier, relation) = crate::loading::parse_tier_form_with_relation(fields, placeholder)
        .expect("the form parses");
    let tier = as_stored(design, 1, tier);
    let (at, edit) = plan_tier_save(design, 1, tier, relation.as_deref(), None, None)
        .expect("the plan is built")
        .expect("the form changes the tier");
    assert_eq!(at, 1);
    assert!(
        matches!(
            &edit,
            Edit::Batch(steps)
                if steps.last().is_some_and(|step| matches!(
                    step,
                    Edit::SetTierRelation { index: 1, relation: Some(_) }
                ))
        ),
        "{edit:?}"
    );
    session.try_apply(edit).unwrap();
    assert_eq!(session.design.tiers[1].name, "Main");
    assert_eq!(session.design.tiers[1].angle_deg, 33.0);
    assert_eq!(session.design.relation_text(1).as_deref(), Some("C1 + 3"));
    session.undo().unwrap();
    assert_eq!(session.design, before);
}

#[test]
fn a_plain_angle_on_a_driven_tier_is_refused_at_the_angle_field() {
    let mut session = driven_session();
    let before = session.design.clone();
    let error = save_angle_form(&mut session, 1, "40").expect_err("C2 follows a relation");
    assert!(
        matches!(&error, TierSaveError::Session(SessionEditError::Driven(_))),
        "{error:?}"
    );
    let (message, field) = tier_save_error_text_and_field(&error);
    assert_eq!(field, "angle");
    assert!(message.contains("follows a relation"), "{message}");
    assert_eq!(session.design, before);
}

#[test]
fn a_new_tiers_relation_placeholder_takes_the_side_of_the_first_tier_it_reads() {
    let session = driven_session();
    let design = &session.design;
    assert_eq!(
        relation_placeholder_angle_deg(design, -1, "=P1 - 2", ""),
        -39.0
    );
    assert_eq!(
        relation_placeholder_angle_deg(design, -1, "=C1 + 2", ""),
        32.0
    );
    assert_eq!(
        relation_placeholder_angle_deg(design, -1, "=Q9", "P4"),
        -45.0
    );
    assert_eq!(
        relation_placeholder_angle_deg(design, -1, "=Q9", "C4"),
        45.0
    );
    assert_eq!(
        relation_placeholder_angle_deg(design, 1, "=C1 + 4", "C2"),
        32.0
    );
    assert!(!is_relation_text("41.5+0.3"));
    assert!(is_relation_text("  =P1-2"));
}
