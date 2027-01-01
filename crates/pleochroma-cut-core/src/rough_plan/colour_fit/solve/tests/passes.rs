//! Tests of the chunked passes, the stop reasons, the metamer search and the settings.

use super::*;

#[test]
fn the_chunked_normal_pass_equals_one_serial_sum() {
    use super::super::{
        models::FitModel,
        problem::{NormalPart, PixelPass, Problem},
    };
    use crate::rough_plan::colour_fit::forward::for_each_pixel_jacobian;
    // The parallel, chunked data pass of `Problem::normal` against a single serial fold over the
    // same pixels with the same per-pixel code: only the summation order may differ.
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.1);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let np = model.n_params();
    let mut x = truth;
    x.extend_from_slice(&[0.1, -0.05]);
    let n = x.len();
    let active = [true; 2];
    let chunked = problem
        .data_pass(&model, &x, &active, 4, &AtomicBool::new(false))
        .expect("the chunked pass");
    let gains: Vec<f64> = x[np..].iter().map(|g| g.exp()).collect();
    let pass = PixelPass {
        views: &problem.views,
        gains: &gains,
        active: &active,
        k: config.huber_k,
        np,
        n,
    };
    let mut serial = NormalPart::new(np, n);
    for_each_pixel_jacobian(
        &records,
        &x[..np],
        model.as_spectral(),
        &AtomicBool::new(false),
        &mut |px| {
            pass.add(&mut serial, &px);
        },
    )
    .expect("the serial pass");
    let close = |a: f64, b: f64, what: &str| {
        let scale = a.abs().max(b.abs()).max(1e-300);
        assert!((a - b).abs() <= 1e-9 * scale, "{what}: {a} against {b}");
    };
    assert_eq!(chunked.count, serial.count);
    assert!(serial.count > 0, "the fixture has data");
    close(chunked.data_cost, serial.data_cost, "data_cost");
    close(chunked.chi2, serial.chi2, "chi2");
    close(chunked.chi2_robust, serial.chi2_robust, "chi2_robust");
    for (i, (a, b)) in chunked.h.iter().zip(&serial.h).enumerate() {
        close(*a, *b, &format!("h[{i}]"));
    }
    for (i, (a, b)) in chunked.g.iter().zip(&serial.g).enumerate() {
        close(*a, *b, &format!("g[{i}]"));
    }
}

/// A chunk smaller than a view puts chunk boundaries inside each view, and the pass is
/// bitwise the same on 1 and 4 threads in the default (non-ignored) run.
#[test]
fn a_small_chunk_gives_the_same_pass_on_any_thread_count_and_the_cost_matches_the_normal() {
    use super::super::{models::PriorContext, problem::Problem};
    // A view has 100 pixels, so a chunk of 7 puts 15 chunk boundaries inside each view.
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.1);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let mut x = truth;
    x.extend_from_slice(&[0.1, -0.05]);
    let active = [true; 2];
    let never = AtomicBool::new(false);
    let one = problem
        .data_pass_chunked(&model, &x, &active, 1, 7, &never)
        .expect("one thread");
    let four = problem
        .data_pass_chunked(&model, &x, &active, 4, 7, &never)
        .expect("four threads");
    assert!(one.count > 0, "the fixture has data");
    assert_eq!(one.count, four.count);
    assert_eq!(one.data_cost.to_bits(), four.data_cost.to_bits());
    assert_eq!(one.chi2.to_bits(), four.chi2.to_bits());
    assert_eq!(one.chi2_robust.to_bits(), four.chi2_robust.to_bits());
    assert_eq!(one.h, four.h);
    assert_eq!(one.g, four.g);
    let whole = problem
        .data_pass(&model, &x, &active, 1, &never)
        .expect("the default chunks");
    let scale = whole.data_cost.abs().max(1e-300);
    assert!((one.data_cost - whole.data_cost).abs() <= 1e-9 * scale);

    // The cost-only pass sums in the same order as the normal equations.
    let ones = vec![1.0; model.n_params()];
    let ctx = PriorContext {
        config: &config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: true,
    };
    let normal = problem
        .normal(&model, &x, &active, &ctx, 2, &never)
        .expect("the normal equations");
    let cost = problem
        .cost(&model, &x, &active, &ctx, 3, &never)
        .expect("the cost");
    assert_eq!(cost.to_bits(), normal.cost.to_bits());
}

