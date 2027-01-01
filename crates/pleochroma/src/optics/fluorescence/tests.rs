//! Tests of the fluorescence emitter data and the vertex sampling (split out of
//! `fluorescence.rs` to keep that file short).

use super::*;
use crate::cast::f32_to_usize;

/// A ruby-like emitter: excitation bands at 410 nm (3500 cm^-1) and 556 nm
/// (2800 cm^-1), the Cr3+ R-line at 694 nm (FWHM 2 nm), `Phi = 0.9`.
fn ruby_like(peak: f32) -> FluorescentEmitter {
    FluorescentEmitter {
        excitation: vec![
            AbsorptionBand::energy(410.0, 3500.0, peak),
            AbsorptionBand::energy(556.0, 2800.0, peak),
        ],
        emission: vec![EmissionBand::new(694.0, 2.0, 1.0)],
        quantum_yield: 0.9,
    }
}

/// The table has one bin per nanometre of `[300, 780]`: the literal `BINS` is the
/// saturating cast of the wavelength span (a `const` cannot call the cast helper).
#[test]
fn the_bin_count_is_the_wavelength_span_in_nanometres() {
    assert_eq!(BINS, f32_to_usize(EMISSION_MAX_NM - EXCITATION_MIN_NM));
}

/// `floor_to_bin` is the floored saturating cast: negative and NaN inputs mean bin 0.
#[test]
fn floor_to_bin_floors_and_saturates_at_zero() {
    assert_eq!(floor_to_bin(0.0), 0);
    assert_eq!(floor_to_bin(3.99), 3);
    assert_eq!(floor_to_bin(-2.5), 0);
    assert_eq!(floor_to_bin(f32::NAN), 0);
}

#[test]
fn empty_fluorescence_is_inert() {
    let none = Fluorescence::default();
    assert!(none.is_empty());
    assert_eq!(none.pseudo_extinction(694.0), 0.0);
    assert_eq!(none.sample_excitation(694.0, 0.5, 0.5), None);
    assert!(Fluorescence::none().is_empty());
    assert_eq!(none, Fluorescence::new(Vec::new()));
}

#[test]
fn emission_density_integrates_to_one_even_for_a_widened_line() {
    // A 0.2 nm line is widened to 1 nm; its area must stay 1.
    let mut e = ruby_like(1.0);
    e.emission = vec![
        EmissionBand::new(692.9, 0.2, 1.0),
        EmissionBand::new(694.3, 0.2, 2.0),
    ];
    let area: f32 = (600..800)
        .flat_map(|i| (0..20).map(move |j| (j as f32).mul_add(0.05, i as f32)))
        .map(|l| e.emission_density(l) * 0.05)
        .sum();
    assert!((area - 1.0).abs() < 2e-3, "area {area}");
}

#[test]
fn pseudo_extinction_matches_brute_force_quadrature() {
    let e = ruby_like(0.8);
    let fl = Fluorescence::new(vec![e.clone()]);
    for lambda_em in [450.0f32, 560.0, 693.0, 694.0, 695.0] {
        // Independent of the table: fine quadrature of the analytic bands.
        let steps = (lambda_em - EXCITATION_MIN_NM) * 20.0;
        // lambda_em is at least 450, so the step count is positive and small.
        let n = f32_to_usize(steps);
        let area: f64 = (0..n)
            .map(|i| {
                let l = EXCITATION_MIN_NM + (i as f32 + 0.5) / 20.0;
                f64::from(e.excitation_absorption(l)) / 20.0
            })
            .sum();
        let expected = 0.9 * f64::from(e.emission_density(lambda_em)) * area;
        let got = f64::from(fl.pseudo_extinction(lambda_em));
        let tol = 2e-3 * expected.max(1e-3);
        assert!(
            (got - expected).abs() < tol,
            "{lambda_em}: {got} vs {expected}"
        );
    }
}

