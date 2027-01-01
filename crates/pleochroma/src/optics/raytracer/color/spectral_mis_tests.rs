//! Tests for the spectral-MIS weighting and the hero-wavelength comb.

use super::{
    super::{sampling::hash_u32, transport::wrapped_hero_wavelengths},
    *,
};

/// Deterministic unit-interval draw built from the same `hash_u32` PRNG
/// `trace_spectral_ray` itself uses, so this test's Monte Carlo trials are
/// reproducible without pulling in an external `rand` dependency.
fn unit_rand(seed: u32) -> f32 {
    crate::optics::raytracer::unit_from_u32(hash_u32(seed))
}

/// The biased `own_pdf / sum_pdf * num_channels` weight that `mis_weighted_radiance` rejects,
/// reproduced so the regression test guards against its return.
fn shipped_biased_weight(radiance: f32, own_pdf: f32, sum_pdf: f32, num_channels: usize) -> f32 {
    let weight = (own_pdf / sum_pdf.max(1e-8)) * num_channels as f32;
    radiance * weight
}

/// Monte Carlo regression for the spectral-MIS bias, with unequal per-channel pdfs (hero
/// R0 = 0.2, companion R1 = 0.6) and ground truth `L_k = 1.0` (a Fresnel interface reflects
/// or transmits with unit total probability). Equal pdfs cannot discriminate, because both
/// weights then coincide. The fixed estimator (weight 1) must converge within 3 %, while the
/// biased weight must be off by more than 10 %.
#[test]
fn two_channel_fresnel_monte_carlo_discriminates_correct_from_biased_weighting() {
    const R0: f32 = 0.2; // hero (channel 0) reflectance
    const R1: f32 = 0.6; // companion (channel 1) reflectance, deliberately different
    const TRIALS: u32 = 400_000;
    const GROUND_TRUTH: f32 = 1.0;

    let mut plain_sum = [0.0f64; 2];
    let mut biased_sum = [0.0f64; 2];

    for trial in 0..TRIALS {
        let xi = unit_rand(trial ^ 0xA5A5_5A5A);

        // radiance[k] and path_pdf[k] for the branch actually taken this trial,
        // mirroring trace_spectral_ray's own per-channel bookkeeping.
        let (radiance, path_pdf) = if xi < R0 {
            // Reflect branch, selected with the HERO's own probability R0.
            ([1.0f32, R1 / R0], [R0, R1])
        } else {
            // Transmit branch, selected with the HERO's own probability (1 - R0).
            ([1.0f32, (1.0 - R1) / (1.0 - R0)], [1.0 - R0, 1.0 - R1])
        };

        let sum_pdf = path_pdf[0] + path_pdf[1];
        for k in 0..2 {
            plain_sum[k] += f64::from(mis_weighted_radiance(radiance[k]));
            biased_sum[k] += f64::from(shipped_biased_weight(radiance[k], path_pdf[k], sum_pdf, 2));
        }
    }

    // The averages are compared in f32, the precision of the shipped weights.
    let plain_avg: Vec<f32> = plain_sum
        .iter()
        .map(|s| crate::cast::f64_to_f32(*s / f64::from(TRIALS)))
        .collect();
    let biased_avg: Vec<f32> = biased_sum
        .iter()
        .map(|s| crate::cast::f64_to_f32(*s / f64::from(TRIALS)))
        .collect();

    for (k, &avg) in plain_avg.iter().enumerate() {
        let err = (avg - GROUND_TRUTH).abs() / GROUND_TRUTH;
        assert!(
            err < 0.03,
            "FIXED (weight=1) estimator for channel {} should converge to the ground truth {} within 3% over {} trials (got {}, {:.2}% error)",
            k,
            GROUND_TRUTH,
            TRIALS,
            avg,
            err * 100.0
        );
    }

    // The biased formula must be clearly off, so the test tells the two apart.
    for (k, &avg) in biased_avg.iter().enumerate() {
        let err = (avg - GROUND_TRUTH).abs() / GROUND_TRUTH;
        assert!(
            err > 0.10,
            "the OLD shipped own_pdf/sum_pdf*N weight is expected to be substantially biased (>10%) on this scenario for channel {} (got {}, {:.2}% error) -- if this assertion fails, this regression test has lost its discriminating power",
            k,
            avg,
            err * 100.0
        );
    }
}

