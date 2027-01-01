//! Saving per-ray and physics colors, and the material the color picker is hosted by.

use super::*;
use pleochroma::optics::chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve};
use pleochroma_cut_core::material::{ColorMode, absorption_ray_bands_to_json};

#[test]
fn bands_are_replaced_by_fitting_rays_and_a_physics_recipe_wins_over_both() {
    let bands = vec![[460.0, 45.0, 0.25]];
    let rays = RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1]],
        beta: None,
    };
    let mut form = prefill(None).form;
    assert!(apply_template(6, &mut form));
    form.body_bands = Some(bands);
    form.body_rays = Some(rays.clone());
    let resolved = resolve_material_save(&form, None).expect("rays save");
    assert_eq!(
        resolved.record.absorption_bands_json,
        absorption_ray_bands_to_json(&rays)
    );
    assert_eq!(resolved.material.absorption, rays.to_tensor());
    assert_eq!(
        resolved.record.absorption_rgb,
        absorption_rgb_for_color_index(1)
    );

    let mut wrong_rank = form.clone();
    wrong_rank.body_rays = Some(RayBandRows {
        beta: Some(vec![[500.0, 2500.0, 0.2]]),
        ..rays.clone()
    });
    let resolved =
        resolve_material_save(&wrong_rank, None).expect("three directions are stored as two");
    assert_eq!(
        resolved.record.absorption_bands_json,
        absorption_ray_bands_to_json(&rays)
    );

    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, catalogue).expect("the recipe resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    let mode = ColorMode::physics(recipe, [0.1, 0.2, 0.3]);
    let json = mode.try_to_json().expect("the recipe serialises");
    let mut physics = form;
    physics.name = "Physics Sapphire".to_string();
    physics.color_index = CUSTOM_KEEP_COLOR_INDEX;
    physics.color_recipe_json = json.clone();
    let resolved = resolve_material_save(&physics, None).expect("the physics color saves");
    assert_eq!(
        resolved.record.color_recipe_json.as_deref(),
        Some(json.as_str())
    );
    assert_eq!(resolved.record.absorption_rgb, mode.fallback_rgb());
    assert_eq!(resolved.record.absorption_bands_json, None);
    assert_eq!(resolved.material.absorption, mode.resolve_tensor());
}

#[test]
fn the_host_material_follows_the_forms_optics() {
    let mut form = prefill(None).form;
    assert!(apply_template(6, &mut form));
    let host = host_material(&form);
    let expected = GemMaterial::new_custom(
        "Custom Sapphire",
        1.768,
        0.0106,
        -0.008,
        absorption_rgb_for_color_index(1),
    );
    assert_eq!(host.crystal_system, CrystalSystem::Trigonal);
    assert_eq!(host.optical_character, OpticalCharacter::UniaxialNegative);
    assert_eq!(host.absorption, expected.absorption);

    assert!(apply_template(9, &mut form));
    let host = host_material(&form);
    assert_eq!(host.optical_character, OpticalCharacter::BiaxialPositive);
    assert_eq!(host.biaxial_delta_beta_alpha, Some(0.0070));

    let model = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0,
    };
    let mut modelled = form;
    modelled.dispersion_model_json = dispersion_model_to_json(&model);
    assert_eq!(host_material(&modelled).dispersion, model);
}
