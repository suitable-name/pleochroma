use super::*;

/// The picker position of the last row called `label` (a generic preset follows the variants of
/// the same name, so the last one is the preset).
fn color_row(state: &AppState, label: &str) -> i32 {
    let position = color_rows(state)
        .iter()
        .rposition(|row| row.label == label)
        .expect("the picker lists that color");
    i32::try_from(position).expect("a handful of rows")
}

/// The triple of the generic preset called `label`.
fn preset_rgb(label: &str) -> [f32; 3] {
    BODY_COLOR_PRESETS
        .iter()
        .find(|preset| preset.label == label)
        .expect("a generic preset of that name")
        .absorption_rgb
}

#[test]
fn the_body_color_is_an_undoable_choice() {
    let mut state = state();
    state.session = template_session(0);
    let rows = color_rows(&state);
    assert_eq!(rows[0].label, "Material Default");
    assert!(rows[0].is_selected);
    assert_eq!(rows.iter().filter(|row| row.is_selected).count(), 1);
    assert!(
        rows.iter().all(|row| row.label != CUSTOM_VARIANT_LABEL),
        "a design with no color of its own has no Custom Color row to keep"
    );

    let red = color_row(&state, "Red");
    assert_eq!(set_color_entry(&mut state, red), Ok(true));
    let material = &state.session.design.material;
    assert_eq!(material.body_color_override, Some(preset_rgb("Red")));
    assert_eq!(material.color_variant_override, None);
    assert!(
        color_rows(&state)
            .iter()
            .any(|row| row.label == "Red" && row.is_selected)
    );
    assert_eq!(stone_view(&state).color_label, "Red");

    assert!(set_color_entry(&mut state, 1000).is_err());
    assert!(set_color_entry(&mut state, -1).is_err());
    assert_eq!(set_color_entry(&mut state, 0), Ok(true));
    assert!(state.session.design.material.body_color_override.is_none());

    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(
        state.session.design.material.body_color_override,
        Some(preset_rgb("Red"))
    );
}

/// A Sapphire design (a pleochroic host) on the phone.
fn sapphire_state() -> AppState {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(select_material(&mut state, "Sapphire"), Ok(true));
    state
}

/// The built-in variants of Sapphire the picker lists: the data file's entries the host accepts.
fn sapphire_variants() -> Vec<ColorVariant> {
    let host = GemMaterial::sapphire();
    built_in_variants("Sapphire")
        .into_iter()
        .filter(|variant| !matches!(variant.provenance, VariantProvenance::MaterialDefault))
        .filter(|variant| variant.validate_for(&host).is_ok())
        .collect()
}

/// A color variant as another device would have saved it into the design file: not one of
/// Sapphire's built-in keys, with a per-axis (uniaxial) tensor the host accepts.
fn carried_choice() -> VariantChoice {
    VariantChoice {
        key: "user.0001".to_owned(),
        label: "Test Pink".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(550.0, 40.0, 0.35)],
            vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    }
}

#[test]
fn a_pleochroic_material_lists_its_variants_and_no_generic_colors() {
    let state = sapphire_state();
    let variants = sapphire_variants();
    assert!(!variants.is_empty(), "Sapphire ships color variants");
    let labels: Vec<String> = color_rows(&state)
        .into_iter()
        .map(|row| row.label)
        .collect();
    let mut expected = vec!["Material Default".to_owned()];
    expected.extend(variants.iter().map(|variant| variant.label.clone()));
    assert_eq!(
        labels, expected,
        "the material's own color and its variants: no generic one-color preset (it would drop \
         the pleochroism) and no Custom Color row"
    );
}

#[test]
fn picking_a_variant_copies_it_into_the_design_and_keeps_the_hosts_pleochroism() {
    let mut state = sapphire_state();
    let variant = sapphire_variants()
        .into_iter()
        .next()
        .expect("Sapphire ships color variants");
    let row = color_row(&state, &variant.label);

    assert_eq!(set_color_entry(&mut state, row), Ok(true));
    let material = state.session.design.material.clone();
    assert_eq!(
        material.color_variant_override,
        Some(VariantChoice::from_variant(&variant))
    );
    assert_eq!(material.body_color_override, None);
    assert_eq!(material.body_color_bands_override, None);
    // The resolved stone: the variant's tensor on the host, every other property the host's own.
    let resolved = material.apply_overrides(GemMaterial::sapphire());
    assert_eq!(resolved.absorption, variant.absorption);
    assert_eq!(resolved.absorption_unit, variant.unit);
    assert_eq!(resolved.dispersion, GemMaterial::sapphire().dispersion);
    // The picker and the Stone tab show it, and picking it again changes nothing.
    assert!(
        color_rows(&state)
            .iter()
            .any(|shown| shown.label == variant.label && shown.is_selected)
    );
    assert_eq!(stone_view(&state).color_label, variant.label);
    assert_eq!(set_color_entry(&mut state, row), Ok(false));

    // The design file carries the variant, so a phone opens a desktop design as it was saved.
    let text = design_to_string(&state.session.design, None, &DesignExtras::default())
        .expect("the design encodes");
    let loaded = design_from_str(&text).expect("the design reads back");
    assert_eq!(
        loaded.design.material.color_variant_override,
        state.session.design.material.color_variant_override
    );

    // `Material Default` clears it, and Undo brings it back.
    assert_eq!(set_color_entry(&mut state, 0), Ok(true));
    assert_eq!(state.session.design.material.color_variant_override, None);
    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(state.session.design.material, material);

    // A variant belongs to its material: another material drops it.
    assert_eq!(select_material(&mut state, "Diamond"), Ok(true));
    assert_eq!(state.session.design.material.color_variant_override, None);
}