/// The wrapped hero-wavelength construction must (a) keep every generated
/// wavelength within the visible range [380, 780] regardless of the hero draw,
/// including right at the wraparound boundary, and (b) always place the hero
/// (`lambda_hero` itself) at array index 0.
#[test]
fn wrapped_hero_wavelengths_stay_in_visible_range_and_hero_is_always_index_0() {
    for seed in 0..20_000u32 {
        let hero_rand = unit_rand(seed);
        let lambdas: [f32; 8] = wrapped_hero_wavelengths(hero_rand);
        let lambda_hero = hero_rand.mul_add(780.0 - 380.0, 380.0);

        for (k, &l) in lambdas.iter().enumerate() {
            assert!(
                (380.0..=780.0).contains(&l),
                "wavelength at channel {k} must stay within [380, 780] (seed={seed}, hero_rand={hero_rand}, got {l})"
            );
        }
        assert!(
            (lambdas[0] - lambda_hero).abs() < 1e-3,
            "hero must always land at array index 0 (seed={}, hero_rand={}, lambdas[0]={}, lambda_hero={})",
            seed,
            hero_rand,
            lambdas[0],
            lambda_hero
        );
    }

    // Boundary check: a hero_rand right at the top of its range wraps the highest
    // companion channels back down past 380nm rather than running off past 780nm.
    let lambdas_top: [f32; 8] = wrapped_hero_wavelengths(0.999_999);
    for &l in &lambdas_top {
        assert!(
            (380.0..=780.0).contains(&l),
            "boundary hero draw produced an out-of-range wavelength: {l}"
        );
    }
}

/// Confirms the key statistical property the wrapped construction buys: every one
/// of the N channel slots is, across many draws, uniformly distributed over the
/// full comb-relative rotation, i.e. no channel index is structurally privileged.
#[test]
fn wrapped_hero_wavelengths_cover_every_channel_slot_uniformly() {
    let mut min_seen = [1000.0f32; 8];
    let mut max_seen = [0.0f32; 8];
    for seed in 0..20_000u32 {
        let hero_rand = unit_rand(seed ^ 0xDEAD_BEEF);
        let lambdas: [f32; 8] = wrapped_hero_wavelengths(hero_rand);
        for k in 0..8 {
            min_seen[k] = min_seen[k].min(lambdas[k]);
            max_seen[k] = max_seen[k].max(lambdas[k]);
        }
    }
    for k in 0..8 {
        // Each channel should, across enough draws, range across nearly the
        // entire [380, 780] spectrum, not just its "home" 50nm sub-band.
        assert!(
            max_seen[k] - min_seen[k] > 350.0,
            "channel {} should range across nearly the full spectrum over many hero draws (got min={}, max={}, span={})",
            k,
            min_seen[k],
            max_seen[k],
            max_seen[k] - min_seen[k]
        );
    }
}

/// `spectral_mis_weight` must reduce to exactly 1.0 whenever every channel's
/// `path_pdf` is identical -- the case a non-dispersive material forces (identical
/// n(lambda) makes every per-channel Fresnel probability, and hence every
/// `path_pdf` factor, identical across channels): `sum_pdf` collapses to exactly
/// `N * path_pdf[hero_idx]`, so the weight is `N * p / (N * p) == 1.0` for any
/// common value `p`, checked here across several hero indices and common values.
#[test]
fn spectral_mis_weight_is_exactly_unity_when_all_channels_agree() {
    for &p in &[1.0f32, 0.5, 1e-4, 1e-3, 0.999_9] {
        for hero_idx in 0..8 {
            let path_pdf = [p; 8];
            let w = spectral_mis_weight(&path_pdf, hero_idx);
            // `sum_pdf` is an iterative float sum of 8 equal values, not
            // necessarily bit-identical to `8.0 * p` -- checks "1.0 up to a
            // couple ULPs", not literal f32 equality.
            assert!(
                (w - 1.0).abs() < 1e-6,
                "weight must be 1.0 (up to float rounding) when every channel's path_pdf is identical (p={p}, hero_idx={hero_idx}, got {w})"
            );
        }
    }
}

/// `spectral_mis_weight` must depart from 1.0 once channels disagree, and approach `N` (here
/// 8) as the companions' `path_pdf` goes to 0, giving the surviving hero the full weight.
#[test]
fn spectral_mis_weight_approaches_n_as_companions_are_chromatically_terminated() {
    let hero_idx = 0usize;
    let mut path_pdf = [0.3f32; 8];
    path_pdf[hero_idx] = 0.3;
    let w_all_alive = spectral_mis_weight(&path_pdf, hero_idx);
    assert!(
        (w_all_alive - 1.0).abs() < 1e-4,
        "all channels agreeing should give weight ~= 1.0 (got {w_all_alive})"
    );

    // Terminate every companion (path_pdf -> 0), leaving only the hero alive.
    for (k, p) in path_pdf.iter_mut().enumerate() {
        if k != hero_idx {
            *p = 0.0;
        }
    }
    let w_hero_only = spectral_mis_weight(&path_pdf, hero_idx);
    assert!(
        (w_hero_only - 8.0).abs() < 1e-4,
        "with every companion terminated, weight should approach N=8 (got {w_hero_only})"
    );
}

