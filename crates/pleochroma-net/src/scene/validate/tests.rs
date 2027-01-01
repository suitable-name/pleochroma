//! Tests for [`SceneState::validate`]: one refusal per field the scene and its material carry.

use super::*;
use crate::scene::{HdrEnvironment, SceneEnvironment};
use pleochroma::optics::{
    absorption::AbsorptionBand,
    dispersion::DispersionModel,
    materials::{GemMaterial, OpticalCharacter},
    raytracer::LightingPreset,
};

/// the scene every message test shares (`messages::test_scene`), not a literal of its own.
fn valid_scene() -> SceneState {
    crate::messages::test_scene::scene(2, 2)
}

/// `mutate` makes the valid scene invalid; the message must name `needle`.
fn assert_refused(mutate: impl FnOnce(&mut SceneState), needle: &str) {
    let mut scene = valid_scene();
    mutate(&mut scene);
    let message = scene.validate().expect_err("the scene must be refused");
    assert!(message.contains(needle), "{needle}: {message}");
}

/// the checks accept a plain scene and every built-in material.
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

/// a non-finite extraordinary dispersion curve is refused by the scene check.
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

/// a non-finite biaxial principal dispersion curve is refused by the scene check.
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

/// scattering asymmetry of one, a negative sigma and a NaN sigma are refused.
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

/// a NaN or negative edge rounding radius is refused by the scene check.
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

/// a non-finite alpha axis is refused by the scene check.
#[test]
fn a_non_finite_alpha_axis_is_refused() {
    assert_refused(
        |s| s.material.alpha_axis = Some(glam::Vec3::new(f32::NAN, 0.0, 1.0)),
        "alpha_axis",
    );
}

/// an absorption band with a NaN center or width, or a negative value, is refused.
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

/// an optical character that disagrees with the biaxial number is refused.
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

/// a material name over the length cap is refused.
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

/// Applies `mutate` to a valid scene and returns the verdict.
fn verdict(mutate: impl FnOnce(&mut SceneState)) -> Result<(), String> {
    let mut scene = valid_scene();
    mutate(&mut scene);
    scene.validate()
}

/// A normal whose squares overflow has an infinite length, which the near-zero test alone let
/// through; the worker normalises by that length.
#[test]
fn a_plane_normal_is_bounded_above_and_below() {
    assert_eq!(
        verdict(|s| s.planes[0].normal = [MAX_PLANE_NORMAL_LENGTH, 0.0, 0.0]),
        Ok(())
    );
    assert_refused(
        |s| s.planes[0].normal = [MAX_PLANE_NORMAL_LENGTH * 1.01, 0.0, 0.0],
        "planes[0].normal is longer",
    );
    assert_refused(
        |s| s.planes[0].normal = [1e30, 0.0, 0.0],
        "planes[0].normal is longer",
    );
    assert_eq!(
        verdict(|s| s.planes[0].normal = [MIN_PLANE_NORMAL_LENGTH * 1.01, 0.0, 0.0]),
        Ok(())
    );
    assert_refused(
        |s| s.planes[0].normal = [MIN_PLANE_NORMAL_LENGTH, 0.0, 0.0],
        "degenerate",
    );
}

#[test]
fn a_plane_offset_is_bounded() {
    assert_eq!(verdict(|s| s.planes[0].d = MAX_PLANE_OFFSET), Ok(()));
    assert_eq!(verdict(|s| s.planes[0].d = -MAX_PLANE_OFFSET), Ok(()));
    assert_refused(|s| s.planes[0].d = MAX_PLANE_OFFSET * 1.01, "planes[0].d");
    assert_refused(|s| s.planes[0].d = -MAX_PLANE_OFFSET * 1.01, "planes[0].d");
}

/// each value the worker divides, indexes or allocates by is accepted at
/// its bound and refused past it. Fails when one of the bounds is dropped.
#[test]
fn every_scene_bound_holds_on_both_sides() {
    a_plane_normal_is_bounded_above_and_below();
    a_plane_offset_is_bounded();
    the_orbit_distance_is_bounded_above();
    the_exposure_is_within_zero_and_its_maximum();
    the_surface_glare_is_within_zero_and_one();
    the_head_shadow_is_within_zero_and_its_maximum();
    the_tool_list_is_bounded_by_the_shared_cap();
}

#[test]
fn the_orbit_distance_is_bounded_above() {
    assert_eq!(verdict(|s| s.distance = MAX_DISTANCE), Ok(()));
    assert_refused(|s| s.distance = MAX_DISTANCE * 1.01, "scene.distance");
}

