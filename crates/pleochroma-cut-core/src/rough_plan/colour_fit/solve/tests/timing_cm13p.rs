//! Timing tool of the warm start of the final fit as the product runs it (CM-13P).
//!
//! `timing_fit` times the fit function cold and warm; this one times `fit_colour` itself, with the
//! roughness search the wizard runs, once as built (the final fit starts at the search's solution)
//! and once with the `seam` switch that makes the final fit start cold, as before CM-13.
//! Nothing here asserts a time. Run with
//! `cargo test --release -p pleochroma-cut-core timing_cm13p -- --ignored --nocapture` and read
//! the lines that start with `MEASURE CM-13P`.

use std::{sync::atomic::AtomicBool, time::Instant};

use pleochroma::color::body_color::{Illuminant, delta_e_2000};

use super::super::{
    ColourFit, FitConfig, FitInputs, ModelKind, ObservedView, RoughnessSearch, fit_colour,
    models::ChromophoreModel,
    seam::{self, Counters},
};
use crate::rough_plan::colour_fit::{
    forward::{SpectralModel, SurfaceMap},
    test_timing::{Measure, RigScene, SAMPLES, ms, smooth_truth, synthetic_photos},
};

/// The roughness the synthetic photos were traced at.
const TRUTH_ROUGHNESS: f32 = 0.3;
/// The width the face-up colors are compared at, mm.
const FACE_UP_MM: f64 = 7.0;

/// One fixture of the measurement.
struct Case {
    label: &'static str,
    /// Fit the tourmaline chromophore model (else the smooth basis).
    tourmaline: bool,
    /// Working pixels across each view.
    px: usize,
    /// The traces (and fits) of the roughness search; the wizard's default is 5.
    evaluations: usize,
}

/// The scenes and sizes of `timing_fit::timing_final_fit_warm_start`. The 96 pixel case searches
/// with the smallest allowed number of evaluations: its first search fit is a cold fit of 40 s or
/// more, and the tool must stay within a few minutes.
const CASES: [Case; 3] = [
    Case {
        label: "smooth_48",
        tourmaline: false,
        px: 48,
        evaluations: 5,
    },
    Case {
        label: "tourmaline_48",
        tourmaline: true,
        px: 48,
        evaluations: 5,
    },
    Case {
        label: "smooth_96",
        tourmaline: false,
        px: 96,
        evaluations: 2,
    },
];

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

/// The settings of the wizard's fit for a frosted stone with the roughness search (the defaults
/// of the wizard: the search model preferred when there is no host), without the
/// cross-validation, which both runs would repeat unchanged.
fn config_for(case: &Case) -> FitConfig {
    FitConfig {
        host_id: case.tourmaline.then(|| String::from("tourmaline")),
        preferred_model: (!case.tourmaline).then_some(ModelKind::SmoothBasis),
        lovo: false,
        roughness: Some(RoughnessSearch {
            evaluations: case.evaluations,
            ..RoughnessSearch::default()
        }),
        ..FitConfig::default()
    }
}

/// One whole `fit_colour` run.
struct Run {
    fit: ColourFit,
    /// The whole call, milliseconds.
    total_ms: f64,
    /// The counters the seam collected.
    counters: Counters,
}

/// Runs `fit_colour` once; `cold` makes its final fit start from the seeds.
fn run_once(scene: &RigScene, photos: &[ObservedView], config: &FitConfig, cold: bool) -> Run {
    let surfaces = SurfaceMap::polished();
    let frosted: &(dyn Fn(f32) -> SurfaceMap + Sync) = &SurfaceMap::frosted;
    let inputs = FitInputs {
        forward: scene.input(&surfaces, None),
        observed: photos,
        config,
        surfaces_for_roughness: Some(frosted),
    };
    seam::set_cold_final_fit(cold);
    let _ = seam::take_counters();
    let started = Instant::now();
    let fit = fit_colour(&inputs, &AtomicBool::new(false), &mut |_| {}).expect("fit_colour runs");
    let total_ms = ms(started.elapsed());
    seam::set_cold_final_fit(false);
    Run {
        fit,
        total_ms,
        counters: seam::take_counters(),
    }
}