/// The same Fresnel scenario as the dispersive-termination test below, with all eight channels
/// and the shipped [`spectral_mis_weight`] (not a re-derived weight). Channel `k` reflects with
/// probability `R[k]`; the hero is drawn uniformly among the eight; the hero's own branch decides
/// the path. On reflection every channel's radiance is `R[k] / R[hero]` and its density `R[k]`; on
/// transmission only the hero survives, with density `1 - R[hero]`, and the companions are
/// chromatically terminated.
///
/// Channel `k`'s expectation is
///
/// ```text
/// (1 / 8) * sum_h [ R[h] * (R[k] / R[h]) * 8 R[h] / sum(R)
///                   + (1 - R[h]) * [h == k] * 8 ]
/// ```
///
/// which is `R[k] + (1 - R[k]) = 1` for every channel. (this runs the shipped
/// `spectral_mis_weight`, not a toy weight.)
#[test]
fn eight_channel_fresnel_monte_carlo_with_the_shipped_weight_is_unbiased() {
    const R: [f32; 8] = [0.2, 0.6, 0.35, 0.5, 0.25, 0.45, 0.3, 0.55];
    const TRIALS: u32 = 400_000;

    let mut sums = [0.0f64; 8];
    for trial in 0..TRIALS {
        let hero = usize::try_from(hash_u32(trial ^ 0x1234_5678) % 8).expect("below 8");
        let xi = unit_rand(trial ^ 0xA5A5_5A5A);
        let mut radiance = [0.0f32; 8];
        let mut path_pdf = [0.0f32; 8];
        if xi < R[hero] {
            for k in 0..8 {
                radiance[k] = R[k] / R[hero];
                path_pdf[k] = R[k];
            }
        } else {
            radiance[hero] = 1.0;
            path_pdf[hero] = 1.0 - R[hero];
        }
        let weight = spectral_mis_weight(&path_pdf, hero);
        for k in 0..8 {
            sums[k] += f64::from(mis_weighted_radiance(radiance[k]) * weight);
        }
    }

    for (k, sum) in sums.iter().enumerate() {
        let average = sum / f64::from(TRIALS);
        assert!(
            (average - 1.0).abs() < 0.03,
            "channel {k}: the shipped weight must give an unbiased estimate of 1 over {TRIALS} \
             trials (got {average})"
        );
    }
}

/// [`integrate_channels_to_xyz`] applies the shared weight once, on top of the plain comb sum of
/// [`integrate_collected_to_xyz`]: with every density equal the weight is exactly `8 * p / (8 * p)
/// = 1`, so the two agree to the bit; with only the hero alive the weight is exactly 8 (a power of
/// two), so the result is the plain sum of the radiance scaled by 8.
#[test]
fn xyz_integration_applies_the_shared_weight_once() {
    let lambdas: [f32; 8] = wrapped_hero_wavelengths(0.3);
    let radiance = [0.5f32, 0.25, 1.0, 2.0, 0.125, 0.75, 1.5, 0.375];
    let bits = |v: glam::Vec3| v.to_array().map(f32::to_bits);

    let equal = integrate_channels_to_xyz(&radiance, &lambdas, &[1.0; 8], 3);
    assert_eq!(
        bits(equal),
        bits(integrate_collected_to_xyz(&radiance, &lambdas))
    );

    let hero = 2;
    let mut hero_only = [0.0f32; 8];
    hero_only[hero] = 0.5;
    let weighted = integrate_channels_to_xyz(&radiance, &lambdas, &hero_only, hero);
    let scaled = radiance.map(|r| r * 8.0);
    assert_eq!(
        bits(weighted),
        bits(integrate_collected_to_xyz(&scaled, &lambdas))
    );
}