/// `Problem::cost` adds the gain prior to the objective alone: it allocates no
/// n by n Hessian and no gradient (counted: no gain prior goes through a matrix sink), while
/// `normal` does one, and the cost is still the cost of the normal equations to the bit, with a
/// held-out view too (the inactive-view term of the prior).
#[test]
fn the_cost_alone_builds_no_gain_prior_matrix_and_still_equals_the_normal_cost() {
    use super::super::{models::PriorContext, problem::Problem, seam::take_gain_prior_matrices};
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.1);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let mut x = truth;
    x.extend_from_slice(&[0.1, -0.05]);
    let never = AtomicBool::new(false);
    let ones = vec![1.0; model.n_params()];
    let ctx = PriorContext {
        config: &config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: true,
    };
    let _ = take_gain_prior_matrices();
    for active in [[true, true], [true, false]] {
        let cost = problem
            .cost(&model, &x, &active, &ctx, 1, &never)
            .expect("the cost");
        assert_eq!(take_gain_prior_matrices(), 0, "the cost built a matrix");
        let normal = problem
            .normal(&model, &x, &active, &ctx, 1, &never)
            .expect("the normal equations");
        assert_eq!(take_gain_prior_matrices(), 1, "the normal builds one");
        assert_eq!(cost.to_bits(), normal.cost.to_bits(), "{active:?}");
    }
}

/// A line search that finds no step is "converged" only at a zero gradient; a gradient
/// that is not zero is `NoDescent`, a non-finite one `NonFinite`, and only `Tolerance` converges.
#[test]
fn a_rejected_line_search_is_converged_only_at_a_stationary_point() {
    use super::super::lm::{LmStop, rejected_search_stop};
    assert_eq!(rejected_search_stop(0.0, 5.0), LmStop::Tolerance);
    assert_eq!(rejected_search_stop(1e-9, 5.0), LmStop::Tolerance);
    // Not every rejected search is converged: these two must not be.
    assert_eq!(rejected_search_stop(1e-3, 5.0), LmStop::NoDescent);
    assert_eq!(rejected_search_stop(40.0, 1e6), LmStop::NoDescent);
    assert_eq!(rejected_search_stop(f64::NAN, 5.0), LmStop::NonFinite);
    assert_eq!(rejected_search_stop(f64::INFINITY, 5.0), LmStop::NonFinite);
}

/// A run cut by the iteration cap is not converged and carries `IterationCap`.
#[test]
fn a_run_cut_short_is_not_converged_and_says_why() {
    use super::super::{
        lm::{LmSettings, LmStop, run_lm},
        models::{FitModel, PriorContext},
        problem::Problem,
    };
    let Small {
        records,
        model,
        photos,
        ..
    } = small_fixture(0.0);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let mut start = model.seed(0);
    start.extend_from_slice(&[0.0, 0.0]);
    let ones = vec![1.0; model.n_params()];
    let ctx = PriorContext {
        config: &config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: true,
    };
    let active = [true; 2];
    let settings = LmSettings::new(1, 1e-9);
    let cut = run_lm(
        &problem,
        &model,
        &start,
        &active,
        &ctx,
        &settings,
        &AtomicBool::new(false),
    )
    .expect("the run");
    assert_eq!(cut.iterations, 1);
    assert_eq!(cut.stop, LmStop::IterationCap);
    assert!(!cut.converged);
    let cancelled = run_lm(
        &problem,
        &model,
        &start,
        &active,
        &ctx,
        &settings,
        &AtomicBool::new(true),
    );
    assert_eq!(cancelled.err(), Some(FitError::Cancelled));
}

