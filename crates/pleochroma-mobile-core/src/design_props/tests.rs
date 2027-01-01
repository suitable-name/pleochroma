//! Tests of the Stone, Light and Checks logic. Everything runs on a mock platform and
//! the shared editor session; nothing needs a window or a GPU.

use std::sync::Arc;

use pleochroma::{
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{
            AbsorptionUnit, GemMaterial,
            body_color::BODY_COLOR_PRESETS,
            variants::{ColorVariant, VariantProvenance, built_in_variants},
        },
        raytracer::LightingPreset,
    },
    render_setup::inclusion_scale,
};
use pleochroma_cut_core::{
    History,
    material::{
        CUSTOM_VARIANT_KEY, CUSTOM_VARIANT_LABEL, VariantChoice,
        pattern::{ColorPattern, PatternAxis, TemplateId, template},
    },
    native::{DesignExtras, design_from_str, design_to_string},
    templates::TEMPLATES,
};
use pleochroma_editor::{EditorSession, loading::design_from_asc_text, verdict::FixAction};
use pleochroma_web_core::settings::{EXPOSURE_RANGE, HEAD_SHADOW_RANGE};

use super::{
    checks::test_support::{compute_view, first_fix_request, fix_request_for},
    *,
};
use crate::{
    app_state::AppState,
    platform::Platform,
    platform_mock::MockPlatform,
    settings::{Backdrop, DEFAULT_LIGHTING_RIG},
};

/// A fresh app state on a mock platform.
fn state() -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    AppState::new(platform)
}

/// A session over template `index` (0 is the standard round brilliant) in its own material.
fn template_session(index: usize) -> EditorSession {
    let template = &TEMPLATES[index];
    EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        i32::try_from(index + 1).expect("a small template index"),
    )
}

/// Undoes everything the session can undo.
fn undo_all(state: &mut AppState) {
    while state.session.undo().expect("undo replays").is_some() {}
}

mod material_tests;

mod body_color_tests;

mod custom_tests;

mod stone_tests;

// --- lighting ----------------------------------------------------------------------------

#[test]
fn the_lighting_list_leaves_out_the_uv_lamps() {
    let rows = lighting_rows();
    assert_eq!(rows.len(), LightingPreset::ALL.len() - 2);
    assert_eq!(rows.len(), 13);
    assert!(rows.iter().all(|row| !row.name.contains("UV")));
    assert_eq!(
        rows[0].name, DEFAULT_LIGHTING_RIG,
        "the default rig comes first"
    );
    assert!(
        rows.iter()
            .all(|row| !row.title.is_empty() && !row.description.is_empty())
    );
}

#[test]
fn the_lighting_choice_persists_in_the_settings() {
    let mut state = state();
    assert_eq!(state.settings.lighting.preset_name, DEFAULT_LIGHTING_RIG);
    set_lighting(&mut state, "Window daylight").expect("an offered rig");
    assert_eq!(state.settings.lighting.preset_name, "Window daylight");
    assert_eq!(lighting_view(&state).preset_name, "Window daylight");

    assert!(set_lighting(&mut state, "UV lamp 365 nm").is_err());
    assert!(set_lighting(&mut state, "No such rig").is_err());
    assert_eq!(state.settings.lighting.preset_name, "Window daylight");
}

#[test]
fn light_values_are_clamped_and_stored() {
    let mut state = state();
    set_light_values(
        &mut state,
        LightValues {
            exposure: 50.0,
            azimuth_deg: -30.0,
            elevation_deg: 200.0,
            head_shadow_deg: 99.0,
            surface_glare_pct: 47.0,
        },
    );
    let lighting = &state.settings.lighting;
    assert_eq!(lighting.exposure, EXPOSURE_RANGE.1);
    assert_eq!(lighting.azimuth_deg, 330.0);
    assert_eq!(lighting.elevation_deg, ELEVATION_RANGE_DEG.1);
    assert_eq!(lighting.head_shadow_deg, HEAD_SHADOW_RANGE.1);
    assert_eq!(state.settings.lighting.surface_glare_pct, 45.0);
    assert_eq!(lighting_view(&state).values.surface_glare_pct, 45.0);

    set_light_values(
        &mut state,
        LightValues {
            exposure: f32::NAN,
            azimuth_deg: f32::NAN,
            elevation_deg: f32::NAN,
            head_shadow_deg: f32::NAN,
            surface_glare_pct: f32::NAN,
        },
    );
    assert_eq!(state.settings.lighting.exposure, 1.0);
    assert_eq!(
        state.settings.lighting.surface_glare_pct,
        DEFAULT_SURFACE_GLARE_PCT
    );
}

