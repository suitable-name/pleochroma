//! Tests of the Bragg wavelength and spectral profile: the lattice formulas, the profile and its
//! eight-channel form, the majorant, the mirror reflection and the deterministic domain map.

use super::{
    bragg::{
        BraggParams, BraggStructure, LAMELLA_INDEX, MIN_SECOND_ORDER_NM, bragg_reflect,
        bragg_wavelength_nm, lamella_wavelength_nm, opal_bragg_ratio, opal_diameter_nm,
        opal_effective_index, opal_wavelength_nm, profile_bound, spectral_profile,
        spectral_profile_x8,
    },
    bragg_tests::opal_structure,
    domains::{active_domain_at, cell_of, domain_at, domain_of_cell, seed_point},
};
use crate::cast::f64_to_f32;
use glam::Vec3;

fn relative_error(value: f32, expected: f64) -> f64 {
    ((f64::from(value) - expected) / expected).abs()
}

/// `mosaic == 0` is a valid structure, and its platelet density is finite (no 0/0).
#[test]
fn a_zero_width_mirror_has_a_finite_density() {
    use crate::optics::inclusions::platelet::{ggx_d, platelet_pdf};
    assert_eq!(ggx_d(1.0, 0.0).to_bits(), 0.0_f32.to_bits());
    let w_i = Vec3::new(0.6, 0.0, -0.8);
    let reflected = bragg_reflect(w_i, Vec3::Z, 0.0, 0.3, 0.7);
    assert!(platelet_pdf(w_i, Vec3::Z, 0.0, reflected).is_finite());
}

/// `sigma` is `sigma_with_kappa` of the structure's own kappa bit for bit, and each lane of the
/// eight-wide form is within 4 ULP of the scalar value at that wavelength.
#[test]
fn sigma_delegates_and_the_x8_lanes_match_the_scalar() {
    let structure = opal_structure(11);
    let domain = (0..64)
        .find_map(|i| active_domain_at(&structure, Vec3::splat(i as f32 * 0.37)))
        .expect("coverage 0.8 gives an active domain within 64 probes");
    let kappa = structure.kappa();
    let cos_theta = 0.9;
    let lambdas = [440.0, 470.0, 500.0, 530.0, 560.0, 590.0, 620.0, 680.0];
    for lambda in lambdas {
        assert_eq!(
            structure.sigma(&domain, cos_theta, lambda).to_bits(),
            structure
                .sigma_with_kappa(kappa, &domain, cos_theta, lambda)
                .to_bits()
        );
    }
    let lanes = structure.sigma_x8_with_kappa(kappa, &domain, cos_theta, &lambdas);
    for (lane, lambda) in lanes.into_iter().zip(lambdas) {
        let scalar = structure.sigma_with_kappa(kappa, &domain, cos_theta, lambda);
        let ulp = f32::EPSILON * scalar.abs().max(f32::MIN_POSITIVE);
        assert!(
            (lane - scalar).abs() <= 4.0 * ulp,
            "lambda {lambda}: lane {lane} scalar {scalar}"
        );
    }
}

#[test]
fn opal_bragg_wavelength_follows_the_lattice_formula() {
    // n_eff^2 = 0.74 * 1.45^2 + 0.26 * 1.365^2, lambda_B(0) = 2 sqrt(2/3) D n_eff.
    let spheres = 0.74f64 * 1.45 * 1.45;
    let voids = 0.26f64 * 1.365 * 1.365;
    let n_eff = (spheres + voids).sqrt();
    assert!(relative_error(opal_effective_index(), n_eff) < 1e-6);
    let ratio = 2.0 * (2.0f64 / 3.0).sqrt() * n_eff;
    assert!(relative_error(opal_bragg_ratio(), ratio) < 1e-6);
    // About 2.33 D: D = 200 nm is blue, D = 270 nm red.
    assert!((opal_bragg_ratio() - 2.33).abs() < 0.01);
    assert!((opal_wavelength_nm(200.0) - 466.0).abs() < 2.0);
    assert!((opal_wavelength_nm(270.0) - 630.0).abs() < 2.0);
    assert!(relative_error(opal_diameter_nm(opal_wavelength_nm(240.0)), 240.0) < 1e-6);
}

#[test]
fn labradorite_bragg_wavelength_follows_two_n_d() {
    assert!(relative_error(lamella_wavelength_nm(193.0), 2.0 * 1.56 * 193.0) < 1e-6);
    assert!((LAMELLA_INDEX - 1.56).abs() < 1e-6);
    // The published pair period of 193 nm gives the yellow of the paper (597 nm) to within 1 %.
    assert!((lamella_wavelength_nm(193.0) - 597.0).abs() / 597.0 < 0.01);
    // 150 nm is blue, 250 nm is at the red edge.
    assert!(lamella_wavelength_nm(150.0) < 480.0);
    assert!(lamella_wavelength_nm(250.0) > 760.0);
}

