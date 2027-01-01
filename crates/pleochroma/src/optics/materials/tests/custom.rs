//! Tests for the builder-style opt-in constructors: the per-species scattering
//! arm coverage and [`GemMaterial::new_custom`]'s dispersion-delta convention.

use crate::optics::{
    dispersion::DispersionModel,
    materials::{CrystalSystem, GemMaterial, MaterialProblem, OpticalCharacter},
};

/// `validate` accepts every built-in and refuses the scattering values the read-site clamps repair.
#[test]
fn validate_refuses_hostile_scattering_values() {
    for material in GemMaterial::all_materials() {
        assert_eq!(material.validate(), Ok(()), "{}", material.name);
    }
    let base = GemMaterial::sapphire().with_scattering(0.5, 0.4);
    assert_eq!(base.validate(), Ok(()));
    for g in [1.0, -1.0, 1.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            base.clone().with_scattering(0.5, g).validate(),
            Err(MaterialProblem::ScatteringAsymmetry),
            "g = {g}"
        );
    }
    for sigma_s in [-0.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            base.clone().with_scattering(sigma_s, 0.4).validate(),
            Err(MaterialProblem::ScatteringCoefficient),
            "sigma_s = {sigma_s}"
        );
    }
}

/// `validate` reports each crystal-data problem with its own variant.
#[test]
fn validate_refuses_hostile_crystal_data() {
    use glam::Vec3;
    let base = GemMaterial::sapphire();
    for axis in [Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 1.0), Vec3::INFINITY] {
        let mut m = base.clone();
        m.c_axis = axis;
        assert_eq!(m.validate(), Err(MaterialProblem::CrystalAxis), "{axis}");
    }
    let mut m = base.clone();
    m.alpha_axis = Some(Vec3::new(0.0, f32::NAN, 0.0));
    assert_eq!(m.validate(), Err(MaterialProblem::CrystalAxis));

    let probe = GemMaterial::new_custom("Probe", 1.2, 0.0, -0.5, [0.0; 3]);
    assert_eq!(probe.validate(), Err(MaterialProblem::Birefringence));
    let mut m = base;
    m.birefringence_delta = f32::NAN;
    assert_eq!(m.validate(), Err(MaterialProblem::Birefringence));

    let mut m = GemMaterial::by_name("Andalusite").expect("built-in");
    assert_eq!(m.validate(), Ok(()));
    m.biaxial_delta_beta_alpha = Some(m.birefringence_delta + 0.01);
    assert_eq!(m.validate(), Err(MaterialProblem::BiaxialOffsets));
    m.biaxial_delta_beta_alpha = Some(-0.001);
    assert_eq!(m.validate(), Err(MaterialProblem::BiaxialOffsets));
}

#[test]
fn material_checks_every_principal_axis_and_crossings_between_samples() {
    let curve = |a| DispersionModel::Cauchy { a, b: 0.0, c: 0.0 };
    let mut host = GemMaterial::by_name("Andalusite").unwrap();
    host.dispersion = curve(1.5);
    host.biaxial_principal_dispersion = None;
    host.biaxial_delta_beta_alpha = Some(1.5);
    host.birefringence_delta = 1.5;
    assert_eq!(host.validate(), Err(MaterialProblem::PrincipalIndices));
    host.biaxial_delta_beta_alpha = Some(0.5);
    assert_eq!(
        host.validate(),
        Ok(()),
        "a principal index of exactly one is valid"
    );
    host.biaxial_delta_beta_alpha = Some(0.02);
    host.birefringence_delta = 0.04;
    let valid = [curve(1.48), curve(1.5), curve(1.52)];
    for axis in 0..3 {
        for invalid in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            let mut vars = valid;
            vars[axis] = curve(invalid);
            host.dispersion = vars[1];
            host.biaxial_principal_dispersion = Some([vars[0], vars[2]]);
            assert_eq!(
                host.validate(),
                Err(MaterialProblem::PrincipalIndices),
                "{axis} {invalid}"
            );
        }
    }
    host.dispersion = curve(1.5);
    // Gamma's index minus beta is a parabola in inverse wavelength squared. Its minimum
    // occurs at 502.5 nm, below beta by 1e-5, even though both adjacent 5 nm bins are above.
    let at = (1.0_f32 / 0.5025).powi(2);
    let narrow = DispersionModel::Cauchy {
        a: at.mul_add(at, 1.5) - 1e-5,
        b: -2.0 * at,
        c: 1.0,
    };
    assert!(narrow.evaluate(500.0) > 1.5 && narrow.evaluate(505.0) > 1.5);
    assert!(narrow.evaluate(502.5) < 1.5);
    host.biaxial_principal_dispersion = Some([valid[0], narrow]);
    assert_eq!(host.validate(), Err(MaterialProblem::PrincipalIndices));
    host.biaxial_principal_dispersion = Some([valid[0], valid[2]]);
    assert_eq!(host.validate(), Ok(()));
    host.biaxial_principal_dispersion = None;
    host.dispersion = DispersionModel::Sellmeier1 { b1: 3e38, c1: 0.1 };
    assert!(host.dispersion.evaluate(380.0).is_infinite());
    assert_eq!(host.validate(), Err(MaterialProblem::PrincipalIndices));
}