#[test]
fn excitation_samples_follow_the_absorption_bands_below_the_emission() {
    let fl = Fluorescence::new(vec![ruby_like(1.0)]);
    let mut near_410 = 0u32;
    let mut near_556 = 0u32;
    let n = 4000u32;
    for k in 0..n {
        let u = (k as f32 + 0.5) / n as f32;
        let l = fl.sample_excitation(694.0, 0.5, u).unwrap();
        assert!((EXCITATION_MIN_NM..694.0).contains(&l), "{l}");
        if (l - 410.0).abs() < 60.0 {
            near_410 += 1;
        }
        if (l - 556.0).abs() < 60.0 {
            near_556 += 1;
        }
    }
    // Both bands carry most of the weight; the 556 nm band is wider in nm.
    assert!(near_410 + near_556 > n * 9 / 10);
    assert!(near_556 > near_410, "{near_410} vs {near_556}");
    // Emission below the first band's reach: no excitation window at all.
    let blue = Fluorescence::new(vec![FluorescentEmitter {
        emission: vec![EmissionBand::new(305.0, 2.0, 1.0)],
        ..ruby_like(1.0)
    }]);
    assert!(blue.pseudo_extinction(450.0) < 1e-6);
}

/// Furnace energy test at the estimator level.
///
/// Phi = 1, emission spectrum equal to the excitation spectrum. With unit incident
/// radiance at every wavelength and no transmittance loss, the emitted spectral
/// power at `lambda_em` is `mu_f(lambda_em) * E[energy_ratio]` per unit path (the
/// expectation over the vertex's own `lambda_ex` sampling). Integrated over
/// `lambda_em`, that must equal the brute-force double integral
/// `Int f(l_em) Int_{300}^{l_em} alpha(l) l / l_em dl dl_em` of the analytic
/// bands to 1 %: the absorbed energy `Int alpha` times the mean `lambda_ex /
/// lambda_em` factor, and never more than the absorbed energy. A weight that were
/// doubled (`2 * energy_ratio`) doubles the left side and fails both checks.
#[test]
fn furnace_emitted_energy_is_absorbed_energy_times_the_stokes_factor() {
    let band = AbsorptionBand::new(450.0, 25.0, 0.3);
    let emitter = FluorescentEmitter {
        excitation: vec![band],
        // Emission spectrum equal to the excitation spectrum (same centre, same
        // width: FWHM = 2.35482 sigma).
        emission: vec![EmissionBand::new(450.0, 25.0 * FWHM_TO_SIGMA, 1.0)],
        quantum_yield: 1.0,
    };
    let fl = Fluorescence::new(vec![emitter.clone()]);

    let draws = 2000u32;
    let mut emitted_energy = 0.0f64;
    for lambda_em in 380..=780 {
        let lambda_em = lambda_em as f32;
        let mu_f = f64::from(fl.pseudo_extinction(lambda_em));
        if mu_f <= 0.0 {
            continue;
        }
        let mut ratio = 0.0f64;
        for k in 0..draws {
            let u = (k as f32 + 0.5) / draws as f32;
            if let Some(v) = sample_vertex(&fl, lambda_em, 0.5, u) {
                ratio += f64::from(v.energy_ratio);
            }
        }
        emitted_energy += mu_f * ratio / f64::from(draws);
    }

    // Brute force from the analytic bands, no tables.
    let mut expected = 0.0f64;
    let mut absorbed = 0.0f64;
    for i in 0..4800 {
        let l = (i as f32 + 0.5).mul_add(0.1, 300.0);
        absorbed = f64::from(emitter.excitation_absorption(l)).mul_add(0.1, absorbed);
    }
    for lambda_em in 380..=780 {
        let lambda_em = lambda_em as f32;
        let f = f64::from(emitter.emission_density(lambda_em));
        let mut inner = 0.0f64;
        // lambda_em is 380..=780, so the step count is a positive value below 5000.
        let inner_steps = f32_to_usize((lambda_em - 300.0) * 10.0);
        for i in 0..inner_steps {
            let l = (i as f32 + 0.5).mul_add(0.1, 300.0);
            inner = (f64::from(emitter.excitation_absorption(l)) * 0.1)
                .mul_add(f64::from(l / lambda_em), inner);
        }
        expected = f.mul_add(inner, expected);
    }
    let rel = (emitted_energy - expected).abs() / expected;
    assert!(
        rel < 0.01,
        "emitted {emitted_energy} vs expected {expected} ({rel})"
    );
    assert!(
        emitted_energy < absorbed * 1.01,
        "emitted {emitted_energy} exceeds the absorbed energy {absorbed}"
    );
    // And it is not trivially tiny: a real fraction of the absorbed energy.
    assert!(
        emitted_energy > 0.3 * absorbed,
        "{emitted_energy} vs {absorbed}"
    );
}