/// With every family the full set, [`integrate_channels_to_xyz_families`] reduces to
/// [`integrate_channels_to_xyz`].
#[test]
fn the_families_integral_with_full_families_equals_the_plain_integral() {
    let lambdas: [f32; 8] = wrapped_hero_wavelengths(0.3);
    let radiance = [0.5f32, 0.25, 1.0, 2.0, 0.125, 0.75, 1.5, 0.375];
    let path_pdf = [0.2f32, 0.6, 0.35, 0.5, 0.25, 0.45, 0.3, 0.55];
    for hero in 0..8 {
        let plain = integrate_channels_to_xyz(&radiance, &lambdas, &path_pdf, hero);
        let families =
            integrate_channels_to_xyz_families(&radiance, &lambdas, &path_pdf, hero, [u8::MAX; 8]);
        for (a, b) in plain.to_array().into_iter().zip(families.to_array()) {
            assert!(
                (a - b).abs() <= 1e-6 * a.abs().max(1e-6),
                "hero {hero}: {plain:?} vs {families:?}"
            );
        }
    }
}

/// Two channel families (channels 0 to 3 and 4 to 7): the weights a channel receives, summed over
/// the heroes of its own family, add up to exactly `N = 8`, so the estimator is unbiased.
#[test]
fn the_family_weights_of_a_channel_sum_to_n_over_the_heroes_of_its_family() {
    let lambdas: [f32; 8] = wrapped_hero_wavelengths(0.3);
    let path_pdf = [0.2f32, 0.6, 0.35, 0.5, 0.25, 0.45, 0.3, 0.55];
    let mut compat = [0x0Fu8; 8];
    for mask in &mut compat[4..] {
        *mask = 0xF0;
    }
    for k in 0..8 {
        // A one-hot radiance exposes channel k's own weight: the result is `cmf_k * norm * w_k`,
        // and the same one-hot through the plain comb sum is `cmf_k * norm`.
        let mut one_hot = [0.0f32; 8];
        one_hot[k] = 1.0;
        let unit = integrate_collected_to_xyz(&one_hot, &lambdas);
        let mut total = 0.0f32;
        for hero in 0..8 {
            if compat[k] & (1u8 << hero) == 0 {
                continue;
            }
            let weighted =
                integrate_channels_to_xyz_families(&one_hot, &lambdas, &path_pdf, hero, compat);
            total += weighted.dot(unit) / unit.dot(unit);
        }
        assert!(
            (total - 8.0).abs() < 1e-3,
            "channel {k}: weights sum to {total}"
        );
    }
}

/// The documented asymmetry of the dead-density fallback (`physics.md` section 10): the
/// comb-sum sites weigh 1.0 when the density sum is at most `1e-12`, while the leaf weight of an
/// exit split weighs 0.0 on a dead family.
#[test]
fn a_zero_density_sum_gives_the_unit_fallback_weight_at_the_comb_sum_sites() {
    assert_eq!(spectral_mis_weight(&[0.0; 8], 0), 1.0);
    // The other side of the asymmetry (`physics.md` section 10): a leaf whose whole family has
    // zero density carries no sample, so its weight is 0.0, not the comb-sum sites' 1.0.
    assert_eq!(
        crate::optics::raytracer::refraction::leaf_mis_weight(u8::MAX, &[0.0; 8], 0, u8::MAX),
        0.0
    );
    let lambdas: [f32; 8] = wrapped_hero_wavelengths(0.3);
    let radiance = [0.5f32, 0.25, 1.0, 2.0, 0.125, 0.75, 1.5, 0.375];
    let bits = |v: glam::Vec3| v.to_array().map(f32::to_bits);
    let families =
        integrate_channels_to_xyz_families(&radiance, &lambdas, &[0.0; 8], 0, [u8::MAX; 8]);
    assert_eq!(
        bits(families),
        bits(integrate_collected_to_xyz(&radiance, &lambdas))
    );
}

