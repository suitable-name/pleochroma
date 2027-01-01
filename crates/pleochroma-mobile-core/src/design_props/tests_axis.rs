//! Tests of the Stone tab's Crystal Axis beyond the sliders: presets, "As Material", the Second
//! Axis, the material's default orientation and the orientation line.

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use pleochroma::optics::materials::{GemMaterial, OpticalCharacter};
use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_editor::EditorSession;
use pleochroma_formats::native::CustomMaterialSnapshot;

use super::*;
use crate::{
    app_state::AppState,
    design_state::{Installed, begin_solve, install, run_solve},
    platform::Platform,
    platform_mock::MockPlatform,
};

/// A state over the standard round brilliant template, with `material` as the design's material.
fn state_with(material: &str) -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    let mut state = AppState::new(platform);
    let template = &TEMPLATES[0];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    );
    state.session.design.material.name = Some(material.to_owned());
    state
}

fn labels(state: &AppState) -> Vec<String> {
    axis_preset_rows(state)
        .into_iter()
        .map(|row| row.label)
        .collect()
}

#[test]
fn the_presets_follow_the_materials_optics() {
    // An isotropic material has no axis: nothing to offer, nothing available.
    let diamond = state_with("Diamond");
    assert_eq!(
        axis_preset_rows(&diamond),
        [] as [crate::design_props::axis::AxisPresetRow; 0]
    );
    assert!(!stone_view(&diamond).axis_available);

    // A uniaxial material gets the three geometry presets and no color-named ones.
    assert_eq!(
        labels(&state_with("Sapphire")),
        ["Through the Table", "In the Table Plane", "Along the Width"]
    );

    // Tanzanite (trichroic) adds its two color-named presets.
    let tanzanite = labels(&state_with("Tanzanite"));
    assert_eq!(tanzanite.len(), 5);
    assert_eq!(tanzanite[3], "Best Blue Face-Up");
    assert_eq!(tanzanite[4], "Violet Face-Up");
}

#[test]
fn a_geometry_preset_turns_the_override_on_and_is_one_undo_step() {
    let mut state = state_with("Sapphire");
    assert_eq!(apply_axis_preset(&mut state, 0), Ok(true));
    let effects = state.session.design.render_effects;
    assert!(effects.c_axis_override_enabled);
    assert_eq!(effects.c_axis_tilt_deg, 0.0);

    assert_eq!(apply_axis_preset(&mut state, 1), Ok(true));
    let effects = state.session.design.render_effects;
    assert_eq!(
        (effects.c_axis_tilt_deg, effects.c_axis_azimuth_deg),
        (90.0, 0.0)
    );
    assert_eq!(apply_axis_preset(&mut state, 1), Ok(false), "already so");

    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(state.session.design.render_effects.c_axis_tilt_deg, 0.0);
}

#[test]
fn along_the_width_needs_a_solved_design() {
    let mut state = state_with("Sapphire");
    let error = apply_axis_preset(&mut state, 2).expect_err("the width is not known yet");
    assert!(error.contains("Solve the design"), "{error}");
    assert!(state.session.design.render_effects.is_default());
}

#[test]
fn a_color_named_preset_sets_both_axes() {
    let mut state = state_with("Tanzanite");
    assert_eq!(apply_axis_preset(&mut state, 3), Ok(true));
    let effects = state.session.design.render_effects;
    assert!(effects.c_axis_override_enabled);
    assert!(
        effects.c_axis_second_azimuth_deg.is_some(),
        "the Second Axis comes with the color"
    );
    assert!(stone_view(&state).axis_second_on);
}

/// The preset buttons and a tap on one share one calculation. Either one
/// working the presets out for itself leaves the document's count at 0 where 1 is expected
/// (today's code calculates twice).
#[test]
fn the_preset_buttons_and_a_tap_share_one_calculation() {
    let mut shown_first = state_with("Tanzanite");
    assert_eq!(labels(&shown_first).len(), 5);
    assert_eq!(shown_first.document.color_presets.computes(), 1);
    apply_axis_preset(&mut shown_first, 3).expect("applies");
    assert_eq!(shown_first.document.color_presets.computes(), 1);

    let mut tapped_first = state_with("Tanzanite");
    apply_axis_preset(&mut tapped_first, 3).expect("applies");
    assert_eq!(tapped_first.document.color_presets.computes(), 1);
    assert_eq!(labels(&tapped_first).len(), 5);
    assert_eq!(tapped_first.document.color_presets.computes(), 1);
}

