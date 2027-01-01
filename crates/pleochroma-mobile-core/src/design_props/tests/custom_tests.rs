use super::*;

// --- custom materials --------------------------------------------------------------------

#[test]
fn a_custom_material_with_a_refractive_index_of_one_is_refused() {
    let form = CustomMaterialInput {
        name: "Glass X".to_owned(),
        ri: "1.0".to_owned(),
        ..CustomMaterialInput::default()
    };
    let error = custom_material_from_form(&form).expect_err("an index of 1.0 is not a gem");
    assert!(error.contains("between"), "{error}");
}

#[test]
fn a_custom_material_is_added_and_becomes_the_designs_material() {
    let mut state = state();
    state.session = template_session(0);
    let form = CustomMaterialInput {
        name: " Glass X ".to_owned(),
        ri: "1.62".to_owned(),
        specific_gravity: "2.5".to_owned(),
        ..CustomMaterialInput::default()
    };
    assert_eq!(add_custom_material(&mut state, &form), Ok(true));
    assert!(state.props.find_custom("glass x").is_some());
    assert_eq!(
        state.session.design.material.name.as_deref(),
        Some("Glass X")
    );
    assert_eq!(state.settings.material_name, "Glass X");

    let rows = material_rows(&state, "glass x");
    let row = rows
        .iter()
        .find(|row| row.is_custom)
        .expect("the custom material is listed");
    assert!(row.is_selected);
    assert_eq!(row.sg_text, "2.50");
    assert_eq!(
        state.props.custom_specific_gravity(),
        vec![("Glass X".to_owned(), 2.5)]
    );
    let index = state
        .session
        .design
        .effective_refractive_index_with(&state.props.custom_materials);
    assert!((index - 1.62).abs() < 0.01, "the new index shows ({index})");

    undo_all(&mut state);
    assert_eq!(
        state.session.design.material.name.as_deref(),
        Some("Diamond")
    );
}

#[test]
fn a_custom_material_cannot_take_a_built_in_name() {
    let mut state = state();
    let form = CustomMaterialInput {
        name: "diamond".to_owned(),
        ri: "1.62".to_owned(),
        ..CustomMaterialInput::default()
    };
    let error = add_custom_material(&mut state, &form).expect_err("shadows a built-in");
    assert!(error.contains("built-in"), "{error}");
    assert_eq!(state.props.custom_materials.len(), 0);

    let shadow = GemMaterial::new_custom("Diamond", 1.5, 0.0, 0.0, [0.0; 3]);
    assert!(state.props.register_custom(shadow, None).is_err());
}

#[test]
fn registering_a_custom_material_twice_replaces_it() {
    let mut props = PropsState::default();
    props
        .register_custom(
            GemMaterial::new_custom("Zorbium", 1.5, 0.0, 0.0, [0.0; 3]),
            None,
        )
        .expect("registers");
    props
        .register_custom(
            GemMaterial::new_custom("ZORBIUM", 1.7, 0.0, 0.0, [0.0; 3]),
            None,
        )
        .expect("replaces");
    assert_eq!(props.custom_materials.len(), 1);
    assert_eq!(props.custom_materials[0].name, "ZORBIUM");
}