#[test]
fn a_variant_the_design_file_carries_is_listed_by_its_own_name() {
    let mut state = sapphire_state();
    let carried = carried_choice();
    state.session.design.material = state
        .session
        .design
        .material
        .clone()
        .with_color_variant(Some(carried.clone()));

    let rows = color_rows(&state);
    let mut expected = vec!["Material Default".to_owned()];
    expected.extend(
        sapphire_variants()
            .iter()
            .map(|variant| variant.label.clone()),
    );
    expected.push(carried.label.clone());
    assert_eq!(
        rows.iter().map(|row| row.label.clone()).collect::<Vec<_>>(),
        expected,
        "the built-in variants, then the one the file carries; not shown as a Custom Color"
    );
    assert!(
        rows.iter()
            .any(|row| row.label == carried.label && row.is_selected)
    );
    assert_eq!(stone_view(&state).color_label, carried.label);
    let own = color_row(&state, &carried.label);
    assert_eq!(set_color_entry(&mut state, own), Ok(false));
    assert_eq!(
        state.session.design.material.color_variant_override,
        Some(carried.clone())
    );

    // Picking a built-in variant replaces it, and it is no longer listed.
    let builtin = sapphire_variants()
        .into_iter()
        .next()
        .expect("Sapphire ships color variants");
    let row = color_row(&state, &builtin.label);
    assert_eq!(set_color_entry(&mut state, row), Ok(true));
    assert!(
        color_rows(&state)
            .iter()
            .all(|shown| shown.label != carried.label)
    );
}

#[test]
fn a_custom_color_stays_as_saved_and_is_listed_as_custom_color() {
    let mut state = sapphire_state();
    let designs = [
        // The L*C*h editor's N-band color.
        state.session.design.material.clone().with_body_color_bands(
            Some([0.2, 0.4, 2.8]),
            Some(vec![[520.0, 40.0, 0.25]]),
            Some(1.0),
        ),
        // A per-axis color made in the Custom editor.
        state
            .session
            .design
            .material
            .clone()
            .with_color_variant(Some(VariantChoice {
                key: CUSTOM_VARIANT_KEY.to_owned(),
                label: CUSTOM_VARIANT_LABEL.to_owned(),
                ..carried_choice()
            })),
    ];
    for material in designs {
        state.session.design.material = material.clone();
        let rows = color_rows(&state);
        let last = rows.last().expect("the picker has rows");
        assert_eq!(last.label, "Custom Color");
        assert!(last.is_selected);
        assert!(last.detail.contains("desktop"), "{}", last.detail);
        assert_eq!(rows.iter().filter(|row| row.is_selected).count(), 1);
        assert_eq!(stone_view(&state).color_label, "Custom Color");

        // There is no editor: picking the row keeps the color exactly as it is.
        let custom = i32::try_from(rows.len() - 1).expect("a handful of rows");
        assert_eq!(set_color_entry(&mut state, custom), Ok(false));
        assert_eq!(state.session.design.material, material);
    }

    // A named color replaces it, and the row goes with it.
    let variant = sapphire_variants()
        .into_iter()
        .next()
        .expect("Sapphire ships color variants");
    let row = color_row(&state, &variant.label);
    assert_eq!(set_color_entry(&mut state, row), Ok(true));
    assert!(
        color_rows(&state)
            .iter()
            .all(|shown| shown.label != "Custom Color")
    );
}

#[test]
fn a_single_color_on_a_pleochroic_material_reads_as_legacy() {
    let mut state = sapphire_state();
    state.session.design.material.body_color_override = Some(preset_rgb("Blue"));
    let legacy = "Legacy: Blue (No Pleochroism)";
    assert_eq!(stone_view(&state).color_label, legacy);
    let rows = color_rows(&state);
    assert!(
        rows.iter()
            .any(|row| row.label == legacy && row.is_selected),
        "the picker shows the saved color as it is"
    );
    assert!(rows.iter().all(|row| row.label != "Custom Color"));
}

#[test]
fn a_variant_the_host_does_not_accept_reads_as_custom_color_in_the_tab_and_the_picker() {
    let mut state = state();
    state.session = template_session(0);
    let variant = sapphire_variants()
        .into_iter()
        .find(|variant| variant.absorption.is_pleochroic)
        .expect("Sapphire ships a pleochroic variant");
    // Diamond is a one-color host: a file that carries a Sapphire variant cannot list it.
    state.session.design.material = state
        .session
        .design
        .material
        .clone()
        .with_color_variant(Some(VariantChoice::from_variant(&variant)));
    assert_eq!(stone_view(&state).color_label, CUSTOM_VARIANT_LABEL);
    let rows = color_rows(&state);
    let shown: Vec<&ColorRow> = rows.iter().filter(|row| row.is_selected).collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(
        shown[0].label, CUSTOM_VARIANT_LABEL,
        "the picker and the tab name the same row"
    );
}

