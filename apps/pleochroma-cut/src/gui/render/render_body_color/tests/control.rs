//! What the control shows.

use pleochroma_cut_core::material::{CUSTOM_VARIANT_KEY, CUSTOM_VARIANT_LABEL};
use pleochroma_cut_test_support::app_source::{source, sources};

use super::*;

#[test]
fn nothing_names_the_busy_state_that_was_never_set() {
    let name = concat!("render_color_", "busy");
    let mut files = sources("ui", "slint");
    files.push(source("src/gui/render/render_body_color.rs"));
    for file in &files {
        assert!(!file.code().contains(name), "{} names {name}", file.path());
    }
}

#[test]
fn a_position_without_a_row_is_named_material_default() {
    let none = MaterialSelection::none();
    let view = control_view(&ControlInput {
        target: ColorTarget::View,
        physics: false,
        zoned: false,
        shown: &none,
        items: &[],
        host: None,
        stone_width_mm: 0.0,
    });
    assert_eq!(view.summary, "Material Default");
    assert_eq!(view.swatch, None);
}

#[test]
fn the_control_shows_the_designs_variant_by_label_and_dot_never_material_default() {
    // The editor's port reports the design's selection; the control names its variant.
    let reported = with_variant(named_choice());
    let port = DesignColorPort {
        current: Box::new(move || Some(reported.clone())),
        apply: Box::new(|_| Ok(())),
        saved_variants: Box::new(|_| vec![saved_variant()]),
    };
    let design = (port.current)().expect("readable");
    let shown = shown_selection(
        ColorTarget::Design,
        false,
        &design,
        &MaterialSelection::none(),
    );
    let list = color_list(
        Some(&sapphire()),
        &(port.saved_variants)("Sapphire"),
        &shown,
    );
    let view = control_view(&input(ColorTarget::Design, &shown, &list));
    assert_eq!(view.summary, "Mine");
    assert_ne!(view.summary, "Material Default");
    assert_eq!(
        view.choice,
        position_of(
            &list,
            &ColorEntry::Variant {
                key: "user.test".to_owned()
            }
        ),
        "the variant's own row is selected"
    );
    assert_eq!(
        view.swatch,
        Some(variant_swatch(&named_choice(), 0.0, &sapphire())),
        "the dot is the variant's face-up color"
    );
    assert!(view.targets_design && view.enabled() && view.colors_enabled());
}

#[test]
fn a_custom_color_is_named_custom_color_and_selects_the_custom_row() {
    let choice = VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        label: CUSTOM_VARIANT_LABEL.to_owned(),
        ..named_choice()
    };
    let shown = with_variant(choice.clone());
    let list = list_of(&sapphire(), &shown);
    let view = control_view(&input(ColorTarget::View, &shown, &list));
    assert_eq!(view.summary, "Custom Color");
    assert_eq!(view.choice, position_of(&list, &ColorEntry::Custom));
    assert_eq!(view.swatch, Some(variant_swatch(&choice, 0.0, &sapphire())));
    assert!(!view.targets_design);
}

#[test]
fn a_saved_variant_that_is_no_longer_listed_is_still_named_and_shown_on_the_custom_row() {
    let shown = with_variant(named_choice());
    let list = color_list(Some(&sapphire()), &[], &shown);
    let view = control_view(&input(ColorTarget::Design, &shown, &list));
    assert_eq!(
        view.summary, "Mine",
        "the design's snapshot still has its name"
    );
    assert_eq!(view.choice, position_of(&list, &ColorEntry::Custom));
}

#[test]
fn no_color_is_the_default_row_with_a_hollow_dot_and_an_unlisted_triple_is_custom_color() {
    let none = MaterialSelection::none();
    let list = list_of(&diamond(), &none);
    let view = control_view(&input(ColorTarget::View, &none, &list));
    assert_eq!((view.choice, view.swatch), (0, None));
    assert_eq!(view.summary, "Material Default");

    let odd = with_triple([0.3, 0.9, 1.4]);
    let list = list_of(&diamond(), &odd);
    let view = control_view(&input(ColorTarget::View, &odd, &list));
    assert_eq!(view.choice, position_of(&list, &ColorEntry::Custom));
    assert_eq!(view.summary, "Custom Color");
    assert!(view.swatch.is_some());
}

#[test]
fn a_preset_triple_on_an_isotropic_host_selects_its_preset_row() {
    let blue = with_triple(BODY_COLOR_PRESETS[1].absorption_rgb);
    let list = list_of(&diamond(), &blue);
    let view = control_view(&input(ColorTarget::Design, &blue, &list));
    assert_eq!(view.choice, position_of(&list, &ColorEntry::Preset(1)));
    assert_eq!(view.summary, "Blue");
}

#[test]
fn the_shown_color_is_the_designs_while_picks_go_to_the_design_and_the_views_otherwise() {
    let design = with_triple(BODY_COLOR_PRESETS[1].absorption_rgb);
    let view = with_triple(YELLOW);
    assert_eq!(
        shown_selection(ColorTarget::Design, false, &design, &view),
        design
    );
    assert_eq!(
        shown_selection(ColorTarget::View, false, &design, &view),
        view
    );
    // A view color never applies to a material with its own color (a physics recipe, zones).
    assert_eq!(
        shown_selection(ColorTarget::View, true, &design, &view),
        MaterialSelection::none()
    );
    // The design's own color still shows, greyed out, for such a material.
    assert_eq!(
        shown_selection(ColorTarget::Design, true, &design, &view),
        design
    );
}

#[test]
fn a_physics_material_greys_the_control_out_and_a_zoned_one_keeps_it_open() {
    let none = MaterialSelection::none();
    let list = list_of(&diamond(), &none);
    let mut state = input(ColorTarget::View, &none, &list);
    state.physics = true;
    let view = control_view(&state);
    assert!(!view.enabled() && !view.colors_enabled() && view.physics);

    state.physics = false;
    state.zoned = true;
    let view = control_view(&state);
    assert!(
        view.enabled(),
        "the Color Zoning section is reached through it"
    );
    assert!(!view.colors_enabled());
    assert!(view.zoned && !view.physics);
}
