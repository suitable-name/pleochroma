//! Tests of the gain split, the objective at a given absorption and the metamer spread.

use super::*;

// ---------------------------------------------------------------------------------------------
// The gain split, the objective at a given absorption, the metamer spread
// ---------------------------------------------------------------------------------------------

#[test]
fn the_gain_prior_pins_the_common_mode_harder_than_the_deviations() {
    use super::super::problem::Problem;
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    // The common mode is pinned by default; this test is about the free prior.
    let config = FitConfig {
        fix_common_gain: false,
        ..quick_config()
    };
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let np = BANDS;
    let n = np + 2;
    let h = problem.gain_prior_hessian(np);
    let at = |s: usize, t: usize| h[(np + s) * n + np + t];
    // P (1, 1) = sigma_m^-2 / views, P (1, -1) = sigma_d^-2.
    let common = at(0, 0) + at(0, 1);
    let deviation = at(0, 0) - at(0, 1);
    let expected_common = 1.0 / (config.gain_mean_sigma * config.gain_mean_sigma) / 2.0;
    let expected_deviation = 1.0 / (config.gain_sigma * config.gain_sigma);
    assert!(
        (common - expected_common).abs() < 1e-6 * expected_common,
        "{common}"
    );
    assert!(
        (deviation - expected_deviation).abs() < 1e-6 * expected_deviation,
        "{deviation}"
    );
    // The model block is untouched.
    assert!(h[..np * n].iter().all(|v| *v == 0.0));
}

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn a_fixed_common_gain_stays_at_one_whatever_the_photos_say() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.05, 0.0);
    // Every photo is 12 percent brighter than the model: a pure common gain.
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.12; 4], 0.002, 6);
    let config = FitConfig {
        fix_common_gain: true,
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    let mean: f64 = fit.chosen_fit().log_gains.iter().sum::<f64>() / 4.0;
    assert!(mean.abs() < 1e-3, "mean log gain {mean}");
}

#[test]
fn the_objective_at_the_truth_is_at_the_noise_floor_and_at_a_wrong_absorption_it_is_not() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.08, 0.1);
    let gains = [1.0, 0.98, 1.02, 1.0];
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &gains, 0.002, 7);
    let config = quick_config();
    let log_gains: Vec<f64> = gains.iter().map(|g: &f64| g.ln()).collect();
    let alpha = basis_alpha(&model, &truth);
    let at_truth = super::super::objective_at(&records, &photos, &config, &alpha, &log_gains)
        .expect("the objective evaluates");
    let per = at_truth.chi2 / at_truth.n_data as f64;
    assert!((0.8..1.25).contains(&per), "chi2/n at the truth {per}");
    let wrong = |zone: usize, lambda: f64| 1.5 * alpha(zone, lambda);
    let at_wrong = super::super::objective_at(&records, &photos, &config, &wrong, &log_gains)
        .expect("the objective evaluates");
    assert!(at_wrong.chi2 > 10.0 * at_truth.chi2, "{}", at_wrong.chi2);
}

#[test]
#[ignore = "slow color-fit test (over 60 s); run with --ignored"]
fn the_metamer_spread_is_reported_and_grows_with_the_noise() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.06, 0.1);
    let spread_at = |sigma: f64| {
        let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 4], sigma, 8);
        let config = FitConfig {
            lovo: false,
            ..quick_config()
        };
        let fit = run(&records, &photos, &config);
        fit.chosen_fit()
            .predictions
            .iter()
            .map(|p| p.metamer_spread)
            .collect::<Vec<f64>>()
    };
    let quiet = spread_at(0.002);
    let noisy = spread_at(0.03);
    assert!(
        quiet
            .iter()
            .chain(&noisy)
            .all(|v| v.is_finite() && *v >= 0.0)
    );
    assert!(noisy.iter().sum::<f64>() >= quiet.iter().sum::<f64>());
}