/// A `beta_ray` is read only on a biaxial host, so `validate` refuses it on any other and
/// accepts it on a biaxial one; the swatch then mixes three sets exactly where the tracers do.
#[test]
fn validate_refuses_a_third_band_set_on_a_host_that_is_not_biaxial() {
    use crate::{
        color::body_color::{Illuminant, body_colors},
        optics::absorption::{AbsorptionBand, AbsorptionTensor},
    };
    let band = || vec![AbsorptionBand::energy(500.0, 2_000.0, 1.0)];
    let three_sets = || AbsorptionTensor::biaxial(band(), band(), band());

    for mut host in [GemMaterial::sapphire(), GemMaterial::diamond()] {
        host.absorption = three_sets();
        assert_eq!(
            host.validate(),
            Err(MaterialProblem::BetaRayWithoutBiaxialHost),
            "{}",
            host.name
        );
    }

    let mut tanzanite = GemMaterial::by_name("Tanzanite").expect("built-in");
    tanzanite.absorption = three_sets();
    assert_eq!(tanzanite.validate(), Ok(()));
    let colors = body_colors(&tanzanite.absorption, 5.0, Illuminant::D65);
    assert!(colors.beta_ray.is_some());

    let mut sapphire = GemMaterial::sapphire();
    sapphire.absorption = AbsorptionTensor::uniaxial(band(), band());
    assert_eq!(sapphire.validate(), Ok(()));
    let colors = body_colors(&sapphire.absorption, 5.0, Illuminant::D65);
    assert!(colors.beta_ray.is_none());

    for material in GemMaterial::all_materials() {
        assert!(
            material.absorption.beta_ray.is_none() || material.biaxial_delta_beta_alpha.is_some(),
            "{}",
            material.name
        );
        assert_eq!(material.validate(), Ok(()), "{}", material.name);
    }
    assert!(
        MaterialProblem::BetaRayWithoutBiaxialHost
            .to_string()
            .contains("biaxial")
    );
}

/// The D65 XYZ (white `y = 1`) of the transmission `t(nm)`: a 1 nm Riemann sum from 380 to
/// 780 nm over the published observer and illuminant tables, written here so the reference
/// does not use the body-color integrator.
fn d65_xyz(t: impl Fn(f64) -> f64) -> [f64; 3] {
    use crate::color::{body_color::Illuminant, cie1931::cie_1931_cmf};
    let (mut sum, mut white_y) = ([0.0_f64; 3], 0.0_f64);
    for nm in 380_u16..=780 {
        let power = Illuminant::D65.spectral_power(f64::from(nm));
        let cmf = cie_1931_cmf(f32::from(nm)).map(f64::from);
        for (total, bar) in sum.iter_mut().zip(cmf) {
            *total = (t(f64::from(nm)) * power).mul_add(bar, *total);
        }
        white_y = power.mul_add(cmf[1], white_y);
    }
    sum.map(|total| total / white_y)
}

