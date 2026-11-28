//! Timing tools of the fit started from a given solution (CM-13 and the fit half of CN-5).
//!
//! Nothing here asserts a time. Run with
//! `cargo test --release -p pleochroma-cut-core timing_ -- --ignored --nocapture` and read the
//! lines that start with `MEASURE`.

use std::sync::atomic::AtomicBool;

use pleochroma::color::body_color::{Illuminant, delta_e_2000};

use super::super::{
    FitConfig, ObservedView, fit_records_without_spread,
    fitter::fit_model,
    models::{ChromophoreModel, FitModel, SmoothBasisModel},
    predict::{face_up_path_mm, zone_lab},
    problem::{Normal, Problem},
};
use crate::rough_plan::colour_fit::{
    forward::{ForwardRecords, SpectralModel, SurfaceMap},
    test_timing::{
        Measure, RigScene, SAMPLES, bicolour, smooth_truth, synthetic_photos, time_mean,
    },
};

/// The roughness the synthetic photos were traced at.
const TRUTH_ROUGHNESS: f32 = 0.3;
/// The two points a golden-section search over 0.05 to 0.6 evaluates first.
const SEARCH_POINTS: [f32; 2] = [0.260_08, 0.389_92];
/// The width the face-up colors are compared at, mm.
const FACE_UP_MM: f64 = 7.0;

