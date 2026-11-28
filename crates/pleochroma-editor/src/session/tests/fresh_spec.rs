//! [`EditorSession::try_from_spec`] and [`EditorSession::from_spec`] on usable and unusable specs.

use super::*;

fn spec(gear_teeth: i32, symmetry_order: u32) -> FreshDesignSpec {
    FreshDesignSpec {
        gear_teeth,
        symmetry_order,
        mirror: true,
        material: pleochroma_cut_core::MaterialSelection::none(),
        preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
    }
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