/// The metamer search runs for the chosen model only (one `constrained_extremes` call,
/// counted) and not at all without the spread.
#[test]
fn the_metamer_search_runs_for_the_chosen_model_only_and_can_be_left_out() {
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let config = FitConfig {
        host_id: Some("tourmaline".to_owned()),
        lovo: false,
        ..quick_config()
    };
    let spread = |fit: &super::super::ModelFit| {
        fit.predictions
            .iter()
            .map(|p| p.metamer_spread)
            .fold(0.0_f64, f64::max)
    };
    // The number of searches is counted, not only the spread read back: exactly one
    // search runs with the spread (the chosen model's), none without it.
    let searches = || super::super::extremes::SEARCH_CALLS.with(std::cell::Cell::get);
    super::super::extremes::SEARCH_CALLS.with(|calls| calls.set(0));
    let full = run(&records, &photos, &config);
    assert_eq!(searches(), 1, "one metamer search for the chosen model");
    assert_eq!(full.fits.len(), 2);
    for (index, fit) in full.fits.iter().enumerate() {
        if index == full.chosen_index {
            assert!(spread(fit) > 0.0, "the chosen model has its spread");
        } else {
            assert_eq!(spread(fit), 0.0, "the other model is not searched");
        }
        // The iterations are summed over every stage, the L1 rounds of the chromophore
        // model included (the host model of this config).
        assert_eq!(
            fit.iterations_per_stage.iter().sum::<usize>(),
            fit.iterations,
            "{}",
            fit.kind.name()
        );
    }
    super::super::extremes::SEARCH_CALLS.with(|calls| calls.set(0));
    let without = super::super::fit_records_without_spread(
        &records,
        &photos,
        &config,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("the fit runs");
    assert_eq!(searches(), 0, "no metamer search without the spread");
    assert_eq!(without.chosen_index, full.chosen_index);
    for (a, b) in full.fits.iter().zip(&without.fits) {
        assert_eq!(a.params, b.params);
        assert_eq!(a.chi2.to_bits(), b.chi2.to_bits());
        assert_eq!(spread(b), 0.0);
    }
}

/// An unknown treatment id, a `variance_floor` so small that `1 / sqrt` overflows `f32`,
/// and an infinite `caller_mm` are refused with `BadConfig` instead of running as plausible fits.
#[test]
fn a_treatment_the_host_does_not_know_and_other_unusable_settings_are_refused() {
    let unknown = ChromophoreModel::new("tourmaline", &["no such treatment".to_owned()], 1);
    assert!(matches!(unknown.err(), Some(FitError::BadConfig(_))));
    let tiny_floor = FitConfig {
        variance_floor: 1e-80,
        ..FitConfig::default()
    };
    assert!(matches!(tiny_floor.validate(), Err(FitError::BadConfig(_))));
    let mut endless = FitConfig::default();
    endless.prediction.caller_mm = f64::INFINITY;
    assert!(matches!(endless.validate(), Err(FitError::BadConfig(_))));
}

/// The Monte-Carlo weighting of the problem has a unit test: the variance lowers the
/// weights, and the floor is a lower bound of the variance.
#[test]
fn the_monte_carlo_variance_lowers_the_weights_and_the_floor_is_a_maximum() {
    use super::super::problem::Problem;
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let off = FitConfig {
        mc_variance_scale: 0.0,
        ..quick_config()
    };
    let on = FitConfig {
        mc_variance_scale: 1.0,
        ..quick_config()
    };
    let floored = FitConfig {
        variance_floor: 1.0,
        ..quick_config()
    };
    let without = Problem::new(&records, &photos, &off).expect("without Monte-Carlo variance");
    let with = Problem::new(&records, &photos, &on).expect("with Monte-Carlo variance");
    let high_floor = Problem::new(&records, &photos, &floored).expect("with a high floor");
    let mut lowered = 0_usize;
    for ((plain, weighted), flat) in without.views.iter().zip(&with.views).zip(&high_floor.views) {
        for ((a, b), f) in plain
            .inv_sigma
            .iter()
            .zip(&weighted.inv_sigma)
            .zip(&flat.inv_sigma)
        {
            for c in 0..3 {
                if a[c] == 0.0 {
                    continue;
                }
                assert!(b[c] <= a[c] * (1.0 + 1e-6), "{} against {}", b[c], a[c]);
                if b[c] < a[c] * (1.0 - 1e-6) {
                    lowered += 1;
                }
                // The floor is a lower bound of the variance, not an addend: 1 / sqrt(1) = 1.
                assert!((f[c] - 1.0).abs() < 1e-6, "{}", f[c]);
            }
        }
    }
    assert!(lowered > 0, "the records' variance changes no weight");
}

/// The roughness search ranks evaluations by `(cost + sum ln sigma) / n_data`, so a trace
/// with lower weights (noisier records) does not score lower just because its residuals count
/// less: at the same parameters the plain cost falls with the weights, the compared figure
/// carries the `ln sigma` of every residual back in.
#[test]
fn the_roughness_search_compares_objectives_on_a_common_footing() {
    use super::super::{models::PriorContext, outer::comparable_objective, problem::Problem};
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.1);
    let mut x = truth;
    x.extend_from_slice(&[0.1, -0.05]);
    let active = [true; 2];
    let never = AtomicBool::new(false);
    let ones = vec![1.0; model.n_params()];
    let at = |scale: f64| {
        let config = FitConfig {
            mc_variance_scale: scale,
            ..quick_config()
        };
        let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
        let ctx = PriorContext {
            config: &config,
            l1_weights: &ones,
            pin_common_gain: false,
            model_priors: true,
        };
        let normal = problem
            .normal(&model, &x, &active, &ctx, 1, &never)
            .expect("the normal equations");
        let log_sigma = problem.log_sigma_sum();
        let compared = comparable_objective(&problem, &normal);
        (normal.cost, normal.n_data, log_sigma, compared)
    };
    let (plain_cost, n_off, log_off, compared_off) = at(0.0);
    let (noisy_cost, n_on, log_on, compared_on) = at(1.0);
    assert_eq!(n_off, n_on, "the same pixels are used");
    assert!(n_off > 0);
    // The noisier weighting lowers the plain total (the old bias) and raises the `ln sigma` sum.
    assert!(noisy_cost < plain_cost, "{noisy_cost} against {plain_cost}");
    assert!(log_on > log_off, "{log_on} against {log_off}");
    // The compared figure is exactly the likelihood normalised per residual.
    assert_eq!(
        compared_off.to_bits(),
        ((plain_cost + log_off) / n_off as f64).to_bits()
    );
    assert_eq!(
        compared_on.to_bits(),
        ((noisy_cost + log_on) / n_on as f64).to_bits()
    );
}

