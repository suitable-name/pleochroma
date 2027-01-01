//! Environment, material and stone dimensions captured for export.

use super::*;
use crate::bridge::render_thread::{PictureSwitches, ViewFollows};
use glam::Vec3;
use pleochroma::renderer::env_map::EnvRotation;

/// The captured orientation turns the HDR environment: the map's yaw alone while it is
/// fixed in the world, plus the camera yaw of each call while it turns with the camera,
/// and an unturned or studio scene stays on the identity rotation.
#[test]
fn environment_at_turns_an_hdr_map_by_its_orientation_and_the_camera_yaw() {
    let map = Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]));
    let capture = |yaw: f32, follows: bool, with_map: bool| {
        SceneSnapshot::capture(&Mutex::new(RenderContext {
            env_map: with_map.then(|| Arc::clone(&map)),
            hdr_yaw: yaw,
            follows: ViewFollows {
                hdr_follows_camera: follows,
                ..ViewFollows::default()
            },
            ..Default::default()
        }))
        .expect("the default material resolves")
    };

    let fixed = capture(0.7, false, true);
    assert_eq!(fixed.hdr_orientation.yaw.to_bits(), 0.7_f32.to_bits());
    for cam_yaw in [0.0, 0.4, 2.5] {
        assert_eq!(
            fixed.environment_at(cam_yaw).hdr_rotation(),
            EnvRotation::from_yaw(0.7),
            "a map fixed in the world ignores the camera yaw ({cam_yaw})"
        );
    }

    let follows = capture(0.7, true, true);
    assert!(follows.hdr_orientation.follows_camera);
    for cam_yaw in [0.0, 0.4, 2.5] {
        assert_eq!(
            follows.environment_at(cam_yaw).hdr_rotation(),
            EnvRotation::from_yaw(0.7 + cam_yaw),
            "a map that turns with the camera adds each call's yaw ({cam_yaw})"
        );
    }
    assert_ne!(
        follows.environment_at(0.4).hdr_rotation(),
        follows.environment_at(1.4).hdr_rotation(),
        "two axes get two rotations"
    );

    let unturned = capture(0.0, false, true);
    assert!(unturned.environment_at(1.0).hdr_rotation().is_identity());
    let studio = capture(0.7, true, false);
    assert_eq!(studio.hdr_orientation, HdrOrientation::default());
    assert!(studio.environment_at(1.0).hdr_rotation().is_identity());
}

/// A frame's lighting is turned for its own camera and takes its own yaw. Under the
/// Grading tray and in the Contrast view the axis is `(cos p sin y, sin p, cos p cos y)` of
/// that camera; under the Light Tent and with a map it is `+Y`, and a following map turns with
/// the yaw of the call, not the scene's. Fails when the lighting stays fixed to the stone or
/// is turned for the captured pose.
#[test]
fn a_tilted_frame_is_lit_about_its_camera() {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the default material resolves");
    let (yaw, pitch) = (1.1_f32, std::f32::consts::FRAC_PI_2 - 40.0_f32.to_radians());
    let camera = Camera::new(yaw, pitch, scene.distance, 18.0).expect("a valid pose");
    let eye = Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    );
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        scene.lighting_preset = preset;
        let axis = scene.lighting_for(&camera, yaw).sky_axis();
        assert!(
            (axis - eye).length() < 1e-6,
            "{preset:?}: {axis} against {eye}"
        );
        assert_eq!(scene.environment_at(yaw).sky_axis(), Vec3::Y, "control");
    }
    scene.lighting_preset = LightingPreset::LightTent;
    assert_eq!(scene.lighting_for(&camera, yaw).sky_axis(), Vec3::Y);

    scene.lighting_preset = LightingPreset::IsoHemisphere;
    scene.env_map = Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0])));
    scene.hdr_orientation = HdrOrientation {
        yaw: 0.7,
        follows_camera: true,
    };
    assert!(
        (scene.yaw - 0.4).abs() > 0.01,
        "test premise: another stored yaw"
    );
    let lit = scene.lighting_for(&camera, 0.4);
    assert_eq!(lit.sky_axis(), Vec3::Y);
    assert_eq!(lit.hdr_rotation(), EnvRotation::from_yaw(0.7 + 0.4));
}

/// The export resolves the effective material (RI override or unlisted custom material)
/// as the live viewport does, not by a plain name lookup that cannot hold an override.
#[test]
fn capture_prefers_the_material_override_over_the_by_name_lookup() {
    let override_dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
        a: 1.62,
        b: 0.0,
        c: 0.0,
    };
    let mut overridden = GemMaterial::diamond();
    overridden.name = "Custom RI 1.62".to_string();
    overridden.dispersion = override_dispersion;

    let with_override = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Diamond".to_string(),
        material_override: Some(overridden),
        ..Default::default()
    }))
    .expect("Diamond resolves");
    assert_eq!(
        with_override.material.dispersion, override_dispersion,
        "the override's flattened dispersion (its RI) must reach the exported \
         scene, not the by-name material's own dispersion curve"
    );

    let without_override = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Diamond".to_string(),
        material_override: None,
        ..Default::default()
    }))
    .expect("Diamond resolves");
    assert_eq!(
        without_override.material.dispersion,
        GemMaterial::diamond().dispersion,
        "without an override the export resolves the material by its name"
    );
}

