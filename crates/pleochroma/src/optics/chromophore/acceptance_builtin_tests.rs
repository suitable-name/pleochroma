//! The built-in side of criterion 6: the target the recipe solver is compared with is the
//! built-in color as the application renders it.

use super::acceptance_budget_tests::builtin_vs_recipe;
use crate::{
    color::body_color::{Illuminant, body_colors},
    optics::materials::{AbsorptionUnit, GemMaterial, variants::face_up_swatch_path},
};

/// The target of `builtin_vs_recipe` is the per-model-unit tensor over the swatch path of
/// one unit (the color the swatch and the render show), not over a path converted with
/// `model_width / 7` millimetres, which is a color the application shows nowhere.
#[test]
fn the_builtin_target_is_the_color_as_rendered_over_the_face_up_swatch_path() {
    let swatch = face_up_swatch_path(AbsorptionUnit::ModelUnit, 0.0);
    assert!((swatch - 1.0).abs() < 1e-12, "swatch path {swatch}");
    let materials = GemMaterial::all_materials();
    let results = builtin_vs_recipe();
    assert_eq!(results.len(), 8);
    for (name, target, _) in &results {
        let material = materials
            .iter()
            .find(|m| m.name == *name)
            .expect("built-in exists");
        let rendered = body_colors(&material.absorption, swatch, Illuminant::D65)
            .unpolarised
            .lab;
        assert_eq!(*target, rendered, "{name}");
        // Over a 5 mm reference path (5 / 3.5 units) the color is another.
        let old = body_colors(&material.absorption, 5.0 / 3.5, Illuminant::D65)
            .unpolarised
            .lab;
        assert_ne!(*target, old, "{name}");
    }
}