#[test]
fn a_design_with_no_material_name_gets_the_plain_list_and_no_variant() {
    let mut state = state();
    state.session = template_session(0);
    state.session.design.material.name = None;
    let rows = color_rows(&state);
    assert_eq!(
        rows.len(),
        1 + BODY_COLOR_PRESETS.len(),
        "Material Default and the nine presets: no variant of a guessed material"
    );
    assert_eq!(rows[0].label, "Material Default");
    let red = color_row(&state, "Red");
    assert_eq!(set_color_entry(&mut state, red), Ok(true));
    assert_eq!(
        state.session.design.material.body_color_override,
        Some(preset_rgb("Red"))
    );
    assert_eq!(stone_view(&state).color_label, "Red");

    // A variant the file carries on such a design is not listed under its name either.
    state.session.design.material = state
        .session
        .design
        .material
        .clone()
        .with_color_variant(Some(carried_choice()));
    assert_eq!(stone_view(&state).color_label, CUSTOM_VARIANT_LABEL);
    assert!(
        color_rows(&state)
            .iter()
            .all(|row| row.label != carried_choice().label)
    );
}

/// A solved two-zone pattern, to stand for the stone's own `color_pattern_override`.
fn solved_pattern() -> ColorPattern {
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[520.0, 40.0, 0.25]]);
    }
    pattern
}

#[test]
fn a_body_color_replaces_a_pattern() {
    let mut state = state();
    state.session = template_session(0);
    state.session.design.material.color_pattern_override = Some(solved_pattern());

    let blue = color_row(&state, "Blue");
    assert_eq!(set_color_entry(&mut state, blue), Ok(true));
    let material = &state.session.design.material;
    assert_eq!(material.color_pattern_override, None);
    assert_eq!(material.body_color_override, Some(preset_rgb("Blue")));

    // `Material Default` clears the pattern too, even when no triple is set.
    state.session.design.material.color_pattern_override = Some(solved_pattern());
    state.session.design.material.body_color_override = None;
    assert_eq!(set_color_entry(&mut state, 0), Ok(true));
    assert_eq!(state.session.design.material.color_pattern_override, None);
}

#[test]
fn a_variant_replaces_a_pattern() {
    let mut state = sapphire_state();
    state.session.design.material.color_pattern_override = Some(solved_pattern());
    let variant = sapphire_variants()
        .into_iter()
        .next()
        .expect("Sapphire ships color variants");

    let row = color_row(&state, &variant.label);
    assert_eq!(set_color_entry(&mut state, row), Ok(true));
    let material = &state.session.design.material;
    assert_eq!(material.color_pattern_override, None);
    assert_eq!(
        material.color_variant_override,
        Some(VariantChoice::from_variant(&variant))
    );
}

#[test]
fn a_patterned_stone_on_an_unzoned_material_is_recolorable() {
    let mut state = state();
    state.session = template_session(0);
    assert!(body_color_available(&state));
    state.session.design.material.color_pattern_override = Some(solved_pattern());
    assert!(body_color_available(&state));
}

#[test]
fn a_zoned_material_without_a_pattern_is_not() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(select_material(&mut state, "Ametrine"), Ok(true));
    assert_eq!(state.session.design.material.color_pattern_override, None);
    assert!(!body_color_available(&state));
    let error = set_color_entry(&mut state, 0).expect_err("the zones own the color");
    assert!(error.contains("zones"), "{error}");

    // A pattern on the stone is what a pick replaces, so the picker opens up. A zoned
    // material ignores a plain color, so `Material Default`, which restores the zones, is the
    // one choice it lists.
    state.session.design.material.color_pattern_override = Some(solved_pattern());
    assert!(body_color_available(&state));
    let rows = color_rows(&state);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "Material Default");
    assert_eq!(set_color_entry(&mut state, 0), Ok(true));
    assert_eq!(state.session.design.material.color_pattern_override, None);
}

#[test]
fn the_body_color_swatch_follows_the_picked_color() {
    let mut state = state();
    state.session = template_session(0);
    let red = color_row(&state, "Red");
    assert_eq!(set_color_entry(&mut state, red), Ok(true));
    let swatch = body_color_swatch(&state).expect("a generic color has a swatch");
    assert!(
        swatch[0] > swatch[2],
        "Red reads redder than blue: {swatch:?}"
    );
    let blue = color_row(&state, "Blue");
    assert_eq!(set_color_entry(&mut state, blue), Ok(true));
    let other = body_color_swatch(&state).expect("a generic color has a swatch");
    assert_ne!(swatch, other);
    assert!(other[2] > other[0], "Blue reads bluer than red: {other:?}");
}