/// A planar design without render physics captures no tools and the empty record, and is traced
/// with its own material and pose.
#[test]
fn a_planar_design_without_effects_captures_no_tools_and_an_empty_record() {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the default material resolves");
    assert_eq!(scene.tools, [] as [ToolPrimitive; 0]);
    assert_eq!(scene.effects, SceneEffects::default());
    assert!(matches!(scene.traced_material(), Cow::Borrowed(_)));
    assert!(matches!(scene.posed(), Cow::Borrowed(_)));
}

/// The comments of the export worker describe the present code only.
#[test]
fn the_snapshot_docs_explain_no_earlier_program() {
    let phrases = [
        concat!("exactly as ", "before"),
        concat!("two_", "former"),
        concat!("the old ", "claim"),
        concat!("to", "day's"),
        concat!("golden as ", "it was"),
    ];
    for (name, source) in [
        ("scene_snapshot.rs", include_str!("../scene_snapshot.rs")),
        ("stop_step.rs", include_str!("../stop_step.rs")),
        ("final_picture.rs", include_str!("../worker/final_picture.rs")),
        (
            "share_thread.rs",
            include_str!("../worker/final_picture/share_thread.rs"),
        ),
        ("types.rs", include_str!("../worker/types.rs")),
    ] {
        // A phrase may wrap over two comment lines.
        let comments: Vec<String> = pleochroma_rules::SourceText::new(name, source)
            .expect("a Rust source")
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        let comments = pleochroma_rules::flat(&comments.join(" "));
        for phrase in phrases {
            assert!(
                !source.contains(phrase) && !comments.contains(phrase),
                "{name}: {phrase}"
            );
        }
    }
}

/// A Diamond with one color zone the tracer accepts, and the same with a zone it cannot prepare.
fn zoned_materials() -> (GemMaterial, GemMaterial) {
    use pleochroma::optics::{
        absorption::AbsorptionTensor,
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    };
    let clear = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
    let mut zoning = ZonedAbsorption::new(clear.clone());
    zoning.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: glam::DVec3::X,
            offset: 0.0,
        },
        absorption: clear,
    });
    let valid = GemMaterial::diamond().with_zoning(zoning);
    let mut invalid = valid.clone();
    invalid.zoning.as_mut().expect("zones").zones[0].shape = ZoneShape::Slab {
        normal: glam::DVec3::X,
        offset_min: 1.0,
        offset_max: 0.0,
    };
    (valid, invalid)
}

/// The context of a Diamond drawn with `material`.
fn zoned_context(material: GemMaterial) -> RenderContext {
    RenderContext {
        material_name: "Diamond".to_owned(),
        material_override: Some(material),
        ..Default::default()
    }
}

#[test]
fn capture_reports_the_invalid_nested_zone_before_export() {
    let (valid, invalid) = zoned_materials();
    let capture = |material| SceneSnapshot::capture(&Mutex::new(zoned_context(material)));
    assert!(capture(valid).is_ok());
    let Err(error) = capture(invalid) else {
        panic!("invalid nested zone was accepted")
    };
    assert!(error.contains("cannot be rendered"), "{error}");
}

/// Everything that measures the stone runs without the context, and gives the scene of a whole
/// capture.
#[test]
fn the_calculating_half_of_a_capture_needs_no_lock() {
    let ctx = Mutex::new(RenderContext {
        inclusion_sigma_s: 1.25,
        stone_width_mm: 8.0,
        switches: PictureSwitches {
            girdle_frosted: true,
            stone_shadow: true,
            ..Default::default()
        },
        ..Default::default()
    });
    let guard = ctx.lock().unwrap();
    let captured = Captured::copy(&guard, None, None).unwrap();
    assert_eq!(
        captured.scene.material.scattering_sigma_s.to_bits(),
        0,
        "nothing is calculated under the lock"
    );
    assert_eq!(captured.scene.facet_finishes, [] as [FacetFinish; 0]);
    // The guard is still held: a `finish` that asked for the lock would never return.
    let scene = captured.finish().unwrap();
    drop(guard);
    let whole = SceneSnapshot::capture(&ctx).unwrap();

    assert_eq!(scene.material, whole.material);
    assert_eq!(
        scene.material.scattering_sigma_s.to_bits(),
        1.25_f32.to_bits()
    );
    assert_eq!(scene.facet_finishes, whole.facet_finishes);
    assert_eq!(
        scene.facet_finishes,
        girdle_facet_finishes(&scene.active_planes)
    );
    assert_eq!(scene.effects, whole.effects);
    assert_eq!(scene.active_planes, whole.active_planes);
    assert!(scene.remote_stone_shadow());
    assert!(whole.remote_stone_shadow());
}