/// The largest absolute difference of two vectors.
fn max_abs_diff(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

/// How far the warm result is from the cold one.
struct Moved {
    /// The largest difference of the fitted parameters (NaN when the chosen models differ).
    params: f64,
    /// The largest difference of the log-gains.
    gains: f64,
    /// The largest CIEDE2000 between the face-up colors (D65, 7 mm) of any zone.
    face_up: f64,
    /// The objective of the warm result minus that of the cold one.
    cost: f64,
}

/// Compares the chosen fits of the warm and the cold run.
fn compare(warm: &ColourFit, cold: &ColourFit) -> Moved {
    let (w, c) = (warm.chosen_fit(), cold.chosen_fit());
    let same_model = w.kind == c.kind && w.params.len() == c.params.len();
    let (params, gains) = if same_model {
        (
            max_abs_diff(&w.params, &c.params),
            max_abs_diff(&w.log_gains, &c.log_gains),
        )
    } else {
        (f64::NAN, f64::NAN)
    };
    let face_up = (0..warm.zone_absorptions().len())
        .map(|zone| {
            let lab = |fit: &ColourFit| {
                fit.prediction(zone, FACE_UP_MM, Illuminant::D65)
                    .expect("a face-up prediction")
                    .lab
            };
            delta_e_2000(lab(warm), lab(cold))
        })
        .fold(0.0, f64::max);
    Moved {
        params,
        gains,
        face_up,
        cost: w.cost - c.cost,
    }
}

/// Prints the line of one case.
fn print_case(case: &Case, scene: &RigScene, warm: &Run, cold: &Run) {
    let moved = compare(&warm.fit, &cold.fit);
    let rough = |run: &Run| run.fit.roughness.as_ref().map_or(f32::NAN, |r| r.roughness);
    Measure::new("CM-13P")
        .with("case", case.label)
        .with("px", scene.working_px)
        .with("evaluations", case.evaluations)
        .with(
            "threads",
            std::thread::available_parallelism().map_or(1, usize::from),
        )
        .ms("warm_total_ms", warm.total_ms)
        .ms("cold_total_ms", cold.total_ms)
        .num("saved_share", 1.0 - warm.total_ms / cold.total_ms, 3)
        .ms("warm_final_fit_ms", ms(warm.counters.fit_time))
        .ms("cold_final_fit_ms", ms(cold.counters.fit_time))
        .ms("warm_final_stage_ms", ms(warm.counters.stage_time))
        .ms("cold_final_stage_ms", ms(cold.counters.stage_time))
        .num(
            "fit_saved_share_of_cold_total",
            (ms(cold.counters.fit_time) - ms(warm.counters.fit_time)) / cold.total_ms,
            3,
        )
        .with("warm_fallbacks", warm.counters.fallbacks)
        .with("cold_fallbacks", cold.counters.fallbacks)
        .with("warm_iter", warm.fit.chosen_fit().iterations)
        .with("cold_iter", cold.fit.chosen_fit().iterations)
        .with("warm_converged", warm.fit.chosen_fit().converged)
        .with("cold_converged", cold.fit.chosen_fit().converged)
        .with("chosen", warm.fit.chosen_fit().kind.name())
        .num("warm_roughness", f64::from(rough(warm)), 4)
        .num("cold_roughness", f64::from(rough(cold)), 4)
        .sci("warm_minus_cold_cost", moved.cost)
        .sci("max_d_params", moved.params)
        .sci("max_d_gains", moved.gains)
        .sci("max_d_face_up_de2000", moved.face_up)
        .print();
}

/// Measures one case: the photos, then `fit_colour` warm and cold.
fn measure_case(case: &Case) {
    let scene = RigScene::new(case.px, SAMPLES, 0);
    let truth_records = scene.trace(&SurfaceMap::frosted(TRUTH_ROUGHNESS), None);
    let photos = synthetic_photos(&truth_records, &*truth_for(case.tourmaline));
    let config = config_for(case);
    let warm = run_once(&scene, &photos, &config, false);
    let cold = run_once(&scene, &photos, &config, true);
    print_case(case, &scene, &warm, &cold);
}

/// CM-13P: `fit_colour` end to end with the warm start of the final fit as built and with it
/// switched off.
///
/// Fixture: the cube of `timing_fit` (four orthographic cameras, 128 rays per pixel, photos made
/// at roughness 0.3 with noise 0.005), the roughness search of the wizard (golden section over
/// 0.05 to 0.6; 5 evaluations, 2 at 96 pixels), no cross-validation, the metamer spread on (as in
/// the wizard). Each case runs `fit_colour` once warm and once cold; the trace and the search are
/// the same in both, so the whole-call difference is the final fit. A run of a few seconds to a
/// minute is long enough that one repetition is the measurement. Estimated run time in a release
/// build: the two 48 pixel cases about 1 to 2 minutes together, the 96 pixel case about 2 to 3
/// minutes more (its cold fits take 40 s or more each), so about 4 to 5 minutes in all; run one
/// case alone with `-- timing_cm13p --ignored` after trimming `CASES` when that is too long.
#[test]
#[ignore = "timing tool: measures fit_colour with and without the warm start of the final fit (CM-13P); run with --release -- --ignored --nocapture"]
fn timing_cm13p_fit_colour_warm_start() {
    println!(
        "# CM-13P: warm_* = fit_colour as built (the final fit starts at the roughness search's \
         solution), cold_* = the same with the final fit started from the seeds (the seam), \
         *_total_ms = the whole fit_colour call, saved_share = 1 - warm_total / cold_total, \
         *_final_fit_ms = the model fits of the final fit_records_with (all models, with the cold \
         check), *_final_stage_ms = the whole final fit_records_with (fits, posterior, metamer \
         spread), fit_saved_share_of_cold_total = (cold_final_fit - warm_final_fit) / cold_total, \
         *_fallbacks = warm fits that did not converge and were followed by a cold fit, \
         max_d_* = largest difference warm minus cold of the parameters, of the gains and of the \
         face-up color at 7 mm D65 (CIEDE2000), warm_minus_cold_cost = objective of the warm \
         result minus the cold one (negative: the warm result is better)"
    );
    for case in &CASES {
        measure_case(case);
    }
}