/// The three swatches of a biaxial host come each from its own spectrum. With
/// three identical band sets, a middle swatch taken from the first or the last spectrum passed.
#[test]
fn the_beta_swatch_is_the_beta_spectrum_and_no_other() {
    use crate::{
        color::body_color::{BodyColor, Illuminant, body_colors},
        optics::absorption::{AbsorptionBand, AbsorptionTensor},
    };
    const PATH_MM: f64 = 5.0;
    let centres_nm = [450.0_f32, 540.0, 620.0];
    let bands = centres_nm.map(|c| vec![AbsorptionBand::new(c, 30.0, 1.0)]);
    let centres = centres_nm.map(f64::from);
    // Beer-Lambert through the path, for a Gaussian of peak 1 per mm and sigma 30 nm.
    let transmission = |centre: f64, nm: f64| {
        let t = (nm - centre) / 30.0;
        (-(-0.5 * t * t).exp() * PATH_MM).exp()
    };
    let [alpha, beta, gamma] = centres.map(|c| d65_xyz(|nm| transmission(c, nm)));
    let apart = |a: [f64; 3], b: [f64; 3]| (0..3).any(|i| (a[i] - b[i]).abs() > 0.02);
    assert!(apart(alpha, beta) && apart(beta, gamma) && apart(alpha, gamma));
    let near = |color: &BodyColor, expected: [f64; 3], what: &str| {
        for (got, want) in color.xyz.iter().zip(expected) {
            assert!(
                (got - want).abs() < 1e-5,
                "{what}: {:?} vs {expected:?}",
                color.xyz
            );
        }
    };

    let [o, b, e] = bands;
    let mut host = GemMaterial::by_name("Tanzanite").expect("built-in");
    host.absorption = AbsorptionTensor::biaxial(o.clone(), b.clone(), e.clone());
    assert_eq!(host.validate(), Ok(()));
    let colors = body_colors(&host.absorption, PATH_MM, Illuminant::D65);
    near(&colors.o_ray, alpha, "alpha");
    near(&colors.e_ray, gamma, "gamma");
    near(
        &colors.beta_ray.expect("a biaxial host"),
        beta,
        "the middle ray",
    );
    let mean = d65_xyz(|nm| centres.map(|c| transmission(c, nm)).iter().sum::<f64>() / 3.0);
    near(&colors.unpolarised, mean, "unpolarised");

    // Uniaxial: no third swatch. A uniaxial host refuses the third set.
    let two = body_colors(
        &AbsorptionTensor::uniaxial(o.clone(), e.clone()),
        PATH_MM,
        Illuminant::D65,
    );
    assert!(two.beta_ray.is_none());
    near(&two.o_ray, alpha, "uniaxial o");
    near(&two.e_ray, gamma, "uniaxial e");
    let mut sapphire = GemMaterial::sapphire();
    sapphire.absorption = AbsorptionTensor::biaxial(o, b, e);
    assert_eq!(
        sapphire.validate(),
        Err(MaterialProblem::BetaRayWithoutBiaxialHost)
    );
}

/// A NaN, infinite or negative absorption triple builds a colorless `new_custom` material.
#[test]
fn new_custom_sanitises_the_absorption_triple() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -3.0] {
        let m = GemMaterial::new_custom("Probe", 1.6, 0.01, 0.0, [bad, bad, bad]);
        assert!(
            m.absorption.o_ray.iter().all(|b| b.peak == 0.0),
            "{bad} must count as 0"
        );
    }
}

/// Scattering divides by the path scale, so `with_absorption_path_scale` ignores a non-finite or
/// non-positive value (the previous scale stays) and takes a positive one.
#[test]
fn the_absorption_path_scale_builder_ignores_degenerate_values() {
    let base = GemMaterial::sapphire().with_absorption_path_scale(1.5);
    assert_eq!(base.absorption_path_scale, 1.5);
    for bad in [0.0, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let kept = base.clone().with_absorption_path_scale(bad);
        assert_eq!(kept.absorption_path_scale, 1.5, "{bad} must be ignored");
    }
    let fresh = GemMaterial::sapphire().with_absorption_path_scale(f32::NAN);
    assert_eq!(fresh.absorption_path_scale, 1.0);
    assert_eq!(
        base.with_absorption_path_scale(2.25).absorption_path_scale,
        2.25
    );
}

/// Every built-in needs its own `recommended_scattering` arm, keyed by its exact
/// `all_materials()` name. A name without an arm silently falls through to the generic
/// default. `GemMaterial::recommended_scattering_arm` returns `None` for such a name, so a
/// species whose numbers equal the default is still detected.
#[test]
fn every_builtin_has_an_explicit_scattering_arm() {
    for material in GemMaterial::all_materials() {
        assert!(
            GemMaterial::recommended_scattering_arm(&material.name).is_some(),
            "{} has no explicit recommended_scattering arm -- it silently falls \
                 through to the generic default",
            material.name
        );
    }
}
/// `new_custom`'s `dispersion_delta` is the Fraunhofer F-C interval: `n(486.1nm) - n(656.3nm)`
/// on the constructed material equals the requested delta. Checked across several deltas,
/// including a large one where a wrong conversion factor would show clearly.
#[test]
fn new_custom_dispersion_delta_measures_exactly_at_f_and_c() {
    for dispersion_delta in [0.005f32, 0.010, 0.02564, 0.05] {
        let material =
            GemMaterial::new_custom("F-C probe", 1.6, dispersion_delta, 0.0, [0.0, 0.0, 0.0]);
        let n_f = material.dispersion.evaluate(486.1);
        let n_c = material.dispersion.evaluate(656.3);
        let measured = n_f - n_c;
        assert!(
            (measured - dispersion_delta).abs() < 1e-4,
            "requested F-C delta {dispersion_delta} but measured {measured} \
                 (n_F={n_f}, n_C={n_c})"
        );
    }
}
/// The mean refractive index (`mean_ri`) must be preserved exactly at the sodium D
/// line regardless of `dispersion_delta` -- the F-C conversion factor changes how
/// steeply `n(lambda)` varies away from D, not its value AT D (the Cauchy `a` term
/// is solved to compensate exactly, per `new_custom`'s own formula).
#[test]
fn new_custom_preserves_mean_ri_at_sodium_d_line_regardless_of_dispersion_delta() {
    for dispersion_delta in [0.0f32, 0.01, 0.03] {
        let material =
            GemMaterial::new_custom("D-line probe", 1.72, dispersion_delta, 0.0, [0.0, 0.0, 0.0]);
        let n_d = material.dispersion.evaluate(589.3);
        assert!(
            (n_d - 1.72).abs() < 1e-4,
            "dispersion_delta={dispersion_delta}: n_d should stay 1.72, got {n_d}"
        );
    }
}