/// The three refusals and the half they belong to.
#[test]
fn each_half_of_a_capture_refuses_what_it_sees() {
    let unresolved = RenderContext {
        material_unresolved: Some("Material 'X' is gone.".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        Captured::copy(&unresolved, None, None).err(),
        Some("Material 'X' is gone.".to_owned())
    );

    let unknown = RenderContext {
        material_name: "Nonesuch".to_owned(),
        material_override: None,
        ..Default::default()
    };
    let error = Captured::copy(&unknown, None, None)
        .err()
        .expect("an unknown name is refused");
    assert!(
        error.contains("'Nonesuch' is not a built-in preset or a saved custom material"),
        "{error}"
    );

    let (_, invalid) = zoned_materials();
    let captured = Captured::copy(&zoned_context(invalid), None, None)
        .expect("the context alone cannot see it");
    let error = captured
        .finish()
        .err()
        .expect("the tracer cannot prepare the material");
    assert!(error.contains("cannot be rendered"), "{error}");
}

/// The live capture reads the pan and the generation in the same moment as the scene.
#[test]
fn the_live_scene_carries_the_generation_it_was_read_at() {
    let ctx = Mutex::new(RenderContext {
        camera_pan: [0.4, -0.25],
        frame_shift: 0.25,
        ..Default::default()
    });
    let first = SceneSnapshot::capture_live(&ctx).expect("default resolves");
    assert_eq!(first.snapshot.camera_pan, [0.4, -0.5]);
    assert_eq!(first.generation, RenderContext::lock(&ctx).scene_generation());
    RenderContext::lock(&ctx).exposure += 0.5;
    let second = SceneSnapshot::capture_live(&ctx).expect("default resolves");
    assert!(second.generation > first.generation);

    let unresolved = Mutex::new(RenderContext {
        material_unresolved: Some("Unknown stone.".to_owned()),
        ..Default::default()
    });
    assert_eq!(
        SceneSnapshot::capture_live(&unresolved).err(),
        Some("Unknown stone.".to_owned())
    );
}

/// The export refuses a material no tracer can draw with the live view's sentence.
#[test]
fn the_export_and_the_live_view_refuse_a_material_in_the_same_words() {
    use crate::bridge::render_thread::{material_refusal, test_materials::broken};
    use pleochroma::optics::{
        materials::MaterialProblem, raytracer::transport::PreparedMaterialError,
    };
    let Err(text) = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_override: Some(broken()),
        ..Default::default()
    })) else {
        panic!("a broken material was accepted")
    };
    assert_eq!(
        text,
        material_refusal(
            "Broken",
            PreparedMaterialError::Material(MaterialProblem::Birefringence)
        )
    );
    assert!(text.ends_with("at or above 1."), "{text}");
}

/// The inclusion slider must reach the exported scene. Guards the override in
/// `SceneSnapshot::capture` against a bare `find_material` call.
#[test]
fn capture_carries_the_inclusion_setting_into_the_exported_scene() {
    let off = SceneSnapshot::capture(&Mutex::new(RenderContext {
        inclusion_sigma_s: 0.0,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(
        off.material.scattering_sigma_s, 0.0,
        "the off position must leave the material untouched"
    );

    let on = SceneSnapshot::capture(&Mutex::new(RenderContext {
        inclusion_sigma_s: 1.25,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(
        on.material.scattering_sigma_s, 1.25,
        "a dialled-in inclusion amount must reach the exported scene"
    );
    assert_eq!(
        on.material.scattering_g,
        GemMaterial::DEFAULT_SCATTERING_G,
        "anisotropy comes from the crate's default, matching the live path"
    );
}

/// Crystal-axis override must reach the export, but must leave an isotropic
/// material's `c_axis` alone even when the override is on
/// (`RenderContext::default().material_name` is "Diamond", isotropic).
#[test]
fn capture_carries_the_c_axis_override_into_the_exported_scene() {
    let off = SceneSnapshot::capture(&Mutex::new(RenderContext {
        c_axis_override: None,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(
        off.material.c_axis,
        GemMaterial::diamond().c_axis,
        "the off (\"as cut\") position must leave the material's own c_axis untouched"
    );

    let on = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Sapphire".to_string(),
        c_axis_override: Some(Vec3::X),
        ..Default::default()
    }))
    .expect("Sapphire resolves");
    assert_eq!(
        on.material.c_axis,
        Vec3::X,
        "a dialled-in override on an anisotropic material must reach the exported scene"
    );

    let isotropic_guarded = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Diamond".to_string(),
        c_axis_override: Some(Vec3::X),
        ..Default::default()
    }))
    .expect("Diamond resolves");
    assert_eq!(
        isotropic_guarded.material.c_axis,
        GemMaterial::diamond().c_axis,
        "an override dialled in for an isotropic material must be ignored, matching \
         apply_material_overrides's own guard"
    );
}

/// The Second Axis reaches the export for a biaxial material only: a uniaxial or an
/// isotropic one keeps its own (unset) alpha axis, matching `apply_material_overrides`.
#[test]
fn capture_carries_the_second_axis_into_a_biaxial_scene_only() {
    let alpha = Vec3::Z;
    let biaxial = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Tanzanite".to_string(),
        c_axis_override: Some(Vec3::X),
        alpha_axis_override: Some(alpha),
        ..Default::default()
    }))
    .expect("Tanzanite resolves");
    assert_eq!(biaxial.material.alpha_axis, Some(alpha));

    let uniaxial = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Sapphire".to_string(),
        c_axis_override: Some(Vec3::X),
        alpha_axis_override: Some(alpha),
        ..Default::default()
    }))
    .expect("Sapphire resolves");
    assert_eq!(uniaxial.material.alpha_axis, None);

    let unset = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Tanzanite".to_string(),
        ..Default::default()
    }))
    .expect("Tanzanite resolves");
    assert_eq!(
        unset.material.alpha_axis, None,
        "no override leaves alpha alone"
    );
}