#[test]
fn a_preset_that_does_not_exist_or_an_isotropic_material_is_refused() {
    let mut tanzanite = state_with("Tanzanite");
    assert!(apply_axis_preset(&mut tanzanite, 9).is_err());
    let mut diamond = state_with("Diamond");
    assert!(apply_axis_preset(&mut diamond, 0).is_err());
    assert!(diamond.session.design.render_effects.is_default());
}

#[test]
fn as_material_switches_the_override_off() {
    let mut state = state_with("Sapphire");
    assert_eq!(
        use_material_axis(&mut state),
        Ok(false),
        "already as material"
    );
    apply_axis_preset(&mut state, 1).expect("applies");
    assert_eq!(use_material_axis(&mut state), Ok(true));
    assert!(!state.session.design.render_effects.c_axis_override_enabled);
    assert!(!stone_view(&state).axis_on);
}

#[test]
fn the_second_axis_sets_clamps_and_clears() {
    let mut state = state_with("Tanzanite");
    assert!(stone_view(&state).axis_biaxial);
    assert!(!stone_view(&state_with("Sapphire")).axis_biaxial);

    assert_eq!(set_second_axis(&mut state, true, 400.0), Ok(true));
    assert_eq!(
        state
            .session
            .design
            .render_effects
            .c_axis_second_azimuth_deg,
        Some(180.0)
    );
    assert_eq!(set_second_axis(&mut state, true, 37.0), Ok(true));
    let view = stone_view(&state);
    assert!(view.axis_second_on);
    assert_eq!(view.axis_second_deg, 37.0);

    assert_eq!(set_second_axis(&mut state, false, 37.0), Ok(true));
    assert_eq!(
        state
            .session
            .design
            .render_effects
            .c_axis_second_azimuth_deg,
        None
    );
    assert_eq!(set_second_axis(&mut state, false, 0.0), Ok(false));
}

#[test]
fn the_summary_and_the_orientation_line_say_how_the_axis_runs() {
    let mut state = state_with("Sapphire");
    // No axis set: the stone keeps its material's own, nothing to say.
    assert_eq!(stone_view(&state).axis_summary, "");
    assert_eq!(orientation_line(&state), None);

    apply_axis_preset(&mut state, 0).expect("applies");
    let line = orientation_line(&state).expect("an axis is set");
    assert_eq!(
        line,
        "Orient the rough so the crystal axis (c-axis) runs straight through the table."
    );
    assert_eq!(stone_view(&state).axis_summary, line);

    // An isotropic material has no axis to describe, even with an override stored.
    state.session.design.material.name = Some("Diamond".to_owned());
    assert_eq!(orientation_line(&state), None);
}

/// The sentence names the axis of a biaxial stone as the gamma direction, not as its c axis.
#[test]
fn the_orientation_line_of_a_biaxial_stone_names_the_gamma_direction() {
    let mut state = state_with("Tanzanite");
    apply_axis_preset(&mut state, 0).expect("applies");
    let line = orientation_line(&state).expect("an axis is set");
    assert!(line.contains("gamma direction"), "{line}");
    assert!(!line.contains("c-axis"), "{line}");
    assert_eq!(stone_view(&state).axis_summary, line);
}

/// A custom material that stores a default orientation: it shows as the material's own axis, and
/// the design's setting still wins over it.
#[test]
fn a_custom_materials_default_orientation_is_the_materials_own() {
    let mut state = state_with("Zorbium");
    let mut material = GemMaterial::new_custom("Zorbium", 1.76, 0.02, 0.008, [0.0; 3]);
    material.optical_character = OpticalCharacter::UniaxialNegative;
    let snapshot = CustomMaterialSnapshot::new(1.76, 0.02, 0.008, None, "trigonal", "uniaxial")
        .with_default_orientation(Some(90.0), Some(33.0), None);
    state
        .props
        .register_custom(material, Some(snapshot))
        .expect("registers");

    let default = material_default_orientation(&state).expect("the default is stored");
    assert_eq!(default.axis.tilt_deg(), 90.0);
    assert_eq!(default.axis.azimuth_deg(), 33.0);
    let view = stone_view(&state);
    assert!(view.axis_available);
    assert!(view.axis_material_default);
    assert!(!view.axis_on, "the design itself sets nothing");
    assert!(
        view.axis_summary.contains("azimuth 33"),
        "{}",
        view.axis_summary
    );

    // The design's own axis beats the material's default.
    apply_axis_preset(&mut state, 0).expect("applies");
    assert_eq!(
        orientation_line(&state).as_deref(),
        Some("Orient the rough so the crystal axis (c-axis) runs straight through the table.")
    );
    // "As Material" gives the default back.
    use_material_axis(&mut state).expect("switches off");
    assert!(
        orientation_line(&state)
            .expect("the material default")
            .contains("azimuth 33")
    );
}