#[test]
fn the_exposure_is_within_zero_and_its_maximum() {
    assert_eq!(verdict(|s| s.exposure = 0.0), Ok(()));
    assert_eq!(verdict(|s| s.exposure = MAX_EXPOSURE), Ok(()));
    assert_refused(|s| s.exposure = -0.01, "scene.exposure");
    assert_refused(|s| s.exposure = MAX_EXPOSURE * 1.01, "scene.exposure");
}

#[test]
fn the_surface_glare_is_within_zero_and_one() {
    assert_eq!(verdict(|s| s.surface_glare = 0.0), Ok(()));
    assert_eq!(verdict(|s| s.surface_glare = 1.0), Ok(()));
    assert_refused(|s| s.surface_glare = -0.01, "scene.surface_glare");
    assert_refused(|s| s.surface_glare = 1.01, "scene.surface_glare");
}

#[test]
fn the_head_shadow_is_within_zero_and_its_maximum() {
    assert_eq!(verdict(|s| s.head_shadow_deg = 0.0), Ok(()));
    assert_eq!(verdict(|s| s.head_shadow_deg = MAX_HEAD_SHADOW_DEG), Ok(()));
    assert_refused(|s| s.head_shadow_deg = -0.01, "scene.head_shadow_deg");
    assert_refused(
        |s| s.head_shadow_deg = MAX_HEAD_SHADOW_DEG + 0.01,
        "scene.head_shadow_deg",
    );
}

/// The tool list is bounded by `MAX_TOOL_PRIMITIVES` here, where the scene enters, not by the
/// worker (the doc comment of `SceneState::tools`).
#[test]
fn the_tool_list_is_bounded_by_the_shared_cap() {
    use glam::Vec3;
    use pleochroma::geometry::{MAX_TOOL_PRIMITIVES, ToolPrimitive};
    let tool = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.5, 1.0);
    assert_eq!(
        verdict(|s| s.tools = vec![tool; MAX_TOOL_PRIMITIVES]),
        Ok(())
    );
    assert_refused(
        |s| s.tools = vec![tool; MAX_TOOL_PRIMITIVES + 1],
        "scene.tools has",
    );
}

/// Every tool of a wire scene goes through `ToolPrimitive::validate`; an invalid one (a lane
/// that is not finite) is refused with its index; fails when the loop over the tools is dropped.
#[test]
fn an_invalid_tool_of_a_wire_scene_is_refused() {
    use glam::Vec3;
    use pleochroma::geometry::ToolPrimitive;
    let good = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.5, 1.0);
    let mut bad = good;
    bad.origin[3] = f32::NAN;
    assert_refused(|s| s.tools = vec![good, bad], "scene.tools[1] is invalid");
}

/// The valid scene under `preset` over a backdrop of radiance `backdrop`, with the two tray
/// options as given.
fn tray_scene(preset: LightingPreset, backdrop: f32, shadow: bool, reflection: f32) -> SceneState {
    let mut scene = valid_scene();
    scene.environment = SceneEnvironment::Studio;
    scene.lighting_preset = preset;
    scene.backdrop = backdrop;
    scene.stone_shadow = shadow;
    scene.tray_reflection = reflection;
    scene
}

/// The same scene lit by an HDR panorama.
fn under_a_panorama(mut scene: SceneState) -> SceneState {
    scene.environment = SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: [7; 32],
        width: 4,
        height: 2,
    });
    scene
}

const SHADOW_REFUSAL: &str = "Stone shadow needs a studio light with a backdrop.";
const REFLECTION_REFUSAL: &str = "Tray reflection needs a studio light with a backdrop.";

/// the lights that stay with the viewer, an unlit backdrop and a panorama are outside
/// the scope. Fails if the check still names only the contrast view.
#[test]
fn the_grading_tray_is_not_lit_by_a_studio_backdrop() {
    for preset in [
        LightingPreset::IsoHemisphere,
        LightingPreset::Aset,
        LightingPreset::UvLamp365,
        LightingPreset::UvLamp395,
    ] {
        let scene = tray_scene(preset, 0.5, false, 0.0);
        assert!(!scene.lit_by_studio_backdrop(), "{preset:?}");
    }
    for preset in [LightingPreset::LightTent, LightingPreset::DaylightSun] {
        assert!(tray_scene(preset, 0.5, false, 0.0).lit_by_studio_backdrop());
        assert!(!tray_scene(preset, 0.0, false, 0.0).lit_by_studio_backdrop());
        let panorama = under_a_panorama(tray_scene(preset, 0.5, false, 0.0));
        assert!(!panorama.lit_by_studio_backdrop());
    }
    let no_number = tray_scene(LightingPreset::LightTent, f32::NAN, false, 0.0);
    assert!(!no_number.lit_by_studio_backdrop());
}