/// The camera-wavelength mixture is a proper density: with weight `1 / (400 p)`, the
/// weighted average of any integrand over the `hero_rand` stream is the plain
/// 380-780 nm average, for the flat integrand and a smooth one, and it puts about half
/// of the samples within a few nm of the emission line.
#[test]
fn camera_wavelength_mixture_is_unbiased_and_finds_the_line() {
    let fl = Fluorescence::new(vec![ruby_like(1.0)]);
    let n = 200_000u32;
    let (mut mean_w, mut mean_g, mut near_line) = (0.0f64, 0.0f64, 0u32);
    for k in 0..n {
        let h = (k as f32 + 0.5) / n as f32;
        let (lambda, w) = fl.camera_wavelength(h);
        assert!((380.0..=780.0).contains(&lambda), "{lambda}");
        mean_w += f64::from(w);
        let g = (-0.5 * ((lambda - 550.0) / 40.0).powi(2)).exp();
        mean_g = f64::from(w).mul_add(f64::from(g), mean_g);
        near_line += u32::from((lambda - 694.0).abs() < 4.0);
    }
    mean_w /= f64::from(n);
    mean_g /= f64::from(n);
    let exact_g: f64 = (380..780)
        .map(|i| (-0.5 * ((f64::from(i) + 0.5 - 550.0) / 40.0).powi(2)).exp())
        .sum::<f64>()
        / 400.0;
    assert!((mean_w - 1.0).abs() < 2e-3, "E[w] = {mean_w}");
    assert!(
        (mean_g - exact_g).abs() < 3e-3 * exact_g,
        "{mean_g} vs {exact_g}"
    );
    assert!(near_line > n * 4 / 10, "{near_line}");
    // No emitter: uniform, weight exactly 1.
    let none = Fluorescence::default();
    assert_eq!(none.camera_wavelength(0.25), (480.0, 1.0));
}

/// With `u_emitter = 1` the draw lands on the last emitter that can fire, and its
/// excitation wavelength does not depend on the other emitters.
#[test]
fn the_last_emitter_is_chosen_at_the_top_of_the_emitter_draw() {
    let first = ruby_like(1.0);
    let mut last = ruby_like(0.5);
    last.excitation = vec![AbsorptionBand::energy(480.0, 3000.0, 0.5)];
    let both = Fluorescence::new(vec![first, last.clone()]);
    let only_last = Fluorescence::new(vec![last]);
    let from_both = both.sample_excitation(694.0, 1.0, 0.5);
    assert!(from_both.is_some());
    assert_eq!(from_both, only_last.sample_excitation(694.0, 1.0, 0.5));
}

/// Emission centres outside the camera range keep the camera wavelength finite and in
/// range, and their density over 380-780 nm is far below one.
#[test]
fn emission_outside_the_camera_range_stays_bounded() {
    let mut e = ruby_like(1.0);
    e.emission = vec![
        EmissionBand::new(300.0, 2.0, 1.0),
        EmissionBand::new(850.0, 2.0, 1.0),
    ];
    let fl = Fluorescence::new(vec![e.clone()]);
    let (lambda, weight) = fl.camera_wavelength(0.75);
    assert!(
        lambda.is_finite() && (380.0..=780.0).contains(&lambda),
        "{lambda}"
    );
    assert!(weight.is_finite() && weight > 0.0, "{weight}");
    let area: f32 = (380..780).map(|i| e.emission_density(i as f32 + 0.5)).sum();
    assert!(area < 1.0, "area {area}");
}

/// The hoisted density function gives the same bits as the one-shot method.
#[test]
fn the_emission_density_function_matches_the_method() {
    let e = ruby_like(1.0);
    let density = e.emission_density_fn();
    for i in 0..=400u16 {
        let lambda = f32::from(i) + 380.0;
        assert_eq!(
            density(lambda).to_bits(),
            e.emission_density(lambda).to_bits()
        );
    }
}

