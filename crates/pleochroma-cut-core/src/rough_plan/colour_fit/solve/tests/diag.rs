//! Tests of the texts that state what the solver does, of the progress it reports, and of the
//! diagnostics (the residual score and the held-out view of the cross-validation).

use std::sync::atomic::AtomicBool;

use super::{
    super::{
        AlignmentRefine, FitConfig, FitInputs, FitStage, GAIN_FIXED_SIGMA, SmoothBasisModel,
        diagnostics::{lovo, moran_i, objective_at, score_maps},
        fit_colour,
        output::ResidualMap,
        predict::{face_up_path_mm, zone_lab},
        problem::{GAIN_LOG_LIMIT, Problem, ViewData},
    },
    Scene, Small, basis_alpha, log_linear, quick_config, run, small_fixture, synthesize,
};
use crate::rough_plan::colour_fit::{
    forward::{SpectralModel, SurfaceMap},
    test_timing::{RigScene, smooth_truth, synthetic_photos},
};
use pleochroma::color::body_color::Illuminant;

const PROBLEM_DOC: &str = include_str!("../problem.rs");
const OUTPUT_DOC: &str = include_str!("../output.rs");
const DIAGONAL: &str = include_str!("../../../locate/calibrate/diagonal.rs");

/// The texts say what the code does. The weight text says the variance is floored with a
/// maximum, the end-point check says 400 to 720 nm, the stage count says two or three, no text
/// assumes eight views, and the diagonal edge with too few rays says so in its own words.
#[test]
fn the_solver_texts_state_what_the_code_does() {
    assert!(PROBLEM_DOC.contains("sigma^2 = max(photo variance"));
    assert!(!PROBLEM_DOC.contains("+ floor"));
    assert!(OUTPUT_DOC.contains("from 400 to 720 nm"));
    assert!(!OUTPUT_DOC.contains("from 400 to 700 nm"));
    assert!(OUTPUT_DOC.contains("three, or two when the common gain"));
    assert!(!OUTPUT_DOC.contains("7-view"));
    assert!(DIAGONAL.contains("has fewer than four usable clicks"));
    assert!(DIAGONAL.contains("has fewer than two views through the glass"));
}

/// The trace of the color fit reports real progress (the stage moves from 0 towards 1),
/// and the traces of an alignment step report progress inside the step, not only at its start.
#[test]
fn the_trace_and_the_alignment_traces_report_progress() {
    let scene = RigScene::new(24, 32, 0);
    let records = scene.trace(&SurfaceMap::polished(), None);
    let photos = synthetic_photos(&records, &*smooth_truth(1));
    let config = FitConfig {
        lovo: false,
        alignment: Some(AlignmentRefine {
            steps: 1,
            ..AlignmentRefine::default()
        }),
        ..quick_config()
    };
    let surfaces = SurfaceMap::polished();
    let inputs = FitInputs {
        forward: scene.input(&surfaces, None),
        observed: &photos,
        config: &config,
        surfaces_for_roughness: None,
    };
    let mut reports = Vec::new();
    fit_colour(&inputs, &AtomicBool::new(false), &mut |p| {
        reports.push((p.stage, p.fraction));
    })
    .expect("the color fit runs");
    let of = |stage: FitStage| -> Vec<f32> {
        reports
            .iter()
            .filter(|(s, _)| *s == stage)
            .map(|&(_, f)| f)
            .collect()
    };
    let tracing = of(FitStage::Tracing);
    assert!(
        tracing.iter().any(|&f| f > 0.0),
        "the trace stage never moved: {tracing:?}"
    );
    let alignment = of(FitStage::Alignment);
    assert!(
        alignment.iter().any(|&f| f > 0.0 && f < 1.0),
        "no progress inside the alignment step: {alignment:?}"
    );
    assert!(alignment.windows(2).all(|w| w[0] <= w[1]), "{alignment:?}");
}

/// A channel without a weight in a pixel is not part of the residual: the whitened rms
/// is the root of `chi2 / n_data` over the channels that were used, not diluted by a zero for
/// each unused channel.
#[test]
fn an_unused_channel_is_not_a_zero_residual_in_the_rms() {
    let Small {
        records,
        model,
        truth,
        mut photos,
    } = small_fixture(0.1);
    for view in &mut photos {
        for (index, variance) in view.variance.iter_mut().enumerate() {
            if index % 2 == 0 {
                variance[1] = f32::NAN;
            }
        }
    }
    let config = quick_config();
    let at = objective_at(
        &records,
        &photos,
        &config,
        &basis_alpha(&model, &truth),
        &[0.05, -0.05],
    )
    .expect("the objective");
    assert!(at.n_data > 0);
    let expected = (at.chi2 / at.n_data as f64).sqrt();
    assert!(
        (at.rms - expected).abs() <= 1e-4 * expected,
        "rms {} against sqrt(chi2 / n_data) {expected}",
        at.rms
    );
}