#[test]
fn the_bragg_wavelength_shortens_with_the_cosine_of_the_angle() {
    let lambda_b0 = 600.0f32;
    for angle_deg in [0.0f64, 15.0, 30.0, 60.0] {
        let expected = 600.0 * angle_deg.to_radians().cos();
        // The cosine of a test angle fits an f32.
        let got = bragg_wavelength_nm(lambda_b0, f64_to_f32(angle_deg.to_radians().cos()));
        assert!(relative_error(got, expected) < 1e-6, "{angle_deg}: {got}");
    }
    // The sign of the normal does not matter.
    assert_eq!(
        bragg_wavelength_nm(600.0, -0.5),
        bragg_wavelength_nm(600.0, 0.5)
    );
}

#[test]
fn the_spectral_profile_peaks_at_the_bragg_wavelength_with_the_stated_width() {
    let purity = 0.05;
    assert!((spectral_profile(550.0, 550.0, purity) - 1.0).abs() < 1e-6);
    let one_sigma = 550.0 * (1.0 + purity);
    assert!((spectral_profile(one_sigma, 550.0, purity) - (-0.5f32).exp()).abs() < 1e-5);
    assert!(spectral_profile(700.0, 550.0, purity) < 1e-6);
    // The second order shows while lambda_B / 2 >= 380 nm: a peak at 400 nm of 0.3.
    assert!((spectral_profile(400.0, 800.0, purity) - 0.3).abs() < 1e-4);
    // ... and is gone below it.
    assert!(spectral_profile(350.0, 700.0, purity) < 1e-6);
    assert_eq!(spectral_profile(500.0, 0.0, purity), 0.0);
}

/// The eight-channel profile is the scalar profile per channel up to the few ULP of the vector
/// exponential, with and without the second order, and zero for a non-positive Bragg wavelength.
#[test]
fn the_eight_channel_profile_matches_the_scalar_profile() {
    let mut state = 0x9E37_79B9_u32;
    let mut unit = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f32::from(u16::try_from(state >> 16).expect("sixteen bits")) / 65_536.0
    };
    let mut with_second = 0;
    let mut without_second = 0;
    for _ in 0..500 {
        let lambdas: [f32; 8] = std::array::from_fn(|_| unit().mul_add(400.0, 380.0));
        let lambda_b = unit().mul_add(700.0, 300.0);
        let purity = unit().mul_add(0.29, 0.01);
        if 0.5 * lambda_b >= MIN_SECOND_ORDER_NM {
            with_second += 1;
        } else {
            without_second += 1;
        }
        let wide = spectral_profile_x8(&lambdas, lambda_b, purity);
        for (k, &lambda) in lambdas.iter().enumerate() {
            let scalar = spectral_profile(lambda, lambda_b, purity);
            let tolerance = if scalar < 1e-6 { 1e-12 } else { 4e-6 * scalar };
            assert!(
                (wide[k] - scalar).abs() <= tolerance,
                "channel {k} at {lambda} nm, lambda_b {lambda_b}, purity {purity}: {} vs {scalar}",
                wide[k]
            );
        }
    }
    assert!(
        with_second > 50 && without_second > 50,
        "both branches are exercised"
    );
    let lambdas = [450.0, 480.0, 510.0, 540.0, 570.0, 600.0, 630.0, 660.0];
    assert_eq!(spectral_profile_x8(&lambdas, 0.0, 0.05), [0.0; 8]);
    assert_eq!(spectral_profile_x8(&lambdas, -10.0, 0.05), [0.0; 8]);
}

#[test]
fn the_majorant_bounds_the_coefficient_everywhere() {
    for structure in [
        opal_structure(3),
        BraggStructure::new(BraggParams {
            seed: 4,
            cell_size: 0.1,
            lambda_range_nm: (500.0, 820.0),
            purity: 0.3,
            coverage: 1.0,
            peak_reflectance: 0.9,
            mosaic: 0.0,
            normal: Vec3::Z,
        }),
    ] {
        let bound = structure.majorant();
        assert!(bound >= structure.kappa());
        for i in 0..400u32 {
            let p = Vec3::new(i as f32 * 0.037, i as f32 * -0.021, i as f32 * 0.013);
            let domain = domain_at(&structure, p);
            for cos in [0.0f32, 0.2, 0.5, 0.8, 1.0] {
                for step in 0..=80u8 {
                    let lambda = f32::from(step).mul_add(5.0, 380.0);
                    let sigma = structure.sigma(&domain, cos, lambda);
                    assert!(sigma <= bound * (1.0 + 1e-6), "{sigma} > {bound}");
                }
            }
        }
    }
}