/// each option, and both, are refused with their sentence under every lighting
/// that has no tray; the shadow's sentence comes first. Fails when both are taken under the
/// Grading tray.
#[test]
fn a_scene_under_the_grading_tray_with_a_tray_option_is_refused() {
    let options = [
        (true, 0.0, Err(SHADOW_REFUSAL.to_owned())),
        (false, 0.04, Err(REFLECTION_REFUSAL.to_owned())),
        (true, 0.04, Err(SHADOW_REFUSAL.to_owned())),
        (false, 0.0, Ok(())),
    ];
    for (shadow, reflection, want) in options {
        let outside = [
            tray_scene(LightingPreset::IsoHemisphere, 0.5, shadow, reflection),
            tray_scene(LightingPreset::Aset, 0.5, shadow, reflection),
            tray_scene(LightingPreset::LightTent, 0.0, shadow, reflection),
            under_a_panorama(tray_scene(
                LightingPreset::LightTent,
                0.5,
                shadow,
                reflection,
            )),
        ];
        for scene in outside {
            assert_eq!(scene.validate(), want, "{:?}", scene.lighting_preset);
        }
        let inside = tray_scene(LightingPreset::LightTent, 0.5, shadow, reflection);
        assert_eq!(inside.validate(), Ok(()));
    }
}

/// the projection clears both options outside the scope and only there, changes nothing
/// else, reports only a real change, and leaves a malformed reflectance for the check.
#[test]
fn dropping_out_of_scope_options_makes_the_scene_valid() {
    let outside = [
        tray_scene(LightingPreset::IsoHemisphere, 0.5, true, 0.04),
        tray_scene(LightingPreset::Aset, 0.5, true, 0.04),
        tray_scene(LightingPreset::IsoHemisphere, 0.5, true, 0.0),
        tray_scene(LightingPreset::IsoHemisphere, 0.5, false, 1.0),
        tray_scene(LightingPreset::LightTent, 0.0, true, 0.04),
        under_a_panorama(tray_scene(LightingPreset::LightTent, 0.5, true, 0.04)),
    ];
    for original in outside {
        let mut projected = original.clone();
        assert!(projected.drop_tray_options_out_of_scope());
        assert!(!projected.stone_shadow);
        assert_eq!(projected.tray_reflection.to_bits(), 0.0_f32.to_bits());
        assert_eq!(projected.validate(), Ok(()));
        assert!(!projected.drop_tray_options_out_of_scope(), "a second pass");
        // Nothing but the two options differs from the preferences' scene.
        projected.stone_shadow = original.stone_shadow;
        projected.tray_reflection = original.tray_reflection;
        assert_eq!(projected, original);
    }

    let supported = tray_scene(LightingPreset::LightTent, 0.5, true, 0.04);
    let mut projected = supported.clone();
    assert!(!projected.drop_tray_options_out_of_scope());
    assert_eq!(projected, supported);

    let mut bare = tray_scene(LightingPreset::IsoHemisphere, 0.5, false, 0.0);
    assert!(!bare.drop_tray_options_out_of_scope(), "nothing to clear");

    for malformed in [1.5, -0.5] {
        let mut scene = tray_scene(LightingPreset::IsoHemisphere, 0.5, false, malformed);
        assert!(!scene.drop_tray_options_out_of_scope(), "{malformed}");
        assert_eq!(scene.tray_reflection.to_bits(), malformed.to_bits());
        assert!(scene.validate().is_err(), "{malformed}");
    }
}

/// The emitters are checked here (`Fluorescence::validate` through `SceneState::validate`), not
/// by the worker (the doc comment of `SceneState::fluorescence`).
#[test]
fn an_invalid_fluorescent_emitter_is_refused() {
    use pleochroma::optics::fluorescence::{
        EmissionBand, Fluorescence, FluorescentEmitter, MAX_EMITTERS,
    };
    let emitter = FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(410.0, 20.0, 1.0)],
        emission: vec![EmissionBand::new(694.0, 2.0, 1.0)],
        quantum_yield: 0.9,
    };
    assert_eq!(
        verdict(|s| s.fluorescence = Fluorescence::new(vec![emitter.clone(); MAX_EMITTERS])),
        Ok(())
    );
    assert_refused(
        |s| s.fluorescence = Fluorescence::new(vec![emitter.clone(); MAX_EMITTERS + 1]),
        "scene.fluorescence",
    );
    let mut bad = emitter;
    bad.quantum_yield = 1.5;
    assert_refused(
        |s| s.fluorescence = Fluorescence::new(vec![bad]),
        "scene.fluorescence",
    );
}
