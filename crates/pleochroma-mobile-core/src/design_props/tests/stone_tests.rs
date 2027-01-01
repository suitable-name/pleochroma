use super::*;

// --- stone -------------------------------------------------------------------------------

#[test]
fn the_stone_width_sets_clears_and_validates() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(stone_view(&state).width_text, "");

    assert_eq!(set_stone_width(&mut state, "6.5+0.25"), Ok(true));
    assert_eq!(state.session.design.girdle_diameter_mm, Some(6.75));
    assert_eq!(stone_view(&state).width_text, "6.75");
    assert_eq!(set_stone_width(&mut state, "6.75"), Ok(false));
    assert!(set_stone_width(&mut state, "0").is_err());
    assert!(set_stone_width(&mut state, "abc").is_err());
    assert!(set_stone_width(&mut state, "5000").is_err());

    assert_eq!(set_stone_width(&mut state, ""), Ok(true));
    assert_eq!(state.session.design.girdle_diameter_mm, None);
    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(state.session.design.girdle_diameter_mm, Some(6.75));
}

#[test]
fn the_stone_effects_are_undoable_design_edits() {
    let mut state = state();
    state.session = template_session(0);
    assert!(state.session.design.render_effects.is_default());

    assert_eq!(set_inclusion_haze(&mut state, 0.5), Ok(true));
    let sigma_s = state.session.design.render_effects.inclusion_sigma_s;
    assert!(
        (sigma_s - 0.5).abs() < 1e-9,
        "2 * 0.5^2 is 0.5, got {sigma_s}"
    );
    let position = stone_view(&state).haze_position;
    assert!((position - 0.5).abs() < 1e-5, "{position}");
    assert!((inclusion_scale::position_to_sigma_s(position) - 0.5).abs() < 1e-5);

    assert_eq!(set_frosted_girdle(&mut state, true), Ok(true));
    assert_eq!(set_frosted_girdle(&mut state, true), Ok(false));
    assert!(stone_view(&state).frosted);

    assert_eq!(set_edge_rounding(&mut state, 1.0), Ok(true));
    let radius = state.session.design.render_effects.edge_rounding_radius;
    assert!(
        (radius - 0.03).abs() < 1e-9,
        "clamped to the ceiling, got {radius}"
    );

    // The template's Diamond has no crystal axis: the editor's refusal, and no edit.
    assert_eq!(
        set_crystal_axis(&mut state, true, 100.0, 400.0),
        Err(concat!("This material has no crystal axis to orient", ".").to_owned())
    );
    state.session.design.material.name = Some("Sapphire".to_owned());
    assert_eq!(set_crystal_axis(&mut state, true, 100.0, 400.0), Ok(true));
    let effects = state.session.design.render_effects;
    assert!(effects.c_axis_override_enabled);
    assert_eq!(effects.c_axis_tilt_deg, 90.0);
    assert_eq!(effects.c_axis_azimuth_deg, 360.0);

    undo_all(&mut state);
    assert!(state.session.design.render_effects.is_default());
}

#[test]
fn the_stone_view_describes_the_material() {
    let mut state = state();
    let view = stone_view(&state);
    assert_eq!(view.material_title, "Not Set");

    state.session = template_session(0);
    let view = stone_view(&state);
    assert_eq!(view.material_title, "Diamond");
    assert!(
        view.material_detail.contains("SG 3.52"),
        "{}",
        view.material_detail
    );
    assert!(view.effective_ri_text.starts_with("Effective RI "));
    assert_eq!(view.color_label, "Material Default");
    assert!(view.color_enabled);
    assert!(
        !view.axis_available,
        "diamond is isotropic: no crystal axis"
    );

    assert_eq!(select_material(&mut state, "Quartz"), Ok(true));
    assert!(stone_view(&state).axis_available);
}