/// Edge-rounding's own seam guard, same shape as the inclusion test above.
#[test]
fn capture_carries_the_edge_rounding_setting_into_the_exported_scene() {
    let off = SceneSnapshot::capture(&Mutex::new(RenderContext {
        edge_rounding_radius: 0.0,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(
        off.material.edge_rounding_radius, 0.0,
        "the off position must leave the material untouched"
    );

    let on = SceneSnapshot::capture(&Mutex::new(RenderContext {
        edge_rounding_radius: 0.02,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(
        on.material.edge_rounding_radius, 0.02,
        "a dialled-in edge-rounding radius must reach the exported scene"
    );
}

/// The off position must leave `absorption_path_scale` at the base material's
/// default (`1.0`), and a dialled-in width must scale a per-model-unit material (the
/// default Diamond) by `width / 7 mm` and a per-millimetre one by the ratio to the
/// design's measured model-unit girdle width, matching
/// `apply_material_overrides`'s computation exactly.
#[test]
fn capture_carries_the_stone_width_setting_into_the_exported_scene() {
    let off = SceneSnapshot::capture(&Mutex::new(RenderContext {
        stone_width_mm: 0.0,
        ..Default::default()
    }))
    .expect("default resolves");
    let face_up = pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH;
    assert_eq!(
        off.material.absorption_path_scale,
        1.0 / face_up,
        "the off position gives a per-model-unit material the face-up calibration scale only"
    );

    let default_ctx = RenderContext::default();
    let model_width = pleochroma::geometry::stone_metrics::measure_solid(
        &default_ctx
            .active_planes
            .iter()
            .map(|p| {
                (
                    glam::DVec3::new(
                        f64::from(p.normal[0]),
                        f64::from(p.normal[1]),
                        f64::from(p.normal[2]),
                    ),
                    -f64::from(p.d),
                )
            })
            .collect::<Vec<_>>(),
    )
    .expect("default active_planes must measure")
    .width_axis;

    let on = SceneSnapshot::capture(&Mutex::new(RenderContext {
        stone_width_mm: 6.5,
        ..Default::default()
    }))
    .expect("default resolves");
    let expected_scale = 6.5_f32 / 7.0 / face_up;
    assert!(
        (on.material.absorption_path_scale - expected_scale).abs() < 1e-4,
        "a dialled-in stone width must reach the exported scene as the expected \
         absorption_path_scale: got {}, expected {expected_scale}",
        on.material.absorption_path_scale
    );

    // A per-millimetre (band) color takes the design's model width, and 7 mm while no size
    // is set.
    let banded = pleochroma::optics::materials::GemMaterial::diamond()
        .with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0);
    for (width_mm, expected_mm) in [(0.0_f32, 7.0_f64), (6.5, 6.5)] {
        let banded_on = SceneSnapshot::capture(&Mutex::new(RenderContext {
            stone_width_mm: width_mm,
            material_override: Some(banded.clone()),
            ..Default::default()
        }))
        .expect("the override resolves");
        let expected = expected_mm / model_width;
        assert!(
            (f64::from(banded_on.material.absorption_path_scale) - expected).abs() < 1e-4,
            "{width_mm} mm: got {}, expected {expected}",
            banded_on.material.absorption_path_scale
        );
    }
}