/// The seeds of the smooth basis differ pairwise beyond the eighth, so no start is a
/// duplicate of 12 iterations spent twice.
#[test]
fn the_basis_seeds_do_not_repeat_beyond_the_eighth() {
    use super::super::models::FitModel;
    let model = SmoothBasisModel::new(1);
    let seeds: Vec<Vec<f64>> = (0..16).map(|index| model.seed(index)).collect();
    for first in 0..seeds.len() {
        for second in first + 1..seeds.len() {
            assert_ne!(seeds[first], seeds[second], "seeds {first} and {second}");
        }
    }
}

#[test]
fn a_channel_without_weight_is_not_part_of_the_residual_figures() {
    let Small {
        records,
        mut photos,
        ..
    } = small_fixture(0.0);
    // The blue channel has no usable variance anywhere.
    for photo in &mut photos {
        for variance in &mut photo.variance {
            variance[2] = f32::NAN;
        }
    }
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    assert!(!fit.residuals.is_empty(), "the fit reports residuals");
    for map in &fit.residuals {
        let (mut squares, mut count) = (0.0_f64, 0_usize);
        for (u, valid) in map.whitened.iter().zip(&map.valid) {
            if *valid {
                squares += f64::from(u[0]).mul_add(f64::from(u[0]), f64::from(u[1]).powi(2));
                count += 2;
            }
        }
        assert!(count > 0, "view {} has pixels", map.view);
        let expected = (squares / count as f64).sqrt();
        assert!(
            (map.rms - expected).abs() <= 1e-9 * expected.max(1e-12),
            "view {}: rms {} against {expected} over the two used channels",
            map.view,
            map.rms
        );
    }
}