/// A custom material built from a model keeps that model exactly (a Sellmeier curve is
/// not flattened to the Cauchy fit `new_custom` builds), reports the model's `n_d`, and
/// differs from `new_custom` in nothing else.
#[test]
fn new_custom_with_dispersion_keeps_the_model_and_its_n_d() {
    let model = GemMaterial::by_name("Glass (N-BK7)")
        .expect("N-BK7 is a built-in")
        .dispersion;
    assert!(
        matches!(model, DispersionModel::Sellmeier3 { .. }),
        "test premise: N-BK7 is a three-term Sellmeier"
    );
    let material = GemMaterial::new_custom_with_dispersion("BK7 copy", model, 0.0, [0.0; 3]);
    assert_eq!(material.dispersion, model);
    assert_eq!(
        material.dispersion.evaluate(589.3).to_bits(),
        model.n_d().to_bits()
    );
    assert!((model.n_d() - 1.5168).abs() < 0.002, "{}", model.n_d());

    let mut expected = GemMaterial::new_custom("BK7 copy", model.n_d(), 0.0, 0.0, [0.0; 3]);
    expected.dispersion = model;
    assert_eq!(material, expected);
}

/// The crystal system, optical character and color come from the same rules as
/// `new_custom`; the Cauchy curve `new_custom` builds is reproduced by passing it back in.
#[test]
fn new_custom_with_dispersion_derives_the_rest_like_new_custom() {
    let model = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0,
    };
    let uniaxial = GemMaterial::new_custom_with_dispersion("Probe", model, -0.008, [0.2, 0.4, 2.8]);
    assert_eq!(uniaxial.crystal_system, CrystalSystem::Trigonal);
    assert_eq!(
        uniaxial.optical_character,
        OpticalCharacter::UniaxialNegative
    );
    assert_eq!(
        uniaxial.birefringence_delta.to_bits(),
        (-0.008_f32).to_bits()
    );
    assert_ne!(
        uniaxial.absorption,
        GemMaterial::new_custom("Probe", 1.7, 0.0, 0.0, [0.0; 3]).absorption,
        "the color reaches the absorption"
    );

    let simple = GemMaterial::new_custom("Same", 1.62, 0.02, 0.0, [0.0; 3]);
    let rebuilt = GemMaterial::new_custom_with_dispersion("Same", simple.dispersion, 0.0, [0.0; 3]);
    assert_eq!(
        rebuilt, simple,
        "a Cauchy fit passed back in changes nothing"
    );
}

/// A body-color variant changes ONLY the absorption: a yellow sapphire keeps
/// sapphire's own name, dispersion, birefringence and c-axis bit for bit, and its
/// absorption becomes exactly the isotropic band set the yellow preset expands to.
#[test]
fn with_body_color_changes_only_the_absorption() {
    let yellow = crate::optics::materials::body_color::BODY_COLOR_PRESETS[5];
    assert_eq!(
        yellow.key, "yellow",
        "test premise: index 5 is the yellow preset"
    );
    let base = GemMaterial::sapphire();
    let colored = base.clone().with_body_color(yellow.absorption_rgb);

    assert_eq!(colored.name, base.name);
    assert_eq!(colored.dispersion, base.dispersion);
    assert_eq!(
        colored.birefringence_delta.to_bits(),
        base.birefringence_delta.to_bits()
    );
    assert_eq!(
        colored.c_axis.to_array().map(f32::to_bits),
        base.c_axis.to_array().map(f32::to_bits)
    );
    assert_ne!(
        colored.absorption, base.absorption,
        "the color variant must actually change the absorption"
    );
    assert_eq!(
        colored.absorption,
        crate::optics::absorption::AbsorptionTensor::isotropic(
            crate::optics::absorption::legacy_rgb_bands(yellow.absorption_rgb)
        )
    );
    // Every other field too: restoring the base absorption must give back the base
    // material exactly.
    let mut restored = colored;
    restored.absorption = base.absorption.clone();
    assert_eq!(restored, base);
}