/// Moran's I of a map reads only the pixels a channel has weight in. Channel 1 has no
/// weight in the left half of an 8 x 8 map (its residual there is the zero a map stores for an
/// unused channel) and a checkerboard on the right; every channel's Moran's I over its own
/// weighted pixels is -1, so `map.moran` is -1. With the unused half counted as a zero residual
/// the channel would score about -0.93.
#[test]
fn an_unused_channel_does_not_enter_morans_i_of_the_map() {
    const SIDE: usize = 8;
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let config = quick_config();
    let mut problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let checker = |x: usize, y: usize| if (x + y) % 2 == 0 { 1.0_f32 } else { -1.0_f32 };
    let (mut whitened, mut inv_sigma) = (Vec::new(), Vec::new());
    for y in 0..SIDE {
        for x in 0..SIDE {
            let unused = x < SIDE / 2;
            let value = checker(x, y);
            whitened.push([value, if unused { 0.0 } else { value }, value]);
            inv_sigma.push([1.0, if unused { 0.0 } else { 1.0 }, 1.0]);
        }
    }
    problem.views = vec![ViewData {
        view: 0,
        width: SIDE,
        height: SIDE,
        obs: vec![[0.0; 3]; SIDE * SIDE],
        inv_sigma: inv_sigma.clone(),
        used_pixels: SIDE * SIDE,
    }];
    let map = ResidualMap {
        view: 0,
        width: SIDE,
        height: SIDE,
        whitened: whitened.clone(),
        valid: vec![true; SIDE * SIDE],
        moran: 0.0,
        rms: 0.0,
    };
    let structure = score_maps(vec![map], &problem);
    let moran = structure.maps[0].moran;
    let mut expected = f64::NEG_INFINITY;
    for c in 0..3 {
        let values: Vec<f64> = whitened.iter().map(|u| f64::from(u[c])).collect();
        let valid: Vec<bool> = inv_sigma.iter().map(|s| s[c] != 0.0).collect();
        expected = expected.max(moran_i(&values, &valid, SIDE, SIDE));
    }
    assert!(
        (moran - expected).abs() <= 1e-12,
        "{moran} against {expected}"
    );
    assert!(
        (moran + 1.0).abs() <= 1e-12,
        "the checkerboard is -1, got {moran}"
    );
    assert!(
        (structure.score - moran).abs() <= 1e-12,
        "{}",
        structure.score
    );
}

/// The held-out view's gain is bounded by three sigma of the gain prior, not free in
/// `e^-1..e`: a view that is uniformly half as bright does not get its gain explained away.
#[test]
fn the_held_out_gain_is_bounded_by_the_gain_prior() {
    let Small {
        records,
        model,
        truth,
        mut photos,
    } = small_fixture(0.0);
    let dark_view = photos[1].view;
    for value in &mut photos[1].values {
        *value = value.map(|c| 0.5 * c);
    }
    let config = FitConfig {
        lovo_iterations: 3,
        ..quick_config()
    };
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let mut x = truth;
    x.extend_from_slice(&[0.0, 0.0]);
    let ones = vec![1.0; model.n_params()];
    let report = lovo(
        &problem,
        &model,
        &x,
        &ones,
        &config,
        &AtomicBool::new(false),
    )
    .expect("the cross-validation runs")
    .expect("two views have pixels");
    let common = if config.fix_common_gain {
        GAIN_FIXED_SIGMA
    } else {
        config.gain_mean_sigma
    };
    let limit = (3.0 * config.gain_sigma.hypot(common)).min(GAIN_LOG_LIMIT);
    assert!(limit < 0.5, "the prior bound is tighter than a halving");
    for entry in &report.entries {
        assert!(entry.gain.ln().abs() <= limit + 1e-9, "{}", entry.gain);
    }
    let dark = report
        .entries
        .iter()
        .find(|e| e.view == dark_view)
        .expect("the dark view was held out");
    assert!(
        (dark.gain.ln() + limit).abs() < 1e-9,
        "the gain {} is not at the bound",
        dark.gain
    );
    assert!(dark.delta_e > 0.0);
}

/// The coverage window of the covariance, on a fast scene (two views, twelve fits), so it
/// runs in every test pass. The posterior covariance covers the truth at about one sigma: the
/// share of the Lab components inside one sigma lies in `0.5..=0.92` (about 0.68 for a covariance
/// of the right size), so both a covariance that is too narrow (low share) and one that is far
/// too wide (share near 1) fail. The slow twenty-fit twin on four views stays `#[ignore]`d as
/// `the_covariance_covers_the_truth_at_about_one_sigma`.
#[test]
fn the_covariance_coverage_window_holds_on_a_fast_scene() {
    let scene = Scene::new(2, None, 1);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let config = FitConfig {
        seeds: 2,
        stage1_iterations: 6,
        finalists: 1,
        lovo: false,
        threads: 1,
        mc_variance_scale: 0.0,
        ..FitConfig::default()
    };
    let truth = {
        let stone = log_linear(0.06, 0.1);
        let photos = synthesize(&records, &basis_alpha(&model, &stone), &[1.0; 2], 0.01, 100);
        run(&records, &photos, &config).chosen_fit().params.clone()
    };
    let path = face_up_path_mm(7.0);
    let truth_lab = zone_lab(&model, 0, &truth, path, Illuminant::D65);
    let (mut hits, mut total) = (0_usize, 0_usize);
    for seed in 1..=12_u64 {
        let photos = synthesize(
            &records,
            &basis_alpha(&model, &truth),
            &[1.0; 2],
            0.01,
            100 + seed,
        );
        let fit = run(&records, &photos, &config);
        let p = fit
            .prediction(0, 7.0, Illuminant::D65)
            .expect("a prediction");
        for c in 0..3 {
            total += 1;
            if (p.lab[c] - truth_lab[c]).abs() <= p.lab_sigma[c] {
                hits += 1;
            }
        }
    }
    let coverage = hits as f64 / total as f64;
    assert!(
        (0.5..=0.92).contains(&coverage),
        "1 sigma coverage {coverage} ({hits} of {total})"
    );
}