#[test]
fn the_jacobi_eigen_decomposition_reproduces_a_small_symmetric_matrix() {
    use super::super::linalg::symmetric_eigen;
    let a = [4.0, 1.0, 0.5, 1.0, 3.0, 0.2, 0.5, 0.2, 1.0];
    let (values, vectors) = symmetric_eigen(&a, 3);
    assert!(values[0] <= values[1] && values[1] <= values[2]);
    for k in 0..3 {
        let v = &vectors[k * 3..(k + 1) * 3];
        let norm: f64 = v.iter().map(|x| x * x).sum();
        assert!((norm - 1.0).abs() < 1e-12);
        for i in 0..3 {
            let av: f64 = (0..3).map(|j| a[i * 3 + j] * v[j]).sum();
            assert!(
                f64::mul_add(values[k], -v[i], av).abs() < 1e-10,
                "A v = lambda v failed"
            );
        }
    }
    let trace: f64 = values.iter().sum();
    assert!((trace - 8.0).abs() < 1e-12);
}

// ---------------------------------------------------------------------------------------------
// The staged fit, the objective terms, the Birge ratio, the verified metamer spread
// ---------------------------------------------------------------------------------------------

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn the_staged_fit_keeps_the_gains_near_one_for_photos_that_need_none() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.03, 0.2);
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 4], 0.002, 11);
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    let chosen = fit.chosen_fit();
    let mean: f64 = chosen.log_gains.iter().sum::<f64>() / 4.0;
    assert!(mean.abs() < config.gain_mean_sigma, "mean log gain {mean}");
    assert!(
        chosen.converged,
        "stopped after {} iterations",
        chosen.iterations
    );
    let per = chosen.chi2 / chosen.n_data as f64;
    assert!(per < 1.4, "chi2/n {per}");
    // The cost splits into the data and the priors, and the prior terms are named.
    let prior: f64 = chosen.prior_terms.iter().map(|(_, v)| *v).sum();
    assert!((chosen.cost - chosen.data_cost - prior).abs() < 1e-6 * chosen.cost.abs().max(1.0));
    let names: Vec<&str> = chosen.prior_terms.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["gain", "smoothness", "magnitude", "l1", "zone pull"]
    );
}

#[test]
fn the_objective_at_the_truth_reports_its_prior_terms_and_a_good_projection() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.08, 0.1);
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 4], 0.002, 12);
    let config = quick_config();
    let alpha = basis_alpha(&model, &truth);
    let at_truth = super::super::objective_at(&records, &photos, &config, &alpha, &[0.0; 4])
        .expect("the objective evaluates");
    // The truth is in the basis: the projection finds it.
    assert!(
        at_truth.projection_max_error < 1e-3,
        "projection error {}",
        at_truth.projection_max_error
    );
    let gain = at_truth
        .prior_terms
        .iter()
        .find(|(n, _)| n == "gain")
        .map(|(_, v)| *v)
        .expect("a gain term");
    assert_eq!(gain, 0.0, "gains of exactly 1 cost nothing");
    assert!(
        (at_truth.total - at_truth.data_cost - at_truth.prior_cost).abs()
            < 1e-9 * at_truth.total.abs().max(1.0)
    );
    // A Huber data cost never exceeds half the chi-square.
    assert!(at_truth.data_cost <= 0.5f64.mul_add(at_truth.chi2, 1e-9));
}

/// The photos claim a sigma three times smaller than the noise they carry. The Birge ratio is
/// Huber-weighted, `R = sum min(u^2, k|u|) / (erf(k / sqrt 2) (n - p_eff))`, so for
/// `u ~ N(0, s^2)` with `s = 3`, `k = 2` its expectation is
/// `(E[u^2; |u| < 2] + E[2|u|; |u| >= 2]) / erf(sqrt 2)` = `(0.622 + 3.833) / 0.9545` = 4.67,
/// while the plain `chi2 / dof` is 9. The inflated radius must still give back most of the
/// honest one.
#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn an_understated_noise_model_is_caught_by_the_birge_ratio() {
    use crate::rough_plan::colour_fit::solve::WarningKind;
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.05, 0.1);
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let radius_of = |fit: &super::super::ColourFit| {
        fit.chosen_fit()
            .predictions
            .iter()
            .map(|p| p.delta_e_radius)
            .fold(0.0_f64, f64::max)
    };
    // Honest: the stated variance is the real one.
    let honest_photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 4], 0.006, 13);
    let honest = run(&records, &honest_photos, &config);
    let r_honest = honest.chosen_fit().birge_ratio;
    assert!((0.7..1.3).contains(&r_honest), "honest R {r_honest}");
    assert!(
        !honest
            .warnings
            .iter()
            .any(|w| w.kind == WarningKind::NoiseUnderestimated)
    );
    // Understated: the same noise, but the photos claim a sigma three times smaller.
    let mut claimed = honest_photos;
    for view in &mut claimed {
        view.variance.fill([(0.002_f32 * 0.002); 3]);
    }
    let understated = run(&records, &claimed, &config);
    let r = understated.chosen_fit().birge_ratio;
    assert!(
        (4.2..=5.2).contains(&r),
        "R {r}: a 3x understated sigma gives the Huber-weighted ratio 4.67 (plain ratio 9)"
    );
    // The plain ratio sees the same understatement at full strength.
    let fit = understated.chosen_fit();
    let plain = fit.chi2 / (fit.n_data as f64 - fit.effective_params);
    assert!(
        (7.5..=10.5).contains(&plain),
        "plain chi2/dof {plain}: a 3x understated sigma gives 9"
    );
    assert!(
        understated
            .warnings
            .iter()
            .any(|w| w.kind == WarningKind::NoiseUnderestimated)
    );
    // The inflation gives back about the honest radius (it would be three times smaller).
    assert!(
        radius_of(&understated) > 0.6 * radius_of(&honest),
        "inflated radius {} against honest {}",
        radius_of(&understated),
        radius_of(&honest)
    );
}