/// The scalar profile stays at or below the tight bound, and every lane of the eight-channel
/// profile within 1e-4 of it (the vector exponential's rounding), for every purity, peak and
/// wavelength scanned.
#[test]
fn the_profile_never_exceeds_its_bound() {
    for purity in [0.02f32, 0.05, 0.1, 0.2, 0.35, 0.5] {
        let bound = profile_bound(purity, true);
        let wide_bound = bound * (1.0 + 1.0e-4);
        for peak_step in 0..=185u16 {
            let peak = f32::from(peak_step).mul_add(7.0, 300.0);
            for chunk in 0..800u16 {
                let base = f32::from(chunk).mul_add(2.0, 200.0);
                let lambdas =
                    [0.0f32, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0].map(|k| k.mul_add(0.25, base));
                let wide = spectral_profile_x8(&lambdas, peak, purity);
                for (k, &lambda) in lambdas.iter().enumerate() {
                    let scalar = spectral_profile(lambda, peak, purity);
                    assert!(
                        scalar <= bound,
                        "{scalar} > {bound} at {lambda} nm, peak {peak}, purity {purity}"
                    );
                    assert!(
                        wide[k] <= wide_bound,
                        "{} > {wide_bound} at {lambda} nm, peak {peak}, purity {purity}",
                        wide[k]
                    );
                }
            }
        }
    }
}

#[test]
fn the_bound_is_tight_for_a_pure_structure() {
    let pure = profile_bound(0.05, true);
    assert!((1.0..1.0 + 1e-6).contains(&pure), "{pure}");
    assert!((profile_bound(0.05, false) - 1.0).abs() < 1e-9);
    assert!((profile_bound(0.0, true) - 1.3).abs() < 1e-6);
    assert!((profile_bound(f32::NAN, true) - 1.3).abs() < 1e-6);
}

#[test]
fn kappa_is_the_log_reflectance_over_the_domain_size() {
    let s = BraggStructure::new(BraggParams {
        seed: 1,
        cell_size: 0.2,
        lambda_range_nm: (500.0, 600.0),
        purity: 0.05,
        coverage: 1.0,
        peak_reflectance: 0.5,
        mosaic: 0.0,
        normal: Vec3::ZERO,
    });
    assert!((s.kappa() - (-(0.5f32).ln() / 0.2)).abs() < 1e-5);
}

#[test]
fn a_reflection_without_mosaic_is_the_exact_mirror() {
    let g = Vec3::new(0.2, 0.9, -0.3).normalize();
    for (i, w) in [Vec3::X, Vec3::new(0.4, -0.8, 0.2).normalize(), -Vec3::Z]
        .into_iter()
        .enumerate()
    {
        let expected = w - 2.0 * w.dot(g) * g;
        let step = 0.2 * i as f32;
        let got = bragg_reflect(w, g, 0.0, 0.1 + step, 0.7);
        assert!((got - expected).length() < 1e-6, "{got} vs {expected}");
    }
}

#[test]
fn the_domain_map_is_a_pure_function_of_the_seed_and_the_point() {
    let a = opal_structure(1234);
    let b = opal_structure(1234);
    let other = opal_structure(1235);
    let mut differing = 0;
    for i in 0..10_000u32 {
        let y = (i % 91) as f32 * 0.071;
        let p = Vec3::new((i % 37) as f32 * 0.113, y - 3.0, (i / 100) as f32 * 0.059);
        let (da, db) = (domain_at(&a, p), domain_at(&b, p));
        assert_eq!(da, db);
        if domain_at(&other, p).id != da.id {
            differing += 1;
        }
    }
    assert!(differing > 9_900, "a new seed is a new map: {differing}");
}

#[test]
fn a_seed_point_belongs_to_its_own_domain() {
    let s = opal_structure(77);
    for i in 0..500i32 {
        let cell = [i % 7 - 3, i % 11 - 5, i % 13 - 6];
        let p = seed_point(&s, cell);
        assert_eq!(
            cell_of(s.cell_size, p),
            cell,
            "the jitter stays in the cell"
        );
        assert_eq!(domain_at(&s, p).cell, cell);
        assert_eq!(domain_at(&s, p), domain_of_cell(&s, cell));
    }
}
