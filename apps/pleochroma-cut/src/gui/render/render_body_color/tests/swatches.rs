//! The dots of the control show the color the stone is drawn in.

use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    optics::absorption::legacy_rgb_bands,
};
use pleochroma_cut_core::material::CUSTOM_VARIANT_KEY;

use super::*;

#[test]
fn the_legacy_row_and_the_pill_show_one_color_at_every_size() {
    let shown = with_triple(BODY_COLOR_PRESETS[1].absorption_rgb);
    let list = list_of(&sapphire(), &shown);
    let legacy_dot = |width: f32| list_view(&list, width).legacy.expect("a legacy row").swatch;
    for width in [0.0, 5.0, 7.0, 12.0, 14.0] {
        assert_eq!(
            legacy_dot(width),
            shown_swatch(&shown, width, Some(&sapphire())),
            "{width} mm"
        );
    }
    assert_ne!(legacy_dot(5.0), legacy_dot(14.0), "the dot follows the stone");
}

#[test]
fn every_per_millimetre_variant_dot_follows_the_stone_width_a_custom_color_included() {
    let host = sapphire();
    let named = named_choice();
    let sum = |rgb: [u8; 3]| rgb.iter().map(|c| u32::from(*c)).sum::<u32>();
    assert_eq!(
        variant_swatch(&named, 0.0, &host),
        variant_swatch(&named, 7.0, &host),
        "no size set is the 7 mm calibration"
    );
    assert!(
        sum(variant_swatch(&named, 14.0, &host)) < sum(variant_swatch(&named, 7.0, &host)),
        "a stone twice as wide is darker"
    );
    // A Custom Color saved under a name keeps its dot: only the key and the label change.
    let custom = VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        ..named.clone()
    };
    for width in [0.0_f32, 5.0, 7.0, 14.0] {
        assert_eq!(
            variant_swatch(&custom, width, &host),
            variant_swatch(&named, width, &host),
            "a Custom Color and the same tensor saved: one dot at {width} mm"
        );
    }
    assert!(
        sum(variant_swatch(&custom, 14.0, &host)) < sum(variant_swatch(&custom, 5.0, &host)),
        "a Custom Color darkens with the stone like any other variant"
    );
}

#[test]
fn a_per_model_unit_variant_dot_is_the_legacy_dot_at_every_size() {
    for preset in &BODY_COLOR_PRESETS {
        let choice = VariantChoice {
            key: "x.legacy".to_owned(),
            label: preset.label.to_owned(),
            absorption: AbsorptionTensor::isotropic(legacy_rgb_bands(preset.absorption_rgb)),
            unit: AbsorptionUnit::ModelUnit,
            reference_path_mm: 7.0,
        };
        for width in [0.0_f32, 5.0, 7.0, 10.87] {
            assert_eq!(
                variant_swatch(&choice, width, &diamond()),
                display_rgb_for_stone(preset.absorption_rgb, width),
                "{} at {width} mm",
                preset.label
            );
        }
    }
}

#[test]
fn the_swatch_colours_look_like_their_names() {
    let [cr, cg, cb] = display_rgb_for_stone(BODY_COLOR_PRESETS[0].absorption_rgb, 0.0);
    assert!(
        cr > 200 && cg > 200 && cb > 200,
        "Clear is near white: {cr} {cg} {cb}"
    );
    let [r, _, b] = display_rgb_for_stone(BODY_COLOR_PRESETS[1].absorption_rgb, 0.0);
    assert!(b > r, "Blue is bluer than it is red: r={r} b={b}");
    let [r, g, b] = display_rgb_for_stone(BODY_COLOR_PRESETS[5].absorption_rgb, 0.0);
    assert!(r > b && g > b, "Yellow is warm: {r} {g} {b}");
    let [r, g, b] = display_rgb_for_stone(BODY_COLOR_PRESETS[2].absorption_rgb, 0.0);
    assert!(r > g && r > b, "Red is red: {r} {g} {b}");
}

/// The real swatch path (`display_rgb_for_stone`, via `swatch_path_units`) against the
/// render's own rule (`material_for_stone` scale times `MODEL_UNIT_FACE_UP_PATH`), at 5, 7
/// and 10.87 mm, for every preset: the dot is the color the render shows. D65 on both sides,
/// 1/255 per channel.
#[test]
fn the_desktop_swatch_equals_the_sized_render_material_at_every_size() {
    use pleochroma::render_setup::{MODEL_UNIT_FACE_UP_PATH, material_for_stone};
    for preset in &BODY_COLOR_PRESETS {
        let material = GemMaterial::by_name("Cubic Zirconia")
            .expect("built-in")
            .with_body_color(preset.absorption_rgb);
        for width_mm in [5.0_f32, 7.0, 10.87] {
            let stone = material_for_stone(material.clone(), width_mm, &[]);
            let render = body_colors(
                &stone.absorption,
                f64::from(MODEL_UNIT_FACE_UP_PATH) * f64::from(stone.absorption_path_scale),
                Illuminant::D65,
            )
            .unpolarised
            .srgb;
            let swatch = display_rgb_for_stone(preset.absorption_rgb, width_mm);
            for (r, s) in render.iter().zip(swatch) {
                assert!(
                    r.abs_diff(s) <= 1,
                    "{} at {width_mm} mm: render {render:?} vs swatch {swatch:?}",
                    preset.label
                );
            }
        }
    }
}