#[test]
fn the_verified_metamer_spread_is_reported_next_to_the_unverified_one() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.06, 0.1);
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 4], 0.01, 14);
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    for p in &fit.chosen_fit().predictions {
        assert!(p.metamer_spread.is_finite() && p.metamer_spread >= 0.0);
        assert!(p.metamer_spread_unverified.is_finite() && p.metamer_spread_unverified >= 0.0);
    }
}

/// The spread is the largest color distance over `Delta chi2 <= 1` of the data alone: a one
/// sigma statement about one direction, so a three-component truth lies inside it only in some
/// noise realisations, not in all of them. What must hold in every realisation is that the search
/// reaches the farthest feasible point of its own constraint set towards the truth, as
/// `the_spread_reaches_the_farthest_feasible_point_towards_a_known_metamer` states for two views;
/// this is the same statement for the four-view rig over eight realisations. The containment
/// count is printed for the record.
#[test]
#[ignore = "slow color-fit test (over 60 s); run with --ignored"]
fn the_spread_reaches_the_farthest_feasible_point_towards_the_truth_in_every_realisation() {
    const SEEDS: u64 = 8;
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.06, 0.1);
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let path = face_up_path_mm(7.0);
    let truth_lab = zone_lab(&model, 0, &truth, path, Illuminant::D65);
    let mut truth_x = truth.clone();
    truth_x.extend_from_slice(&[0.0; 4]);
    let mut inside = 0_u64;
    let mut report = Vec::new();
    for seed in 15..15 + SEEDS {
        let photos = synthesize(
            &records,
            &basis_alpha(&model, &truth),
            &[1.0; 4],
            0.002,
            seed,
        );
        let fit = run(&records, &photos, &config);
        let p = fit
            .prediction(0, 7.0, Illuminant::D65)
            .expect("a prediction");
        let distance = delta_e_2000(truth_lab, p.lab);
        if distance <= p.metamer_spread + 0.25 {
            inside += 1;
        }
        report.push(format!(
            "seed {seed}: truth {distance:.2} from the fit, spread {:.2}",
            p.metamer_spread
        ));
        let reached = farthest_feasible_towards(
            &records,
            &photos,
            &config,
            &model,
            fit.chosen_fit(),
            &truth_x,
        );
        for (name, t, labs) in reached {
            let feasible = delta_e_2000(p.lab, labs[0]);
            assert!(
                p.metamer_spread >= 0.8 * feasible,
                "seed {seed}: the point {t} of the way from {name} to the truth is feasible and \
                 {feasible} CIEDE2000 from the fit, but the verified spread is {}",
                p.metamer_spread
            );
        }
    }
    eprintln!(
        "the truth lies inside the spread in {inside} of {SEEDS} realisations: {}",
        report.join("; ")
    );
}

#[test]
fn the_objective_at_a_given_absorption_needs_one_log_gain_per_view() {
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.0);
    let alpha = basis_alpha(&model, &truth);
    let result = super::super::objective_at(&records, &photos, &quick_config(), &alpha, &[0.0]);
    assert!(matches!(result, Err(FitError::BadConfig(_))));
}