#[test]
fn validate_rejects_bad_values() {
    assert!(Fluorescence::new(vec![ruby_like(1.0)]).validate().is_ok());
    let mut bad = ruby_like(1.0);
    bad.quantum_yield = 1.5;
    assert!(Fluorescence::new(vec![bad]).validate().is_err());
    let mut nan = ruby_like(1.0);
    nan.emission[0].centre_nm = f32::NAN;
    assert!(Fluorescence::new(vec![nan]).validate().is_err());
    assert!(
        Fluorescence::new(vec![ruby_like(1.0); 17])
            .validate()
            .is_err()
    );
    let mut many = ruby_like(1.0);
    many.excitation = vec![AbsorptionBand::new(450.0, 20.0, 1.0); 9];
    assert!(Fluorescence::new(vec![many]).validate().is_err());
}

fn excitation_test_area(got: f64, expected: f64, relative: f64) {
    let tolerance = relative.mul_add(expected.abs(), 2e-10);
    assert!(
        got.is_finite() && (got - expected).abs() < tolerance,
        "area {got} vs independent {expected}, tolerance {tolerance}"
    );
}

#[test]
fn narrow_excitation_has_the_same_area_at_every_sub_bin_position() {
    let sigma = 0.02_f32;
    let whole = f64::from(sigma) * (2.0 * std::f64::consts::PI).sqrt();
    for step in 0..=16 {
        let center = 449.75 + step as f32 / 16.0;
        let table = Excitation::new(&[AbsorptionBand::new(center, sigma, 1.0)]);
        excitation_test_area(table.area(700.0), whole, 2e-6);
        excitation_test_area(table.area(center), 0.5 * whole, 2e-6);
        excitation_test_area(table.area(center - 0.25), 0.0, 0.0);
        excitation_test_area(table.area(center + 0.25), whole, 2e-6);
        assert!(table.cumulative().windows(2).all(|p| p[0] <= p[1]));
        for u in [0.0, 1.0] {
            let sample = table.sample(700.0, u);
            assert!(
                (sample - center).abs() < 6.0 * sigma,
                "{center}, {u}: {sample}"
            );
        }
    }

    for center in [EXCITATION_MIN_NM, EMISSION_MAX_NM] {
        let at_edge = Excitation::new(&[AbsorptionBand::new(center, sigma, 1.0)]);
        excitation_test_area(at_edge.area(EMISSION_MAX_NM), 0.5 * whole, 2e-6);
    }
    let sigma_grid = 1.0 / 64.0;
    let whole_grid = f64::from(sigma_grid) * (2.0 * std::f64::consts::PI).sqrt();
    for (center, left_mass) in [
        (450.0 - sigma_grid, 0.841_344_746_068_543),
        (450.0 + sigma_grid, 0.158_655_253_931_457),
    ] {
        let shifted = Excitation::new(&[AbsorptionBand::new(center, sigma_grid, 1.0)]);
        let cdf = shifted.cumulative();
        excitation_test_area(cdf[150] - cdf[149], whole_grid * left_mass, 2e-6);
        excitation_test_area(cdf[151] - cdf[150], whole_grid * (1.0 - left_mass), 2e-6);
    }
    let narrow = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(450.5, sigma, 1.0)],
        emission: vec![EmissionBand::new(650.0, 1.0, 1.0)],
        quantum_yield: 1.0,
    }]);
    let expected_rate = whole * f64::from(FWHM_TO_SIGMA) / (2.0 * std::f64::consts::PI).sqrt();
    excitation_test_area(
        f64::from(narrow.pseudo_extinction(650.0)),
        expected_rate,
        2e-6,
    );
    assert!(
        (narrow
            .sample_excitation(650.0, 0.5, 0.5)
            .expect("positive vertex rate")
            - 450.5)
            .abs()
            < 5e-5
    );

    let sub_ulp = Excitation::new(&[AbsorptionBand::new(450.0, 1e-8, 1.0)]);
    let half_area = 0.5e-8 * (2.0 * std::f64::consts::PI).sqrt();
    assert!((sub_ulp.area(450.0) / half_area - 1.0).abs() < 2e-6);
    assert_eq!(sub_ulp.sample(450.0, 1.0), 450.0_f32.next_down());
}

