//! A design's refractive-index override moves the material's curve, through the
//! resolver.

use super::*;

/// The curve's index at `nm`, widened.
fn index(curve: DispersionModel, nm: f32) -> f64 {
    f64::from(curve.evaluate(nm))
}

/// The fall of the index from 420 to 620 nm.
fn blue_red(curve: DispersionModel) -> f64 {
    index(curve, 420.0) - index(curve, 620.0)
}

/// Quartz's ordinary index from the Sellmeier terms of Ghosh, Opt. Commun. 163 (1999), written
/// out apart from the core.
fn quartz_ordinary(nm: f64) -> f64 {
    let l2 = (nm * 1.0e-3).powi(2);
    let n2 = 1.0 + 0.286_041_4;
    let poles = 1.070_440_8 * l2 / (l2 - 0.010_058_6) + 1.102_022_4 * l2 / (l2 - 100.0);
    (n2 + poles).sqrt()
}

/// Quartz at a typed 1.66 has that index at the D line and its own blue-red shift, the
/// same in the rendered and the rated material. Fails on the flat override (shift 0).
#[test]
fn a_typed_index_override_moves_the_named_materials_dispersion() {
    let selection = MaterialSelection {
        refractive_index_override: Some(1.66),
        ..named("Quartz")
    };
    let stone = resolved(&selection, &BuiltinMaterials);
    let gem = stone.rendered(7.0);
    let own = quartz_ordinary(420.0) - quartz_ordinary(620.0);
    assert!(own > 0.008, "premise: quartz disperses ({own})");
    assert_eq!(stone.n_d(), 1.66);
    assert!((index(gem.dispersion, 589.3) - 1.66).abs() < 2e-6);
    assert!((blue_red(gem.dispersion) - own).abs() < 4e-6);
    let rated = stone.rated(&fresh_design(), &[]);
    assert_eq!(rated.dispersion, gem.dispersion);
    assert_eq!(
        rated.uniaxial_extraordinary_dispersion,
        gem.uniaxial_extraordinary_dispersion
    );
    assert!(gem.uniaxial_extraordinary_dispersion.is_some());
}

/// With both overrides set, both apply: the moved curve at the typed index and the color's
/// absorption.
#[test]
fn ri_and_body_color_overrides_compose() {
    let blue = [2.8f32, 1.2, 0.1];
    let selection = MaterialSelection {
        name: Some("Quartz".to_string()),
        refractive_index_override: Some(1.60),
        ..MaterialSelection::none()
    }
    .with_body_color(Some(blue));
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    let gem = resolved(&selection, &lookup).rendered(7.0);
    assert!((index(gem.dispersion, 589.3) - 1.60).abs() < 2e-6);
    assert_eq!(
        gem.absorption,
        AbsorptionTensor::isotropic(legacy_rgb_bands(blue))
    );
}

/// The index at the D line is the override and the 420-620 nm difference is Diamond's.
#[test]
fn a_stone_material_moves_dispersion_to_the_override_value() {
    let selection = MaterialSelection {
        refractive_index_override: Some(1.70),
        ..named("Diamond")
    };
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    let gem = resolved(&selection, &lookup).rendered(7.0);
    let base = GemMaterial::diamond();
    assert!((index(gem.dispersion, 589.3) - 1.70).abs() < 2e-6);
    assert!((blue_red(gem.dispersion) - blue_red(base.dispersion)).abs() < 4e-6);
    // Only the curve changes.
    assert_eq!(gem.crystal_system, base.crystal_system);
    assert_eq!(gem.absorption, base.absorption);
}

/// A custom material built from Sellmeier coefficients keeps its curve through every path a
/// design's material resolves by (lookup, optimizer/tilt resolution, render trace); an index
/// override moves that curve.
#[test]
fn a_custom_dispersion_model_survives_every_resolution_path_and_an_ri_override() {
    let model = GemMaterial::by_name("Glass (N-BK7)")
        .expect("N-BK7 is a built-in")
        .dispersion;
    assert!(matches!(model, DispersionModel::Sellmeier3 { .. }));
    let custom = GemMaterial::new_custom_with_dispersion("My Glass", model, 0.0, [0.0; 3]);
    let custom_list = [custom];
    let lookup = EditorMaterialLookup::new(&custom_list);

    let found = lookup
        .lookup("my glass")
        .expect("custom materials match any case");
    assert_eq!(found.dispersion, model);

    let selection = named("My Glass");
    let stone = resolved(&selection, &lookup);
    assert_eq!(stone.rated(&fresh_design(), &[]).dispersion, model);
    assert_eq!(stone.rendered(7.0).dispersion, model);

    let overridden = MaterialSelection {
        refractive_index_override: Some(1.60),
        ..selection
    };
    let moved = resolved(&overridden, &lookup).rendered(7.0).dispersion;
    let shift = 1.60 - index(model, 589.3);
    for nm in [420.0, 589.3, 620.0] {
        assert!(
            (index(moved, nm) - (index(model, nm) + shift)).abs() < 2e-6,
            "{nm}"
        );
    }
}

/// Tourmaline's `n_e` is `n_o` - 0.021, so a typed 1.01 would put it at 0.989: the
/// resolver refuses it with the material's name. 1.70 resolves.
#[test]
fn an_index_the_material_cannot_take_is_refused_by_name() {
    let typed = |index| MaterialSelection {
        refractive_index_override: Some(index),
        ..named("Tourmaline")
    };
    let problem = resolve_stone_material(&typed(1.01), 1.62, &BuiltinMaterials)
        .expect_err("an index below the birefringence");
    assert_eq!(
        problem,
        MaterialProblem::IndexDoesNotFit {
            material: "Tourmaline".to_owned(),
            index: 1.01,
        }
    );
    assert_eq!(
        problem.sentence(),
        "The refractive index 1.0100 cannot be used with Tourmaline: its principal refractive \
         indices would not all stay above 1. Enter another value in the Stone tab."
    );
    assert!(resolve_stone_material(&typed(1.70), 1.62, &BuiltinMaterials).is_ok());
}