/// The largest absolute difference of two vectors.
fn max_abs_diff(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

/// The largest CIEDE2000 between the face-up colors of any zone for two parameter vectors.
fn face_up_shift(model: &dyn FitModel, zones: usize, a: &[f64], b: &[f64]) -> f64 {
    let np = model.n_params();
    let path = face_up_path_mm(FACE_UP_MM);
    (0..zones)
        .map(|zone| {
            let lab =
                |x: &[f64]| zone_lab(model.as_spectral(), zone, &x[..np], path, Illuminant::D65);
            delta_e_2000(lab(a), lab(b))
        })
        .fold(0.0, f64::max)
}

/// The cores of the machine (what `FitConfig::threads == 0` uses).
fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

// ---------------------------------------------------------------------------------------------
// CM-13: the final fit from a warm start
// ---------------------------------------------------------------------------------------------

/// One fixture of the final-fit measurement.
struct Case {
    label: &'static str,
    /// Fit the tourmaline chromophore model (else the smooth basis).
    tourmaline: bool,
    /// Working pixels across each view.
    px: usize,
}

const CASES: [Case; 3] = [
    Case {
        label: "smooth_48",
        tourmaline: false,
        px: 48,
    },
    Case {
        label: "smooth_96",
        tourmaline: false,
        px: 96,
    },
    Case {
        label: "tourmaline_48",
        tourmaline: true,
        px: 48,
    },
];

fn model_for(tourmaline: bool) -> Box<dyn FitModel> {
    if tourmaline {
        Box::new(ChromophoreModel::new("tourmaline", &[], 1).expect("tourmaline is in the catalog"))
    } else {
        Box::new(SmoothBasisModel::new(1))
    }
}

/// The one-zone absorption the photos are made from.
fn truth_for(tourmaline: bool) -> Box<dyn Fn(usize, f64) -> f64> {
    if !tourmaline {
        return smooth_truth(1);
    }
    let model = ChromophoreModel::new("tourmaline", &[], 1).expect("tourmaline is in the catalog");
    let ids = model.elements().to_vec();
    let index_of = |id: &str| {
        ids.iter()
            .position(|e| e == id)
            .expect("a selectable element")
    };
    let mut truth: Vec<f64> = (0..ids.len()).map(|i| model.log_amount(i, 0.0)).collect();
    truth[index_of("Mn")] = model.log_amount(index_of("Mn"), 0.05);
    truth[index_of("Fe")] = model.log_amount(index_of("Fe"), 1.5);
    Box::new(move |zone, lambda| model.alpha(zone, lambda, &truth))
}

/// The settings of the wizard's fit (the defaults) with the host of the case.
fn config_for(tourmaline: bool) -> FitConfig {
    FitConfig {
        host_id: tourmaline.then(|| String::from("tourmaline")),
        preferred_model: None,
        lovo: false,
        ..FitConfig::default()
    }
}

/// The objective the roughness search ranks its evaluations by.
fn comparable(problem: &Problem<'_>, normal: &Normal) -> f64 {
    (normal.cost + problem.log_sigma_sum()) / normal.n_data.max(1) as f64
}

/// The records and the solution the roughness search hands to the final fit: the two first
/// points of the golden-section search (the first from the seeds, the second warm from the
/// first), the better one by the search's own objective.
fn roughness_solution(
    scene: &RigScene,
    photos: &[ObservedView],
    config: &FitConfig,
    model: &dyn FitModel,
) -> (ForwardRecords, Vec<f64>) {
    let cancel = AtomicBool::new(false);
    let mut best: Option<(f64, ForwardRecords, Vec<f64>)> = None;
    let mut warm: Option<Vec<f64>> = None;
    for alpha in SEARCH_POINTS {
        let records = scene.trace(&SurfaceMap::frosted(alpha), None);
        let (cost, x) = {
            let problem = Problem::new(&records, photos, config).expect("the problem builds");
            let fitted = fit_model(&problem, model, config, &cancel, warm.as_deref())
                .expect("the search fit runs");
            (comparable(&problem, &fitted.normal), fitted.x)
        };
        warm = Some(x.clone());
        if best.as_ref().is_none_or(|(c, _, _)| cost < *c) {
            best = Some((cost, records, x));
        }
    }
    let (_, records, x) = best.expect("two points were evaluated");
    (records, x)
}

fn measure_final_fit(case: &Case) {
    let cancel = AtomicBool::new(false);
    let scene = RigScene::new(case.px, SAMPLES, 0);
    let truth_records = scene.trace(&SurfaceMap::frosted(TRUTH_ROUGHNESS), None);
    let photos = synthetic_photos(&truth_records, &*truth_for(case.tourmaline));
    let config = config_for(case.tourmaline);
    let model = model_for(case.tourmaline);
    let (records, x_rough) = roughness_solution(&scene, &photos, &config, &*model);
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let np = model.n_params();

    let cold = time_mean(|| {
        fit_model(&problem, &*model, &config, &cancel, None).expect("the cold fit runs")
    });
    let warm = time_mean(|| {
        fit_model(&problem, &*model, &config, &cancel, Some(&x_rough)).expect("the warm fit runs")
    });
    let whole = time_mean(|| {
        fit_records_without_spread(&records, &photos, &config, &cancel, &mut |_| {})
            .expect("the fit runs")
    });
    let (c, w) = (&cold.last, &warm.last);
    Measure::new("CM-13")
        .with("case", case.label)
        .with("px", scene.working_px)
        .with("views", problem.view_count())
        .with("pixels", problem.used_pixels())
        .with("params", np)
        .with("threads", cores())
        .ms("cold_fit_ms", cold.mean_ms)
        .ms("warm_fit_ms", warm.mean_ms)
        .ms("fit_records_ms", whole.mean_ms)
        .num("cold_share", cold.mean_ms / whole.mean_ms, 3)
        .num(
            "saved_share",
            (cold.mean_ms - warm.mean_ms) / whole.mean_ms,
            3,
        )
        .with("cold_iter", c.iterations)
        .with("warm_iter", w.iterations)
        .with(
            "cold_stages",
            format!("{:?}", c.iterations_per_stage).replace(' ', ""),
        )
        .with("cold_converged", c.converged)
        .with("warm_converged", w.converged)
        .with(
            "reps",
            format!("{}/{}/{}", cold.reps, warm.reps, whole.reps),
        )
        .sci("cold_cost", c.normal.cost)
        .sci("warm_minus_cold_cost", w.normal.cost - c.normal.cost)
        .sci("max_d_params", max_abs_diff(&c.x[..np], &w.x[..np]))
        .sci("max_d_gains", max_abs_diff(&c.x[np..], &w.x[np..]))
        .sci(
            "max_d_face_up_de2000",
            face_up_shift(&*model, 1, &c.x, &w.x),
        )
        .sci(
            "rough_to_cold_params",
            max_abs_diff(&x_rough[..np], &c.x[..np]),
        )
        .sci(
            "rough_to_cold_de2000",
            face_up_shift(&*model, 1, &x_rough, &c.x),
        )
        .print();
}

/// CM-13: the final multi-start fit of `fit_records` against the same fit started at the
/// solution of the skin roughness search.
///
/// Fixture: a 10 mm cube seen from four orthographic cameras, 128 rays per pixel, photos made at
/// a roughness the search does not hit exactly, noise 0.005. The search's two first golden-section
/// points are traced and fitted as `golden_roughness` does (the first from the seeds, the second
/// warm from the first); the better one stands for the search's result. The wizard's working grid
/// is at most 384 pixels across; the cost of a fit grows with the pixel count, so read the 48 and
/// 96 pixel cases as a line and extend it. Estimated run time in a release build: 1 to 3
/// minutes.
#[test]
#[ignore = "timing tool: measures the final fit from its seeds against a warm start (CM-13); run with --release -- --ignored --nocapture"]
fn timing_final_fit_warm_start() {
    println!(
        "# CM-13: cold_fit_ms = fit_model from the seeds (the multi-start of fit_records), \
         warm_fit_ms = the same fit started at the roughness search's solution, fit_records_ms = \
         fit_records_without_spread (lovo off, no metamer search; the full fit_records adds both), \
         cold_share = cold_fit_ms / fit_records_ms, saved_share = (cold - warm) / fit_records_ms; \
         max_d_* = largest difference warm minus cold of the parameters, of the gains and of the \
         face-up color at 7 mm D65 (CIEDE2000); rough_to_cold_* = how far the search's solution is \
         from the final cold solution"
    );
    for case in &CASES {
        measure_final_fit(case);
    }
}

// ---------------------------------------------------------------------------------------------
// CN-5: the fit of a refinement evaluation from the base fit
// ---------------------------------------------------------------------------------------------

/// Working pixels across each view of the refinement fixture.
const REFINE_PX: usize = 48;
/// The finite-difference step of `RefineOptions::default()`, mm.
const REFINE_STEP_MM: f64 = 0.15;

/// The whitened residuals of the fit `x`, view after view, `None` where a pixel is not used.
fn residuals(problem: &Problem<'_>, model: &dyn FitModel, x: &[f64]) -> Vec<Option<[f64; 3]>> {
    problem
        .whitened_all(model, x)
        .expect("the residuals")
        .into_iter()
        .flatten()
        .collect()
}

/// The largest and the root-mean-square difference of two residual vectors over the entries
/// that are used in both.
fn difference(a: &[Option<[f64; 3]>], b: &[Option<[f64; 3]>]) -> (f64, f64) {
    let (mut largest, mut sum, mut count) = (0.0_f64, 0.0_f64, 0_usize);
    for (x, y) in a.iter().zip(b) {
        if let (Some(x), Some(y)) = (x, y) {
            for (u, v) in x.iter().zip(y) {
                let d = u - v;
                largest = largest.max(d.abs());
                sum = d.mul_add(d, sum);
                count += 1;
            }
        }
    }
    (largest, (sum / count.max(1) as f64).sqrt())
}

/// CN-5: one evaluation of a refinement fits again from the seeds; this tool starts the same fit
/// at the base geometry's solution and compares.
///
/// Fixture: the bicolour (two zones, a half space at the boundary x = 0.3 mm in the photos), the
/// base geometry at 0, the candidate geometry at the refinement's finite-difference step of
/// 0.15 mm, 48 pixels across each of four views. `signal_*` is the change of the whitened residual
/// between the base fit and the cold fit of the candidate (what a Jacobian column is made of),
/// `noise_*` the difference between the warm and the cold fit of the candidate: a warm start is
/// harmless to the Jacobian only where the noise is far below the signal. Estimated run time in
/// a release build: about a minute.
#[test]
#[ignore = "timing tool: measures a refinement evaluation's fit from the seeds against the base fit's solution (CN-5); run with --release -- --ignored --nocapture"]
fn timing_refine_fit_warm_start() {
    println!(
        "# CN-5: cold_fit_ms = fit_model of the candidate geometry from the seeds, warm_fit_ms = \
         the same fit started at the base geometry's solution, fit_records_ms = \
         fit_records_without_spread of the candidate (what one evaluation fits), cold_share = \
         cold_fit_ms / fit_records_ms; max_d_* = warm minus cold; signal_* = whitened residual \
         change between the base fit and the candidate's cold fit, noise_* = warm minus cold \
         residual of the candidate (max and rms over the pixels used in both)"
    );
    let cancel = AtomicBool::new(false);
    let scene = RigScene::new(REFINE_PX, SAMPLES, 0);
    let surfaces = SurfaceMap::polished();
    let truth_zoned = bicolour(0.3);
    let truth_records = scene.trace(&surfaces, Some(&truth_zoned));
    let photos = synthetic_photos(&truth_records, &*smooth_truth(2));
    let (base_zoned, cand_zoned) = (bicolour(0.0), bicolour(REFINE_STEP_MM));
    let base_records = scene.trace(&surfaces, Some(&base_zoned));
    let cand_records = scene.trace(&surfaces, Some(&cand_zoned));
    let config = FitConfig {
        lovo: false,
        ..FitConfig::default()
    };
    let model = SmoothBasisModel::new(2);
    let base_problem = Problem::new(&base_records, &photos, &config).expect("the base problem");
    let cand_problem =
        Problem::new(&cand_records, &photos, &config).expect("the candidate problem");
    let base = fit_model(&base_problem, &model, &config, &cancel, None).expect("the base fit");

    let cold = time_mean(|| {
        fit_model(&cand_problem, &model, &config, &cancel, None).expect("the cold fit runs")
    });
    let warm = time_mean(|| {
        fit_model(&cand_problem, &model, &config, &cancel, Some(&base.x))
            .expect("the warm fit runs")
    });
    let whole = time_mean(|| {
        fit_records_without_spread(&cand_records, &photos, &config, &cancel, &mut |_| {})
            .expect("the fit runs")
    });
    let (c, w) = (&cold.last, &warm.last);
    let np = model.n_params();
    let u_base = residuals(&base_problem, &model, &base.x);
    let u_cold = residuals(&cand_problem, &model, &c.x);
    let u_warm = residuals(&cand_problem, &model, &w.x);
    let (signal_max, signal_rms) = difference(&u_cold, &u_base);
    let (noise_max, noise_rms) = difference(&u_warm, &u_cold);
    Measure::new("CN-5")
        .with("case", "bicolour_candidate")
        .with("px", scene.working_px)
        .with("views", cand_problem.view_count())
        .with("pixels", cand_problem.used_pixels())
        .with("params", np)
        .with("threads", cores())
        .ms("cold_fit_ms", cold.mean_ms)
        .ms("warm_fit_ms", warm.mean_ms)
        .ms("fit_records_ms", whole.mean_ms)
        .num("cold_share", cold.mean_ms / whole.mean_ms, 3)
        .num(
            "saved_share",
            (cold.mean_ms - warm.mean_ms) / whole.mean_ms,
            3,
        )
        .with("base_iter", base.iterations)
        .with("cold_iter", c.iterations)
        .with("warm_iter", w.iterations)
        .with(
            "reps",
            format!("{}/{}/{}", cold.reps, warm.reps, whole.reps),
        )
        .sci("warm_minus_cold_cost", w.normal.cost - c.normal.cost)
        .sci("max_d_params", max_abs_diff(&c.x[..np], &w.x[..np]))
        .sci("max_d_face_up_de2000", face_up_shift(&model, 2, &c.x, &w.x))
        .sci("signal_max", signal_max)
        .sci("signal_rms", signal_rms)
        .sci("noise_max", noise_max)
        .sci("noise_rms", noise_rms)
        .num(
            "noise_over_signal_rms",
            noise_rms / signal_rms.max(1e-300),
            4,
        )
        .print();
}