#[test]
fn spectral_balance_weights_match_exact_family_sums_and_cutoff() {
    // At and below the cutoff the neutral weight is one. A hero-only family above it
    // receives all eight shares. This drives the real plain comb, not a local formula.
    for (hero_density, expected) in [(0.0, 1.0), (1e-12, 1.0), (1e-12_f32.next_up(), 8.0)] {
        let mut path_pdf = [0.0; 8];
        path_pdf[0] = hero_density;
        assert_eq!(spectral_mis_weight(&path_pdf, 0), expected);
    }
    let path_pdf = [1.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    assert_eq!(spectral_mis_weight(&path_pdf, 0), 2.0);
    assert_eq!(spectral_mis_weight(&path_pdf, 1), 6.0);
    let mut invalid = path_pdf;
    invalid[1] = f32::NAN;
    assert_eq!(spectral_mis_weight(&invalid, 0), 1.0);
}

/// `normalise_path_densities` divides every density by the hero's, so the hero's is exactly 1
/// and the ratios are kept; a hero density that is zero or not finite leaves the array as it is.
#[test]
fn the_densities_are_rescaled_to_a_hero_of_one() {
    let bits = |densities: [f32; 8]| densities.map(f32::to_bits);

    let mut scaled = [1e-20, 2e-20, 1e-20, 0.0, 4e-20, 1e-20, 8e-20, 1e-20];
    normalise_path_densities(&mut scaled, 0);
    assert_eq!(bits(scaled), bits([1.0, 2.0, 1.0, 0.0, 4.0, 1.0, 8.0, 1.0]));

    let mut off_hero = [2e-20, 1e-20, 0.0, 4e-20, 1e-20, 1e-20, 1e-20, 1e-20];
    normalise_path_densities(&mut off_hero, 1);
    assert_eq!(off_hero[1].to_bits(), 1.0f32.to_bits());
    assert_eq!(off_hero[0].to_bits(), 2.0f32.to_bits());
    assert_eq!(off_hero[3].to_bits(), 4.0f32.to_bits());

    for hero in [0.0, f32::INFINITY, f32::NAN] {
        let original = [hero, 0.5, 0.25, 0.0, 2.0, 1.0, 8.0, 0.125];
        let mut untouched = original;
        normalise_path_densities(&mut untouched, 0);
        assert_eq!(bits(untouched), bits(original), "hero {hero}");
    }

    let mut equal = [3.5e-30; 8];
    normalise_path_densities(&mut equal, 0);
    assert_eq!(bits(equal), bits([1.0; 8]));
}

/// Monte Carlo regression for chromatic termination under dispersive refraction. The hero
/// alternates between the two channels with probability 1/2 per trial, because the combined
/// weight is biased under a fixed hero. On transmission the companion's `path_pdf` and
/// radiance both drop to 0. Ground truth is 1.0 (Fresnel unitarity).
#[test]
fn two_channel_dispersive_termination_monte_carlo_is_unbiased_under_alternating_hero() {
    const R_A: f32 = 0.2;
    const R_B: f32 = 0.6;
    const TRIALS: u32 = 400_000;
    const GROUND_TRUTH: f32 = 1.0;

    // One Fresnel-interface trial. `hero_is_a` selects which channel drives the
    // shared branch decision. Returns (F_A, F_B): this trial's combined (weighted)
    // estimate of channel A's and channel B's own integral.
    fn trial(xi: f32, hero_is_a: bool) -> (f32, f32) {
        let (r_hero, r_other) = if hero_is_a { (R_A, R_B) } else { (R_B, R_A) };

        let (rad_hero, rad_other, pdf_hero, pdf_other) = if xi < r_hero {
            // Reflect: never dispersive -- both channels' directions coincide.
            (1.0f32, r_other / r_hero, r_hero, r_other)
        } else {
            // Transmit: dispersive. The companion's refracted direction never coincides
            // with the driving channel, so its path_pdf and radiance collapse to 0.
            (1.0f32, 0.0f32, 1.0 - r_hero, 0.0f32)
        };

        let sum_pdf = pdf_hero + pdf_other;
        let weight = 2.0 * pdf_hero / sum_pdf.max(1e-8);

        if hero_is_a {
            (rad_hero * weight, rad_other * weight)
        } else {
            (rad_other * weight, rad_hero * weight)
        }
    }

    let mut sum_a = 0.0f64;
    let mut sum_b = 0.0f64;
    for trial_idx in 0..TRIALS {
        // Independent draws: which channel is hero this trial, and branch xi.
        let hero_is_a = unit_rand(trial_idx ^ 0x1234_5678) < 0.5;
        let xi = unit_rand(trial_idx ^ 0xA5A5_5A5A);
        let (f_a, f_b) = trial(xi, hero_is_a);
        sum_a += f64::from(f_a);
        sum_b += f64::from(f_b);
    }

    // The averages are compared in f32, the precision of the shipped weights.
    let (avg_a, avg_b) = (
        crate::cast::f64_to_f32(sum_a / f64::from(TRIALS)),
        crate::cast::f64_to_f32(sum_b / f64::from(TRIALS)),
    );

    for (label, avg) in [("A", avg_a), ("B", avg_b)] {
        let err = (avg - GROUND_TRUTH).abs() / GROUND_TRUTH;
        assert!(
            err < 0.03,
            "channel {} combined estimator should converge to ground truth {} within 3% over {} trials under alternating hero (got {}, {:.2}% error)",
            label,
            GROUND_TRUTH,
            TRIALS,
            avg,
            err * 100.0
        );
    }
}
