//! Tests for [`SceneState::validate`]: one refusal per field the scene and its material carry.

use super::*;
use crate::scene::{SceneEnvironment, effects::SceneEffects};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        absorption::AbsorptionBand,
        dispersion::DispersionModel,
        materials::{GemMaterial, OpticalCharacter},
        raytracer::LightingPreset,
    },
};

fn valid_scene() -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 2,
        height: 2,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}

/// `mutate` makes the valid scene invalid; the message must name `needle`.
fn assert_refused(mutate: impl FnOnce(&mut SceneState), needle: &str) {
    let mut scene = valid_scene();
    mutate(&mut scene);
    let message = scene.validate().expect_err("the scene must be refused");
    assert!(message.contains(needle), "{needle}: {message}");
}

#[test]
fn a_plain_scene_and_every_built_in_material_are_valid() {
    assert_eq!(valid_scene().validate(), Ok(()));
    for material in GemMaterial::all_materials() {
        let mut scene = valid_scene();
        let name = material.name.clone();
        scene.material = material;
        assert_eq!(scene.validate(), Ok(()), "{name}");
    }
}

#[test]
fn a_non_finite_extraordinary_dispersion_is_refused() {
    assert_refused(
        |s| {
            s.material.uniaxial_extraordinary_dispersion = Some(DispersionModel::Cauchy {
                a: f32::NAN,
                b: 0.0,
                c: 0.0,
            });
        },
        "uniaxial_extraordinary_dispersion",
    );
}

#[test]
fn a_non_finite_biaxial_principal_dispersion_is_refused() {
    assert_refused(
        |s| {
            s.material.biaxial_delta_beta_alpha = Some(0.01);
            s.material.optical_character = OpticalCharacter::BiaxialPositive;
            let good = s.material.dispersion;
            let bad = DispersionModel::Cauchy {
                a: f32::INFINITY,
                b: 0.0,
                c: 0.0,
            };
            s.material.biaxial_principal_dispersion = Some([good, bad]);
        },
        "biaxial_principal_dispersion[1]",
    );
}

#[test]
fn a_scattering_asymmetry_of_one_is_refused() {
    assert_refused(
        |s| s.material = s.material.clone().with_scattering(0.5, 1.0),
        "scene.material is invalid",
    );
    assert_refused(
        |s| s.material = s.material.clone().with_scattering(-0.5, 0.2),
        "scene.material is invalid",
    );
    assert_refused(
        |s| s.material = s.material.clone().with_scattering(f32::NAN, 0.2),
        "scene.material is invalid",
    );
}

#[test]
fn a_non_finite_or_negative_edge_rounding_radius_is_refused() {
    assert_refused(
        |s| s.material.edge_rounding_radius = f32::NAN,
        "edge_rounding_radius",
    );
    assert_refused(
        |s| s.material.edge_rounding_radius = -0.1,
        "edge_rounding_radius",
    );
}

#[test]
fn a_non_finite_alpha_axis_is_refused() {
    assert_refused(
        |s| s.material.alpha_axis = Some(glam::Vec3::new(f32::NAN, 0.0, 1.0)),
        "alpha_axis",
    );
}

#[test]
fn an_unusable_absorption_band_is_refused() {
    assert_refused(
        |s| {
            s.material
                .absorption
                .o_ray
                .push(AbsorptionBand::new(f32::NAN, 20.0, 0.1));
        },
        "absorption.o_ray",
    );
    assert_refused(
        |s| {
            s.material
                .absorption
                .e_ray
                .push(AbsorptionBand::new(550.0, f32::NAN, 0.1));
        },
        "absorption.e_ray",
    );
    assert_refused(
        |s| {
            s.material
                .absorption
                .e_ray
                .push(AbsorptionBand::new(550.0, 0.0, 0.1));
        },
        "absorption.e_ray",
    );
    assert_refused(
        |s| {
            s.material
                .absorption
                .o_ray
                .push(AbsorptionBand::new(550.0, 20.0, -1.0));
        },
        "absorption.o_ray",
    );
}

#[test]
fn a_character_that_disagrees_with_the_biaxial_number_is_refused() {
    assert_refused(
        |s| s.material.optical_character = OpticalCharacter::BiaxialNegative,
        "disagree",
    );
    assert_refused(
        |s| s.material.biaxial_delta_beta_alpha = Some(0.01),
        "disagree",
    );
}

#[test]
fn an_overlong_material_name_is_refused() {
    assert_refused(
        |s| s.material.name = "x".repeat(MAX_MATERIAL_NAME_LEN + 1),
        "material.name",
    );
}

#[test]
fn scene_numbers_the_worker_used_to_check_are_still_refused() {
    assert_refused(|s| s.yaw = f32::NAN, "scene.yaw");
    assert_refused(
        |s| s.camera_pan = [MAX_CAMERA_PAN + 1.0, 0.0],
        "camera_pan[0]",
    );
    assert_refused(|s| s.stone_pose = [0.0, f32::INFINITY, 0.0], "stone pose");
    assert_refused(|s| s.backdrop = MAX_BACKDROP + 1.0, "scene.backdrop");
    assert_refused(|s| s.distance = 0.0, "scene.distance");
    assert_refused(|s| s.planes.clear(), "scene.planes must not be empty");
    assert_refused(
        |s| s.planes[0].normal = [f32::NAN, 0.0, 0.0],
        "planes[0].normal",
    );
    assert_refused(
        |s| s.material.absorption_path_scale = 0.0,
        "absorption_path_scale",
    );
    assert_refused(
        |s| {
            s.material.dispersion = DispersionModel::Cauchy {
                a: 9.0,
                b: 0.0,
                c: 0.0,
            }
        },
        "implausible",
    );
    assert_refused(
        |s| s.tray_reflection = 0.5,
        "Tray reflection needs a studio light",
    );
}
