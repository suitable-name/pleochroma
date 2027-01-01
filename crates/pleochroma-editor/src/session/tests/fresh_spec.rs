//! [`EditorSession::try_from_spec`] and [`EditorSession::from_spec`] on usable and unusable specs.

use super::*;

fn spec(gear_teeth: i32, symmetry_order: u32) -> FreshDesignSpec {
    let mut spec = fresh_spec();
    spec.gear_teeth = gear_teeth;
    spec.symmetry_order = symmetry_order;
    spec
}

#[test]
fn try_from_spec_builds_a_usable_spec_and_names_the_reason_for_an_unusable_one() {
    let session = EditorSession::try_from_spec(spec(96, 8)).expect("a usable spec");
    assert_eq!(session.design.meta.gear_teeth, 96);
    assert!(!session.history.can_undo());
    assert!(matches!(
        EditorSession::try_from_spec(spec(0, 8)),
        Err(FreshDesignError::NoGearTeeth)
    ));
    assert!(matches!(
        EditorSession::try_from_spec(spec(96, 0)),
        Err(FreshDesignError::NoSymmetryOrder)
    ));
}

#[test]
fn an_unusable_preform_is_refused_before_any_template_is_seeded() {
    let mut invalid = fresh_spec();
    invalid.preform.half_width = 0.0;
    assert!(matches!(
        EditorSession::try_from_spec(invalid.clone()),
        Err(FreshDesignError::BadPreform)
    ));
    assert!(matches!(
        EditorSession::try_from_template(invalid, 1),
        Err(FreshDesignError::BadPreform)
    ));
}

#[test]
fn try_from_template_starts_clean_and_installs_a_created_design_as_unsaved() {
    let template = EditorSession::try_from_template(fresh_spec(), 1).unwrap();
    assert_eq!(
        template.design.tiers,
        pleochroma_cut_core::templates::TEMPLATES[0].tiers()
    );
    assert_eq!(template.current_generation(), 0);
    assert!(!template.is_dirty());
    assert!(!template.history().can_undo());
    let created = template.created_by_user();
    assert!(created.is_dirty());
    assert_eq!(created.current_generation(), 0);
    let mut session = EditorSession::fresh();
    session.replace_with(created);
    assert_eq!(session.current_generation(), 1);
    assert!(session.is_dirty());
    let loaded = EditorSession::try_from_template(fresh_spec(), 0).unwrap();
    session.replace_with(loaded);
    assert_eq!(
        session.design.tiers,
        [] as [pleochroma_cut_core::ConstraintTier; 0]
    );
    assert_eq!(session.current_generation(), 2);
    assert!(!session.is_dirty());
}

#[test]
fn from_spec_builds_what_try_from_spec_builds() {
    let built = EditorSession::from_spec(spec(80, 4));
    let tried = EditorSession::try_from_spec(spec(80, 4)).expect("a usable spec");
    assert_eq!(built.design.meta.gear_teeth, tried.design.meta.gear_teeth);
    assert_eq!(
        built.design.meta.symmetry_order,
        tried.design.meta.symmetry_order
    );
    assert_eq!(built.design.tiers, tried.design.tiers);
}

#[test]
fn template_tiers_answers_none_for_every_index_outside_the_table_without_overflowing() {
    for index in [i32::MIN, i32::MIN + 1, -1, 0, i32::MAX] {
        assert!(template_tiers(index).is_none(), "index {index}");
    }
    assert!(template_tiers(1).is_some());
}
