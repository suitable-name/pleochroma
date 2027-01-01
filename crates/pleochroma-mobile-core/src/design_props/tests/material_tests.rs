use super::*;

// --- materials ---------------------------------------------------------------------------

#[test]
fn material_rows_list_diamond_with_its_optics() {
    let state = state();
    let rows = material_rows(&state, "");
    let diamond = rows
        .iter()
        .find(|row| row.name == "Diamond")
        .expect("Diamond is built in");
    let ri: f32 = diamond.ri_text.parse().expect("the index is a number");
    assert!((2.40..2.43).contains(&ri), "Diamond's index reads {ri}");
    assert_eq!(diamond.sg_text, "3.52");
    assert_eq!(diamond.dispersion_text, "0.044", "the B-G figure");
    assert!(!diamond.is_custom);
    let detail = diamond.detail_text();
    assert!(detail.starts_with("RI "), "{detail}");
    assert!(detail.contains("Dispersion 0.044"), "{detail}");
    assert!(detail.ends_with("SG 3.52"), "{detail}");

    let names: Vec<String> = rows
        .iter()
        .map(|row| row.name.to_ascii_lowercase())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "built-ins are listed alphabetically");
}

#[test]
fn material_search_ignores_case_and_padding() {
    let state = state();
    let rows = material_rows(&state, "  SAPP ");
    assert_ne!(rows.len(), 0);
    assert!(
        rows.iter()
            .all(|row| row.name.to_lowercase().contains("sapp"))
    );
    assert_eq!(material_rows(&state, "zzzz-no-such-gem").len(), 0);
}

#[test]
fn picking_a_material_is_one_undoable_edit() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(
        state.session.design.material.name.as_deref(),
        Some("Diamond")
    );

    assert_eq!(select_material(&mut state, " sapphire "), Ok(true));
    assert_eq!(
        state.session.design.material.name.as_deref(),
        Some("Sapphire")
    );
    assert_eq!(state.settings.material_name, "Sapphire");
    let rows = material_rows(&state, "sapphire");
    assert!(rows.iter().any(|row| row.is_selected));

    assert_eq!(select_material(&mut state, "Sapphire"), Ok(false));
    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(
        state.session.design.material.name.as_deref(),
        Some("Diamond")
    );
}

#[test]
fn an_unknown_material_is_refused() {
    let mut state = state();
    let error = select_material(&mut state, "Unobtainium").expect_err("not in the library");
    assert!(error.contains("Unobtainium"), "{error}");
}

/// The phone's typed index reaches the resolved stone as Quartz's curve moved to it.
#[test]
fn a_typed_index_on_the_phone_keeps_the_species_dispersion() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(select_material(&mut state, "Quartz"), Ok(true));
    assert_eq!(set_refractive_index_override(&mut state, "1.66"), Ok(true));
    let stone = pleochroma_editor::material_lookup::design_stone_material(
        &state.session.design,
        &state.props.custom_materials,
    )
    .expect("resolves");
    let curve = stone.rendered(7.0).dispersion;
    let own = pleochroma::optics::materials::GemMaterial::by_name("Quartz")
        .expect("Quartz")
        .dispersion;
    let shift = 1.66 - f64::from(own.evaluate(589.3));
    for nm in [420.0_f32, 589.3, 620.0] {
        let error = f64::from(curve.evaluate(nm)) - (f64::from(own.evaluate(nm)) + shift);
        assert!(error.abs() < 2e-6, "{nm} nm: {error:e}");
    }
}

#[test]
fn the_refractive_index_override_is_validated_and_clearable() {
    let mut state = state();
    state.session = template_session(0);
    assert!(set_refractive_index_override(&mut state, "1.0").is_err());
    assert!(set_refractive_index_override(&mut state, "abc").is_err());
    assert_eq!(set_refractive_index_override(&mut state, "1.76"), Ok(true));
    assert_eq!(
        state.session.design.material.refractive_index_override,
        Some(1.76)
    );
    assert_eq!(set_refractive_index_override(&mut state, "1.76"), Ok(false));
    assert_eq!(set_refractive_index_override(&mut state, " "), Ok(true));
    assert_eq!(
        state.session.design.material.refractive_index_override,
        None
    );
}

#[test]
fn the_custom_material_form_keeps_its_ten_generic_colors() {
    let names = body_color_names();
    assert_eq!(names.len(), 10);
    assert_eq!(names[0], "Material Default");
}