#[test]
fn the_backdrop_and_the_rig_decide_which_sliders_apply() {
    let mut state = state();
    set_backdrop(&mut state, Backdrop::White);
    let view = lighting_view(&state);
    assert_eq!(view.backdrop_index, 2);
    assert_eq!(backdrop_from_index(view.backdrop_index), Backdrop::White);
    assert_eq!(backdrop_from_index(99), Backdrop::White);
    assert_eq!(backdrop_from_index(1), Backdrop::Grey);
    for backdrop in [
        Backdrop::AsLit,
        Backdrop::Grey,
        Backdrop::White,
        Backdrop::Black,
    ] {
        assert_eq!(backdrop_from_index(backdrop_index(backdrop)), backdrop);
    }

    assert!(view.uses_light_direction);
    assert!(view.uses_head_shadow, "the light tent is a lit model");
    set_lighting(&mut state, "Grading tray (D65 hemisphere + head shadow)").expect("offered");
    assert!(!lighting_view(&state).uses_light_direction);
    set_lighting(&mut state, "D65 Daylight (6500K)").expect("offered");
    assert!(
        !lighting_view(&state).uses_head_shadow,
        "a studio rig has no head shadow"
    );
}

#[test]
fn the_render_settings_follow_the_settings_and_the_design() {
    let mut state = state();
    state.session = template_session(0);
    set_stone_width(&mut state, "7.5").expect("a width");
    set_frosted_girdle(&mut state, true).expect("frosted");
    set_lighting(&mut state, "Window daylight").expect("offered");

    let compact = render_settings(&state, true);
    assert_eq!(compact.lighting, "Window daylight");
    let material = pleochroma_web_core::settings::render_material(
        &compact,
        Some(&state.session.design),
        &state.props.custom_materials,
    )
    .expect("the design's material resolves");
    assert_eq!(
        material.finish_spec(),
        pleochroma_web_core::scene::FinishSpec::FrostedGirdle
    );
    assert!(compact.link_material);
    assert_eq!(compact.stone_width_mm, 7.5);
    assert_eq!(
        compact.target_spp,
        state.settings.render.live_spp_compact.clamp(
            pleochroma_web_core::settings::LIVE_SPP_RANGE.0,
            pleochroma_web_core::settings::LIVE_SPP_RANGE.1,
        )
    );
}

mod check_tests;

mod identity_tests;

// --- the Light tab's rig pictures -----------------------------------------------------------

#[test]
fn every_offered_rig_has_a_short_name_and_a_picture_kind() {
    let rows = lighting_rows();
    assert_eq!(rows[0].short_name, "Light Tent");
    assert_eq!(rows[0].kind, 0);
    let tray = rows
        .iter()
        .find(|row| row.short_name == "Grading Tray")
        .expect("the grading tray is offered");
    assert_eq!(tray.kind, 1);
    assert!(rows.iter().all(|row| !row.short_name.is_empty()));
    let mut kinds: Vec<i32> = rows.iter().map(|row| row.kind).collect();
    assert!(
        kinds.iter().all(|kind| (0..=12).contains(kind)),
        "the UV pictures (13, 14) are not offered: {kinds:?}"
    );
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(kinds.len(), rows.len(), "one picture per rig");
    let mut names: Vec<&str> = rows.iter().map(|row| row.short_name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), rows.len(), "one short name per rig");
}
