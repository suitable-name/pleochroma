//! Rows of `render_setup/stone_width.rs`: the sentence about an unmeasurable arrangement and
//! about the omitted, zero and invalid stone widths against `absorption_path_scale_for`.

use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::materials::{AbsorptionUnit, GemMaterial},
    render_setup::{
        MODEL_UNIT_FACE_UP_PATH, REFERENCE_MODEL_WIDTH, absorption_path_scale_for,
        apply_material_overrides, material_for_stone, measure_model_width,
    },
};

use crate::support::Doc;

/// The doc of `measure_model_width` says what an unmeasurable arrangement does: a `ModelUnit`
/// material is scaled at the reference width, a `PerMm` material keeps its scale. The code gives
/// exactly that, and the doc does not say "leaving `absorption_path_scale` untouched" for
/// both.
#[test]
fn an_unmeasurable_arrangement_scales_a_model_unit_material_and_leaves_a_per_mm_one() {
    let doc = Doc::open("src/render_setup/stone_width.rs");
    doc.require("a `ModelUnit` material is scaled at the reference width");
    doc.require("a `PerMm` material keeps its scale untouched");
    assert!(!doc.contains("leaving the material's `absorption_path_scale` untouched"));
    doc.require(
        "A stone width that is omitted, zero, negative or not finite reads as the 7 mm default.",
    );

    // ModelUnit with no model width: the reference width, `1 / MODEL_UNIT_FACE_UP_PATH` at 7 mm.
    let reference = 1.0 / MODEL_UNIT_FACE_UP_PATH;
    for model_width in [None, Some(0.0), Some(-1.0), Some(REFERENCE_MODEL_WIDTH)] {
        let scale = absorption_path_scale_for(AbsorptionUnit::ModelUnit, 0.0, model_width)
            .expect("a ModelUnit material is always scaled");
        assert!(
            (scale - reference).abs() <= 1e-7,
            "{model_width:?}: {scale}"
        );
    }
    // PerMm with no model width keeps its scale (None); with one it is mm per model unit.
    for model_width in [None, Some(0.0), Some(-1.0)] {
        assert_eq!(
            absorption_path_scale_for(AbsorptionUnit::PerMm, 7.0, model_width),
            None,
            "{model_width:?}"
        );
    }
    assert_eq!(
        absorption_path_scale_for(AbsorptionUnit::PerMm, 7.0, Some(2.0)),
        Some(3.5)
    );
}

/// The render path (`material_for_stone`, `apply_material_overrides`) and the swatch path
/// (`absorption_path_scale_for` on the measured model width) size one stone alike, at an omitted,
/// a zero, a negative, a non-finite and a normal width, for both units.
#[test]
fn the_render_and_the_swatch_paths_give_one_path_scale_per_stone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let model_width = measure_model_width(&planes);
    assert!(model_width.is_some(), "the round brilliant measures");
    for unit in [AbsorptionUnit::ModelUnit, AbsorptionUnit::PerMm] {
        for width in [0.0_f32, -2.0, f32::NAN, f32::INFINITY, 7.0, 12.5] {
            let mut material = GemMaterial::diamond();
            material.absorption_unit = unit;
            let marker = material.absorption_path_scale;
            let swatch = absorption_path_scale_for(unit, width, model_width)
                .expect("a measured stone is always sized");
            let rendered = material_for_stone(material.clone(), width, &planes);
            assert_eq!(
                rendered.absorption_path_scale.to_bits(),
                swatch.to_bits(),
                "{unit:?}, width {width} (unsized scale {marker})"
            );
            let overridden = apply_material_overrides(
                material,
                &pleochroma::render_setup::MaterialOverrides {
                    inclusion_sigma_s: 0.0,
                    c_axis_override: None,
                    alpha_axis_override: None,
                    edge_rounding_radius: 0.0,
                    stone_width_mm: width,
                },
                model_width,
            );
            assert_eq!(overridden.absorption_path_scale.to_bits(), swatch.to_bits());
        }
    }
}

/// An omitted, zero, negative or non-finite stone width reads as 7 mm, for both units.
#[test]
fn an_omitted_zero_or_invalid_stone_width_reads_as_seven_millimetres() {
    for width in [0.0_f32, -3.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            absorption_path_scale_for(AbsorptionUnit::PerMm, width, Some(2.0)),
            Some(3.5),
            "PerMm, width {width}"
        );
        let model = absorption_path_scale_for(AbsorptionUnit::ModelUnit, width, Some(2.0))
            .expect("a ModelUnit material is always scaled");
        let seven = absorption_path_scale_for(AbsorptionUnit::ModelUnit, 7.0, Some(2.0))
            .expect("a ModelUnit material is always scaled");
        assert_eq!(model.to_bits(), seven.to_bits(), "ModelUnit, width {width}");
    }
}