#[test]
fn excitation_energy_and_wavelength_bands_integrate_in_nanometers() {
    use crate::optics::absorption::BandShape;

    let energy = AbsorptionBand::energy(451.375, 4.0, 2.0);
    let wavelength = AbsorptionBand::new(453.0, 2.5, 0.12);
    let bands = [energy, wavelength];
    let table = Excitation::new(&bands);
    let density = |lambda: f64| {
        bands
            .iter()
            .map(|band| {
                let center = f64::from(band.center_nm);
                let sigma = f64::from(band.width_nm);
                let d = match band.shape {
                    BandShape::GaussianWavelength => lambda - center,
                    BandShape::GaussianEnergy => 1e7 / lambda - 1e7 / center,
                };
                f64::from(band.peak) * (-0.5 * (d / sigma).powi(2)).exp()
            })
            .sum::<f64>()
    };
    for edge in [450.875_f32, 451.375, 451.5, 454.0, 460.0] {
        let start = 430.0;
        let steps = 150_000;
        let step = (f64::from(edge) - start) / f64::from(steps);
        let reference: f64 = (0..steps)
            .map(|i| density((f64::from(i) + 0.5).mul_add(step, start)) * step)
            .sum();
        excitation_test_area(table.area(edge), reference, 3e-6);
    }

    let remote = Excitation::new(&[AbsorptionBand::new(1e30, 1e30, 1.0)]);
    excitation_test_area(remote.area(500.0), 200.0 * (-0.5_f64).exp(), 2e-6);
    let broad = Excitation::new(&[AbsorptionBand::energy(1e-20, 1e30, 1.0)]);
    let z = 1e7 / (f64::from(1e-20_f32) * f64::from(1e30_f32 / FWHM_TO_SIGMA));
    excitation_test_area(broad.area(500.0), 200.0 * (-0.5 * z * z).exp(), 2e-6);
    let empty = Excitation::new(&[AbsorptionBand::new(450.0, 0.02, 0.0)]);
    assert_eq!(empty.area(700.0), 0.0);
}

#[test]
fn narrow_excitation_conditional_sampling_matches_analytic_frequencies() {
    use crate::optics::raytracer::sampling::{hash_u32, unit_from_u32};

    let table = Excitation::new(&[AbsorptionBand::new(450.0, 0.02, 1.0)]);
    let batches = 32_u32;
    let samples = 4096_u32;
    let mut totals = [0.0_f64; 3];
    let mut squared = [0.0_f64; 3];
    for batch in 0..batches {
        let seed = hash_u32(0xD4EA_C710 ^ batch);
        let mut count = [0_u32; 3];
        for i in 0..samples {
            let u = unit_from_u32(hash_u32(seed ^ i.wrapping_mul(0x9E37_79B9)));
            let ex = table.sample(650.0, u);
            count[0] += u32::from((449.0..450.0).contains(&ex));
            count[1] += u32::from((450.0..451.0).contains(&ex));
            count[2] += u32::from(ex <= 450.01);
            assert!((449.0..451.0).contains(&ex));
        }
        for k in 0..3 {
            let mean = f64::from(count[k]) / f64::from(samples);
            totals[k] += mean;
            squared[k] = mean.mul_add(mean, squared[k]);
        }
    }
    // Normal CDF at 0 and 1/2 sigma. Rounding wavelengths can move a boundary
    // by half a wavelength ULP, orders of magnitude below the acceptance bound.
    for (k, expected) in [0.5, 0.5, 0.691_462_461_274_013].into_iter().enumerate() {
        let n = f64::from(batches);
        let mean = totals[k] / n;
        let variance = (-totals[k]).mul_add(mean, squared[k]).max(0.0) / (n - 1.0);
        // 3.5 exceeds the two-sided 99% Bonferroni t critical value for three tests.
        let error = 3.5_f64.mul_add((variance / n).sqrt(), (mean - expected).abs());
        assert!(
            error < 0.012,
            "comparison {k}: {mean} vs {expected}, total error {error}"
        );
    }
}
