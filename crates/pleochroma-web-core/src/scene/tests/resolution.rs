//! Material resolution and scene errors: refused specs, refused page materials, and the
//! linked design's color bands and color variant.

use super::*;

#[test]
fn bad_specs_are_errors_not_substitutions() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let good = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.0,
            pitch: 0.0,
            distance: 4.0,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.0,
            0.0,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 4,
        width: 4,
        height: 4,
        hdr_id: None,
    };
    let unknown = SceneSpec {
        material: MaterialSpec::catalogue("Unobtainium"),
        ..good.clone()
    };
    assert_eq!(
        OwnedScene::build(&unknown, None).err(),
        Some(SceneError::UnknownMaterial {
            name: "Unobtainium".to_string()
        })
    );
    let empty = SceneSpec {
        planes: Vec::new(),
        ..good.clone()
    };
    assert_eq!(
        OwnedScene::build(&empty, None).err(),
        Some(SceneError::NoPlanes)
    );
    let zero = SceneSpec {
        width: 0,
        ..good.clone()
    };
    assert!(matches!(
        OwnedScene::build(&zero, None),
        Err(SceneError::BadFrameSize { .. })
    ));
    // A camera distance of zero makes no camera: an error, not a panic or a default pose.
    let no_distance = SceneSpec {
        camera: CameraSpec {
            distance: 0.0,
            ..good.camera
        },
        ..good.clone()
    };
    assert!(matches!(
        OwnedScene::build(&no_distance, None),
        Err(SceneError::InvalidCamera(_))
    ));
    let too_many = SceneSpec {
        finishes: FinishSpec::PerFacet(vec![true; planes.len() + 1]),
        ..good
    };
    assert!(matches!(
        OwnedScene::build(&too_many, None),
        Err(SceneError::TooManyFinishes { .. })
    ));
}

/// FX29 seen (point 2): a custom material the page sends that fails `GemMaterial::validate` is
/// refused by the scene resolver with the text of the problem, as the network worker refuses it.
/// A list entry of the page is the whole input of the resolved material here: the overrides of a
/// spec move the stone's axes and sizes but cannot make a finite axis zero or a coefficient
/// negative, so the check on the resolved material and a check on the list entry agree today.
#[test]
fn a_page_material_that_fails_validate_is_refused_by_the_scene_resolver() {
    use pleochroma::optics::materials::MaterialProblem;

    let healthy = GemMaterial::new_custom("Bad", 1.6, 0.02, 0.0, [0.0; 3]);
    let spec_of = |material: GemMaterial| MaterialSpec {
        custom_materials: vec![material],
        custom_material_inclusions: vec![None],
        ..MaterialSpec::catalogue("Bad")
    };

    let mut zero_axis = healthy.clone();
    zero_axis.c_axis *= 0.0;
    let mut nan_birefringence = healthy.clone();
    nan_birefringence.birefringence_delta = f32::NAN;
    let cases = [
        (
            healthy.clone().with_scattering(0.5, 1.0),
            MaterialProblem::ScatteringAsymmetry,
        ),
        (
            healthy.clone().with_scattering(-0.5, 0.2),
            MaterialProblem::ScatteringCoefficient,
        ),
        (zero_axis, MaterialProblem::CrystalAxis),
        (nan_birefringence, MaterialProblem::Birefringence),
    ];
    for (material, problem) in cases {
        assert_eq!(
            resolve_scene_material(&spec_of(material), &[]).err(),
            Some(SceneError::InvalidMaterial(problem.to_string())),
            "{problem:?}"
        );
    }

    assert_eq!(
        SceneError::InvalidMaterial("x".into()).to_string(),
        "scene.material is invalid: x"
    );

    let resolved = resolve_scene_material(&spec_of(healthy), &[]).expect("a healthy material");
    assert_eq!(resolved.validate(), Ok(()));
}

