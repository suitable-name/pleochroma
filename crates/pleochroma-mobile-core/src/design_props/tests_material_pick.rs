//! A material picked on the phone carries the same look, in the same single undo step, as a
//! pick on the desktop.

use std::sync::Arc;

use pleochroma_editor::structure_card::controls_for;

use super::{select_material, set_refractive_index_override};
use crate::{app_state::AppState, platform::Platform, platform_mock::MockPlatform};

/// A fresh app state on a mock platform.
fn state() -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    AppState::new(platform)
}

/// The design's play-of-color: pattern, shortest and longest color, purity and coverage.
fn structure_of(state: &AppState) -> Option<(i32, f32, f32, f32, f32)> {
    state
        .session
        .design
        .render_effects
        .structure
        .as_ref()
        .map(|effects| {
            let card = controls_for(Some(effects));
            (
                card.pattern,
                card.low_nm,
                card.high_nm,
                card.purity,
                card.coverage,
            )
        })
}

/// Diamond has no look; Labradorite arrives with its schiller
/// defaults in one undo step; leaving it takes the untouched look along. Fails on a pick that
/// writes the material alone.
#[test]
fn a_phone_pick_switches_the_materials_look_on_in_one_step() {
    let mut state = state();
    assert_eq!(select_material(&mut state, "Diamond"), Ok(true));
    let plain = state.session.design.render_effects;
    assert_eq!(structure_of(&state), None);

    assert_eq!(select_material(&mut state, "Labradorite"), Ok(true));
    let labradorite = (2, 400.0, 560.0, 0.06, 0.9);
    assert_eq!(structure_of(&state), Some(labradorite));
    assert!(state.session.design.render_effects.inclusion_sigma_s > 0.0);

    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(
        state.session.design.material.name.as_deref(),
        Some("Diamond")
    );
    assert_eq!(state.session.design.render_effects, plain, "one step");

    assert_eq!(select_material(&mut state, "Labradorite"), Ok(true));
    assert_eq!(select_material(&mut state, "Sapphire"), Ok(true));
    assert_eq!(state.session.design.render_effects, plain);
}

/// Another material leaves the index typed for the last one behind; a refused text changes
/// nothing.
#[test]
fn a_phone_pick_drops_the_left_materials_index() {
    let mut state = state();
    assert_eq!(select_material(&mut state, "Sapphire"), Ok(true));
    assert_eq!(set_refractive_index_override(&mut state, "1.8"), Ok(true));
    assert_eq!(
        state.session.design.material.refractive_index_override,
        Some(1.8)
    );
    assert_eq!(select_material(&mut state, "Ruby"), Ok(true));
    assert_eq!(state.session.design.material.refractive_index_override, None);

    let before = state.session.design.material.clone();
    assert!(set_refractive_index_override(&mut state, "abc").is_err());
    assert_eq!(state.session.design.material, before);
}

/// Picking the material the design already has changes nothing, so a changed setting stays.
#[test]
fn a_phone_pick_of_the_same_material_keeps_changed_settings() {
    let mut state = state();
    assert_eq!(select_material(&mut state, "Labradorite"), Ok(true));
    let mut changed = state.session.design.render_effects;
    if let Some(structure) = changed.structure.as_mut() {
        structure.coverage = 0.5;
    }
    state
        .session
        .apply(pleochroma_cut_core::Edit::SetRenderEffects { effects: changed })
        .expect("the change applies");
    assert_eq!(select_material(&mut state, "Labradorite"), Ok(false));
    assert_eq!(state.session.design.render_effects, changed);
}