/// The unit vector of the Stone tab's two angles: `(sin t cos p, cos t, sin t sin p)`.
fn direction(tilt_deg: f64, azimuth_deg: f64) -> [f64; 3] {
    let (tilt, azimuth) = (tilt_deg.to_radians(), azimuth_deg.to_radians());
    [
        tilt.sin() * azimuth.cos(),
        tilt.cos(),
        tilt.sin() * azimuth.sin(),
    ]
}

/// How nearly two axis lines coincide: `1.0` for the same line.
fn alignment(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0].mul_add(b[0], a[1].mul_add(b[1], a[2] * b[2])).abs()
}

/// Every Tanzanite
/// preset of the phone lands on its direction, a geometry preset keeps a stored second turn, and
/// the two refusals are the editor's sentences. Fails when the adapter sets its own angles,
/// drops the second turn or words a refusal itself.
#[test]
fn every_tanzanite_preset_runs_the_editors_rules() {
    let mut state = state_with("Tanzanite");
    assert_eq!(set_second_axis(&mut state, true, 40.0), Ok(true));
    for (index, expected) in [(0, direction(0.0, 0.0)), (1, direction(90.0, 0.0))] {
        apply_axis_preset(&mut state, index).expect("applies");
        let effects = state.session.design.render_effects;
        let got = direction(effects.c_axis_tilt_deg, effects.c_axis_azimuth_deg);
        assert!(alignment(got, expected) > 0.999_999, "{index}: {got:?}");
        assert!(effects.c_axis_override_enabled);
        assert_eq!(effects.c_axis_second_azimuth_deg, Some(40.0), "{index}");
    }

    let before = state.session.design.render_effects;
    assert_eq!(
        apply_axis_preset(&mut state, 2),
        Err(concat!(
            "Solve the design first: the width of the stone is not known yet",
            "."
        )
        .to_owned())
    );
    assert_eq!(state.session.design.render_effects, before, "untouched");

    // Best Blue Face-Up: the alpha direction looks through the table, so gamma lies in it.
    apply_axis_preset(&mut state, 3).expect("applies");
    let blue = state.session.design.render_effects;
    let gamma = direction(blue.c_axis_tilt_deg, blue.c_axis_azimuth_deg);
    assert!(alignment(gamma, [0.0, 1.0, 0.0]) < 1e-3, "{gamma:?}");
    assert!(blue.c_axis_second_azimuth_deg.is_some());
    // Violet Face-Up: the gamma direction looks through the table.
    apply_axis_preset(&mut state, 4).expect("applies");
    let violet = state.session.design.render_effects;
    let gamma = direction(violet.c_axis_tilt_deg, violet.c_axis_azimuth_deg);
    assert!(alignment(gamma, [0.0, 1.0, 0.0]) > 0.999, "{gamma:?}");

    let mut diamond = state_with("Diamond");
    assert_eq!(
        apply_axis_preset(&mut diamond, 0),
        Err(concat!("This material has no crystal axis to orient", ".").to_owned())
    );
    assert!(diamond.session.design.render_effects.is_default());
}

/// Along the Width works once the design is solved (the control of the refusal above).
#[test]
fn along_the_width_of_a_solved_design_lies_in_the_table_plane() {
    let mut state = state_with("Sapphire");
    let job = begin_solve(&mut state).expect("a job");
    let response = run_solve(&job, &AtomicBool::new(false));
    assert_eq!(
        install(&mut state, job.generation, response, Duration::ZERO),
        Installed::Applied
    );
    assert_eq!(apply_axis_preset(&mut state, 2), Ok(true));
    let effects = state.session.design.render_effects;
    assert_eq!(effects.c_axis_tilt_deg, 90.0);
}

/// A built-in or a custom material without a stored default brings no orientation.
#[test]
fn a_material_without_a_stored_default_brings_none() {
    assert_eq!(material_default_orientation(&state_with("Sapphire")), None);
    assert_eq!(
        material_default_orientation(&state_with("Nothing Here")),
        None
    );
}