#[test]
fn a_linked_designs_bands_reach_the_traced_material() {
    let selection = MaterialSelection::none().with_body_color_bands(
        Some([0.2, 0.4, 0.6]),
        Some(vec![[460.0, 45.0, 0.25]]),
        Some(2.0),
    );
    let linked = DesignMaterialOverrides::from_selection(&selection);
    assert_eq!(linked.body_color_bands, vec![[460.0, 45.0, 0.25]]);
    let spec = MaterialSpec {
        linked_design: Some(linked.clone()),
        ..MaterialSpec::catalogue("Quartz")
    };
    let traced = resolve_scene_material(&spec, &[]).expect("resolves");
    assert!((traced.absorption_path_scale - 2.0).abs() < 1e-6);

    // The same design without its bands is colored by the triple alone.
    let triple_only = MaterialSpec {
        linked_design: Some(DesignMaterialOverrides {
            body_color_bands: Vec::new(),
            ..linked
        }),
        ..spec
    };
    let plain = resolve_scene_material(&triple_only, &[]).expect("resolves");
    assert_ne!(traced.absorption, plain.absorption);
}

/// An index override the linked material cannot take (tourmaline's `n_e` would be 0.989 at
/// 1.01) is an error naming it, never the plain species; 1.70 traces the moved curve.
#[test]
fn an_index_override_the_material_cannot_take_is_a_scene_error() {
    let spec = |index| MaterialSpec {
        linked_design: Some(DesignMaterialOverrides {
            refractive_index_override: Some(index),
            ..DesignMaterialOverrides::default()
        }),
        ..MaterialSpec::catalogue("Tourmaline")
    };
    let problem = resolve_scene_material(&spec(1.01), &[]).expect_err("refused");
    assert!(
        matches!(&problem, SceneError::InvalidMaterial(text) if text.contains("Tourmaline")),
        "{problem:?}"
    );
    let traced = resolve_scene_material(&spec(1.70), &[]).expect("resolves");
    assert!((traced.dispersion.n_d() - 1.70).abs() < 1e-6);
    let own = GemMaterial::by_name("Tourmaline")
        .expect("Tourmaline")
        .dispersion;
    let shift = 1.70 - f64::from(own.evaluate(589.3));
    for nm in [420.0_f32, 589.3, 620.0] {
        let error =
            f64::from(traced.dispersion.evaluate(nm)) - (f64::from(own.evaluate(nm)) + shift);
        assert!(error.abs() < 2e-6, "{nm} nm: {error:e}");
    }
}

#[test]
fn a_linked_designs_color_variant_reaches_the_traced_material_with_its_pleochroism() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    let variant = pleochroma_cut_core::material::VariantChoice {
        key: "sapphire.test".to_owned(),
        label: "Test Pink".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(550.0, 1500.5, 0.35)],
            vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 6.0,
    };
    let selection = MaterialSelection::none().with_color_variant(Some(variant.clone()));
    let linked = DesignMaterialOverrides::from_selection(&selection);
    assert_eq!(linked.color_variant.as_ref(), Some(&variant));
    let spec = MaterialSpec {
        linked_design: Some(linked),
        ..MaterialSpec::catalogue("Sapphire")
    };
    let traced = resolve_scene_material(&spec, &[]).expect("resolves");
    assert_eq!(traced.name, "Sapphire");
    assert!(traced.absorption.is_pleochroic);
    assert_eq!(traced.absorption.o_ray, variant.absorption.o_ray);
    assert_eq!(traced.absorption.e_ray, variant.absorption.e_ray);
    assert_eq!(traced.absorption_unit, AbsorptionUnit::PerMm);
    // The same design without its variant keeps the host's own color.
    let plain = MaterialSpec {
        linked_design: Some(DesignMaterialOverrides::default()),
        ..spec
    };
    let own = resolve_scene_material(&plain, &[]).expect("resolves");
    assert_ne!(traced.absorption, own.absorption);
}
