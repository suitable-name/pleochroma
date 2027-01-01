//! Recovery of the face-up color of stones cut from the rough.
//!
//! The predicted color of a 7 mm and a 12 mm stone cut from the
//! rough, under D65 and A, within CIEDE2000 1.5 (RAW tier) or 3.0 (JPEG tier), and the
//! leave-one-view-out median within 2.0 for both tiers.
//!
//! The full matrix (six roughs times five color cases, the JPEG tier, and photos rendered by the
//! independent main CPU tracer) and the model-class case with 700 cm^-1 lines
//! ([`ColourCase::NarrowLineBicolour`]) are `#[ignore]`d; run them on request with
//! `scripts/run_tests_on_request.sh`. The generator and prior checks run by default.
//!
//! The face-up criterion is `max(figure, min(1.25 x verified metamer spread x sqrt(max(delta chi2,
//! 1)), 2 x figure))`, with `delta chi2 = chi2(truth) - chi2(fit)`. One backlight and a
//! three-channel camera determine the 14-band spectrum only up to the camera's metamers, so a
//! correct fit beats the truth's data term by about the effective parameter count `k`. The truth
//! then sits outside the 1 sigma spread (the set `delta chi2 <= 1`) along most directions when
//! `k` is large. The figure (1.5 / 3.0) is the floor of that limit and is counted and printed for
//! every run; the allowance for the metamers is capped at twice the figure, so a fit that
//! states a large spread cannot excuse any error. Three
//! health assertions (the noise floor at the truth; the fit not worse than the truth beyond
//! `max(k + 3 sqrt(2 k), 2 k, 10)`, three standard deviations of a `chi2_k`; the fit not better
//! than the truth beyond that plus the tier's systematic allowance) catch a generator or tracer
//! mismatch, an optimiser failure or a prior bias. The module notes of `solve/models.rs` give the
//! measurements behind this.

use std::sync::atomic::AtomicBool;

use pleochroma_cut_core::rough_plan::colour_fit::{
    forward::ForwardRecords,
    solve::{
        ColourFit, FIT_BASIS_NM, FitConfig, ObjectiveAt, ObservedView, fit_records,
        fit_records_without_spread, objective_at,
    },
};

use crate::synth::{
    ColourCase, FaceUpError, Light, MAIN_TRACER_DEPTH, MainView, NoiseSpec, RoughKind, Setup,
    SetupSpec, Spectrum, Tier, face_up_errors, illuminant_label, photos_forward, projection_errors,
    quick_fit_config, render_main, truth_log_gains,
};
#[cfg(feature = "photo-decode")]
use crate::synth::{jpeg_round_trip, photos_jpeg, photos_jpeg_of};

/// The limit for photos from the independent main tracer: the figure of the JPEG tier.
///
/// The photos are noise-matched to the RAW tier (the camera, the light spectrum and the
/// wavelength grid are shared, and 1024 rays per working pixel give the RAW sensor's noise), so
/// the transport code is the only difference from a RAW photo. That difference is a systematic
/// error beyond the noise, as the compression is for a JPEG photo: in the bicolor case the fit
/// beats the truth's data term by 83 chi2 with 14.7 effective parameters, and one prediction
/// lies at dE 4.91. So this tier is judged by the figure of the tier that carries a systematic
/// error. Four of its five cases pass with the RAW figure as well.
///
/// The main-tracer runs also get [`MAIN_TRACER_SYSTEMATIC`] in the chi-square budget.
const MAIN_TRACER_LIMIT: f64 = Tier::Jpeg.face_up_limit();

/// The slack, in CIEDE2000, that the narrow-line case gets over the projection of its truth onto
/// the fit basis: the RAW face-up limit. See
/// [`narrow_line_bicolour_is_judged_against_its_projection`].
const NARROW_LINE_SLACK: f64 = Tier::Raw.face_up_limit();

/// The verified metamer spread is held, by the unit test
/// `the_spread_reaches_the_farthest_feasible_point_towards_the_truth_in_every_realisation`, to at
/// least 0.8 of the farthest feasible point of the data-only `delta chi2 <= 1` set towards the
/// truth; the face-up limit allows for the rest (1 / 0.8).
const SPREAD_COMPLETENESS: f64 = 1.25;

/// The most the metamer allowance may add to the figure: the face-up limit is never above this
/// multiple of the figure, whatever spread the fit reports.
///
/// The value is the recorded factor (2). A run of all 45 fits (360 predictions) with
/// this cap found 352 predictions within twice their figure; six predictions of the synthetic RAW
/// and JPEG photos lay at 2.03 to 2.81 times it, all under illuminant A and five of them at 12 mm,
/// in fits whose health checks pass and that beat the truth's data term by less than their
/// effective parameter count (the metamer limit of one backlight). Whether those six may be
/// excused by a wider cap is the owner's decision: the factor is not widened without it. Two more
/// predictions beyond twice the RAW figure belonged to the bicolor photos of the main tracer;
/// that tier has its own limit, [`MAIN_TRACER_LIMIT`].
const METAMER_CAP_FACTOR: f64 = 2.0;

/// The relative systematic difference allowed between the main tracer and the forward model: a
/// mean relative radiance difference of 1 %.
const MAIN_TRACER_SYSTEMATIC: f64 = 0.01;

/// The camera-ray samples per pixel of the forward trace for the main-tracer photos.
///
/// The records' Monte-Carlo noise enters the prediction as errors-in-variables. It biases the
/// fitted gain below 1 by about `var(noise) / var(signal)` (regression dilution) and raises
/// chi2/n by `1 + var(forward noise) / var(photo noise)`. Tracing 32 times more paths than the
/// photos (4096 against 1024 rays per pixel) reduces that excess to about a quarter, at little
/// cost since there are few pixels (10 x 10 per view).
const MAIN_FORWARD_SAMPLES: usize = 4096;
/// The rays per working pixel of the main tracer's photos.
const MAIN_TRACER_SPP: u32 = 1024;

/// A fit together with the objective evaluated at the TRUTH (the truth absorption and the truth
/// gains of the photos, with the very weights the fit used), the diagnostic of a failed fit.
struct Run {
    fit: ColourFit,
    at_truth: ObjectiveAt,
    /// The median relative Monte-Carlo error of the records and of the photos.
    noise: NoiseSummary,
    /// The natural logarithm of the gains the photos were made with (zeros for photos that carry
    /// none), for the report.
    truth_gains: Vec<f64>,
}

/// The median of `values` (0 when empty).
fn median(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// The median relative Monte-Carlo error of the records (clear stone; optical depth 1) and the
/// median relative noise of the photos' green channel, over the used pixels.
#[derive(Clone, Copy)]
struct NoiseSummary {
    /// The records' relative Monte-Carlo error at the clear stone.
    records_clear: f64,
    /// The records' relative Monte-Carlo error at an optical depth of 1 along the pixel's mean
    /// path.
    records_unit: f64,
    /// The photos' relative noise in the green channel.
    photo_green: f64,
}

impl NoiseSummary {
    /// The relative Monte-Carlo error of the forward records, at the clear stone and at an optical
    /// depth of 1 along the pixel's mean path, next to the relative noise of the photos' green
    /// channel, medians over the used pixels. When the records' error is not clearly below the
    /// photos' noise, the unmodelled record noise dilutes the fitted gain (see
    /// [`MAIN_FORWARD_SAMPLES`]).
    fn of(records: &ForwardRecords, photos: &[ObservedView]) -> Self {
        let (mut clear, mut unit, mut photo) = (Vec::new(), Vec::new(), Vec::new());
        for view in &records.views {
            let Some(observed) = photos.iter().find(|o| o.view == view.view) else {
                continue;
            };
            for p in 0..view.pixel_count() {
                if !view.is_valid(p) {
                    continue;
                }
                let mean_clear = f64::from(view.mc_mean_clear[p]);
                if mean_clear > 1e-6 {
                    clear.push(f64::from(view.mc_variance_clear[p]).sqrt() / mean_clear);
                }
                let mean_unit = f64::from(view.mc_mean[p]);
                if mean_unit > 1e-6 {
                    unit.push(f64::from(view.mc_variance[p]).sqrt() / mean_unit);
                }
                let value = f64::from(observed.values[p][1]);
                let variance = f64::from(observed.variance[p][1]);
                if value > 1e-6 && variance.is_finite() {
                    photo.push(variance.sqrt() / value);
                }
            }
        }
        Self {
            records_clear: median(clear),
            records_unit: median(unit),
            photo_green: median(photo),
        }
    }

    /// The line the report prints.
    fn line(&self) -> String {
        format!(
            "median relative noise: forward records {:.4} (clear stone) and {:.4} (optical depth 1), photos (green) {:.4}",
            self.records_clear, self.records_unit, self.photo_green
        )
    }
}

/// The figures every criterion of a run is judged with.
struct Judgement {
    /// Effective parameters of the chosen fit.
    k: f64,
    /// Residuals in the data term.
    n: f64,
    /// How far a correct fit's chi-square may sit from the truth's in either direction by the
    /// parameter count alone: the difference is a `chi2_k` variable (mean `k`, standard deviation
    /// `sqrt(2 k)`), so the budget is `k + 3 sqrt(2 k)`, at least `2 k` and at least 10. A plain
    /// `2 k` lies within that budget for `k` below 18.
    threshold: f64,
    /// `chi2(truth) - chi2(fit)`, the chi-square level the truth sits at above the fit (negative
    /// when the fit is WORSE than the truth).
    truth_excess: f64,
    /// The relative systematic error the tier's photos may carry beyond the noise.
    systematic: f64,
    /// `n (systematic / photo noise)^2`: the chi-square a systematic of the tier's allowance
    /// absorbs when the fit chases it (0 for the RAW tier).
    allowance: f64,
    /// `sqrt(max(truth_excess - k, 0) / n) * photo noise`: the relative systematic the fit
    /// absorbed, for the report.
    absorbed: f64,
    /// The chi-square per residual at the truth.
    per_truth: f64,
    /// The noise floor `per_truth` is judged against (`1 + 3 sqrt(2 / n)`).
    floor: f64,
    /// The median relative noise of the photos' green channel.
    photo_noise: f64,
}

impl Judgement {
    /// The figures of `run` for a tier whose photos may carry the relative `systematic` error.
    fn of(run: &Run, systematic: f64) -> Self {
        let chosen = run.fit.chosen_fit();
        let truth = &run.at_truth;
        let k = chosen.effective_params;
        let n = truth.n_data.max(1) as f64;
        let photo_noise = run.noise.photo_green;
        let truth_excess = truth.chi2 - chosen.chi2;
        let allowance = if systematic <= 0.0 || photo_noise <= 0.0 {
            0.0
        } else {
            n * (systematic / photo_noise).powi(2)
        };
        Self {
            k,
            n,
            threshold: 3.0f64.mul_add((2.0 * k).sqrt(), k).max(2.0 * k).max(10.0),
            truth_excess,
            systematic,
            allowance,
            absorbed: ((truth_excess - k).max(0.0) / n).sqrt() * photo_noise,
            per_truth: truth.chi2 / n,
            floor: 3.0f64.mul_add((2.0 / n).sqrt(), 1.0),
            photo_noise,
        }
    }

    /// `SPREAD_COMPLETENESS * spread * sqrt(max(truth_excess, 1))`: the farthest a point of the
    /// data-only `delta chi2 <= truth_excess` set can lie from the fit in CIEDE2000 along the
    /// spread's direction (the set is the 1 sigma set scaled by that square root).
    fn metamer_limit(&self, spread: f64) -> f64 {
        SPREAD_COMPLETENESS * spread * self.truth_excess.max(1.0).sqrt()
    }

    /// The metamer allowance of a prediction whose figure is `base`: [`Self::metamer_limit`] of
    /// its spread, capped at [`METAMER_CAP_FACTOR`] times the figure; a spread that is not a
    /// number allows nothing.
    fn metamer_allowance(&self, spread: f64, base: f64) -> f64 {
        if spread.is_finite() {
            self.metamer_limit(spread).min(METAMER_CAP_FACTOR * base)
        } else {
            0.0
        }
    }
}

/// How the face-up limit of a check is formed.
#[derive(Clone, Copy)]
enum Limit<'a> {
    /// The same limit for every prediction.
    Fixed(f64),
    /// The limit of each prediction is its projection error onto the fit basis plus the slack
    /// (the model-class case): `(projections in the order of face_up_errors, slack)`.
    AboveProjection(&'a [FaceUpError], f64),
}

/// The health misses of a run: the three chi-square assertions that catch a defect which the
/// metamer allowance must not excuse. The photos and the records must agree at the truth (the
/// noise floor); the fit must not be worse than the truth by more than
/// [`Judgement::threshold`] (an optimiser failure or a prior bias, see
/// [`not_at_optimum_verdict`]); and it must not beat the
/// truth by more than that plus the tier's systematic allowance (the photos then carry an error
/// the noise model does not describe).
fn health_misses(run: &Run, j: &Judgement) -> Vec<String> {
    let mut misses = Vec::new();
    if j.per_truth > j.floor {
        misses.push(format!(
            "chi2/n at the truth {:.3} is above the noise floor {:.3}: the photos and the records disagree (generator, tracer or noise-model mismatch)",
            j.per_truth, j.floor
        ));
    }
    if -j.truth_excess > j.threshold {
        misses.push(format!(
            "the fit's chi2 is {:.1} above the truth's, more than max(k + 3 sqrt(2 k), 2 k, 10) = {:.1}: {}",
            -j.truth_excess,
            j.threshold,
            not_at_optimum_verdict(run)
        ));
    }
    if j.truth_excess > j.threshold + j.allowance {
        misses.push(format!(
            "the fit beats the truth's chi2 by {:.1}, more than the {:.1} effective parameters (threshold {:.1}) and the tier's systematic allowance ({:.1} chi2 for a {:.2} % systematic against the photos' {:.2} % noise) explain: the photos carry an error the noise model does not (a generator, tracer or JPEG mismatch); the fit absorbed about {:.2} %",
            j.truth_excess,
            j.k,
            j.threshold,
            j.allowance,
            100.0 * j.systematic,
            100.0 * j.photo_noise,
            100.0 * j.absorbed
        ));
    }
    misses
}

/// The face-up misses of a run, with how many predictions meet the figure on its own (`met`)
/// out of how many there are (`total`). The limit of a prediction is the larger of that figure
/// (`limit`) and its metamer allowance ([`Judgement::metamer_limit`]), which is capped at
/// [`METAMER_CAP_FACTOR`] times the figure.
fn colour_misses(
    run: &Run,
    setup: &Setup,
    limit: Limit<'_>,
    j: &Judgement,
) -> (Vec<String>, usize, usize) {
    let fit = &run.fit;
    let (mut misses, mut met, mut total) = (Vec::new(), 0, 0);
    for (index, e) in face_up_errors(fit, &setup.truth).iter().enumerate() {
        let base = match limit {
            Limit::Fixed(value) => value,
            Limit::AboveProjection(projections, slack) => projections[index].delta_e + slack,
        };
        let spread = fit
            .prediction(e.zone, e.size_mm, e.illuminant)
            .map_or(f64::NAN, |p| p.metamer_spread);
        // The metamer allowance is capped; a spread that is not a number allows nothing.
        let allowance = j.metamer_allowance(spread, base);
        let face_up_limit = base.max(allowance);
        total += 1;
        if e.delta_e <= base {
            met += 1;
        }
        if e.delta_e > face_up_limit {
            misses.push(format!(
                "zone {} at {} mm under {}: face-up dE2000 {:.3} exceeds {face_up_limit:.3} = max(figure {base:.2}, min({SPREAD_COMPLETENESS} x spread {spread:.2} x sqrt(delta chi2 {:.1}), {METAMER_CAP_FACTOR} x figure)), truth {} the 1 sigma spread",
                e.zone,
                e.size_mm,
                illuminant_label(e.illuminant),
                e.delta_e,
                j.truth_excess.max(1.0),
                if e.delta_e <= spread { "INSIDE" } else { "OUTSIDE" },
            ));
        }
    }
    (misses, met, total)
}

/// Checks every zone of the fit against the truth of `setup` and the leave-one-view-out median.
/// All misses are collected into one message together with [`report`].
///
/// The face-up criterion is the metamer-limited one: the larger of the figure (`limit`) and the
/// metamer allowance `1.25 x verified metamer spread x sqrt(max(delta chi2, 1))`, where
/// `delta chi2` is the truth's data chi-square minus the fit's (see the module documentation and
/// [`Judgement::metamer_limit`]); a camera that sees the stone through one backlight cannot do
/// better than its metamers. The figure is never hidden: how many predictions meet it on their
/// own is counted and printed for every run, and a face-up miss names both figures and whether
/// the truth lies inside the verified spread. `systematic` is the relative error the
/// tier's photos may carry beyond the noise (it widens the chi-square budget of the health
/// assertions, see [`health_misses`]).
fn check(
    run: &Run,
    setup: &Setup,
    limit: Limit<'_>,
    lovo_limit: f64,
    label: &str,
    systematic: f64,
) {
    let j = Judgement::of(run, systematic);
    let mut misses = health_misses(run, &j);
    let (colour, met, total) = colour_misses(run, setup, limit, &j);
    misses.extend(colour);
    let lovo = run
        .fit
        .lovo
        .as_ref()
        .expect("four views allow the leave-one-view-out check");
    if lovo.median_delta_e > lovo_limit {
        misses.push(format!(
            "leave-one-view-out median {:.3} (max {:.3}) exceeds {lovo_limit}",
            lovo.median_delta_e, lovo.max_delta_e
        ));
    }
    let (truth_excess, k, absorbed_pct) = (j.truth_excess, j.k, 100.0 * j.absorbed);
    eprintln!(
        "{label}: the figure met for {met} of {total} predictions (the capped metamer allowance covers the rest); fit beats the truth by {truth_excess:.1} chi2 with {k:.1} effective parameters, absorbed systematic {absorbed_pct:.2} %"
    );
    assert!(
        misses.is_empty(),
        "{label}: {} criteria missed:\n  {}\n{}",
        misses.len(),
        misses.join("\n  "),
        report(run, setup, &j)
    );
}

/// Fits the photos and evaluates the objective at the truth.
///
/// `records_noise_in_weights` says whether the records' Monte-Carlo variance is added to the photo
/// variance (`mc_variance_scale` 1, the default) or not (0). The photos from `photos_forward` and
/// `photos_jpeg` are computed from the very records the fit evaluates, so they carry no
/// Monte-Carlo error of the records: for them the term must be 0. The main tracer's photos carry
/// their own per-pixel variance (`MainView::variance_of_mean`) and are compared with records
/// whose Monte-Carlo error is real model noise, so these fits include it. The records' relative
/// error is interpolated between the clear stone and an optical depth of 1, since judging it at
/// 0.3 per mm overstates a pale stone's error ten-fold.
///
/// `truth_gains` are the log-gains of the photos (the nominal exposure factors of the generator;
/// zeros for photos that carry none), for the objective at the truth.
fn fit_photos(
    setup: &Setup,
    records: &ForwardRecords,
    photos: &[ObservedView],
    label: &str,
    truth_gains: &[f64],
    records_noise_in_weights: bool,
) -> Run {
    let config = FitConfig {
        mc_variance_scale: if records_noise_in_weights { 1.0 } else { 0.0 },
        ..quick_fit_config(2)
    };
    let fit = fit_records(
        records,
        photos,
        &config,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_or_else(|e| {
        panic!(
            "{label}: the fit failed: {e} (zones {})",
            setup.truth.zone_count()
        )
    });
    let at_truth = objective_at(
        records,
        photos,
        &config,
        &|zone, lambda| setup.truth.alpha(zone, lambda),
        truth_gains,
    )
    .unwrap_or_else(|e| panic!("{label}: the objective at the truth failed: {e}"));
    Run {
        fit,
        at_truth,
        noise: NoiseSummary::of(records, photos),
        truth_gains: truth_gains.to_vec(),
    }
}

/// Traces `rough` with `colour`, makes the photos of `tier` and checks the recovery against
/// `judge`. Returns the fit for further checks.
fn recover(
    rough: RoughKind,
    colour: ColourCase,
    tier: Tier,
    against_projection: bool,
) -> ColourFit {
    let samples = match rough {
        RoughKind::Frosted | RoughKind::PolishedWindows => 128,
        _ => 64,
    };
    let setup = Setup::new(&SetupSpec {
        rough,
        colour,
        grid_px: tier.grid_px(),
        samples,
        ..SetupSpec::default()
    });
    let label = format!("{} / {} / {tier:?}", rough.label(), colour.label());
    let records = setup.trace();
    let grid = setup.views[0].grid;
    let total = setup.views.len() * grid.width * grid.height;
    assert!(
        records.valid_pixels() * 2 >= total,
        "{label}: only {} of {total} pixels are usable",
        records.valid_pixels()
    );
    let photos = match tier {
        Tier::Raw => photos_forward(&records, &setup.truth, &NoiseSpec::RAW, 11),
        #[cfg(feature = "photo-decode")]
        Tier::Jpeg => photos_jpeg(&records, &setup.truth, &NoiseSpec::RAW, 11, 90),
        #[cfg(not(feature = "photo-decode"))]
        Tier::Jpeg => panic!("{label}: the JPEG tier needs the `photo-decode` feature"),
    };
    let run = fit_photos(
        &setup,
        &records,
        &photos,
        &label,
        &truth_log_gains(records.views.len()),
        false,
    );
    if against_projection {
        let projections = projection_errors(&setup.truth);
        let figures: Vec<String> = projections
            .iter()
            .map(|e| {
                format!(
                    "zone {} {} mm {}: {:.2}",
                    e.zone,
                    e.size_mm,
                    illuminant_label(e.illuminant),
                    e.delta_e
                )
            })
            .collect();
        eprintln!(
            "{label}: projection dE2000 of the truth onto the {} fit bands (the criterion of each prediction is this plus {NARROW_LINE_SLACK}): {}",
            FIT_BASIS_NM.len(),
            figures.join("; ")
        );
        check(
            &run,
            &setup,
            Limit::AboveProjection(&projections, NARROW_LINE_SLACK),
            tier.lovo_limit(),
            &label,
            tier.systematic(),
        );
    } else {
        check(
            &run,
            &setup,
            Limit::Fixed(tier.face_up_limit()),
            tier.lovo_limit(),
            &label,
            tier.systematic(),
        );
    }
    run.fit
}

/// Traces `rough` with `colour`, makes the photos of `tier` and checks the recovery. Returns the
/// fit for further checks.
///
/// # Panics
///
/// When a criterion is missed.
pub fn run_recovery(rough: RoughKind, colour: ColourCase, tier: Tier) -> ColourFit {
    recover(rough, colour, tier, false)
}

/// Recovers the color of a cube in the white furnace from photos RENDERED BY THE MAIN CPU TRACER
/// (the forward model only supplies the path records the fit evaluates).
///
/// # Panics
///
/// When a criterion is missed.
pub fn run_main_tracer_recovery(colour: ColourCase) -> ColourFit {
    let setup = Setup::new(&SetupSpec {
        rough: RoughKind::Cube,
        colour,
        light: Light::Surround,
        spectrum: Spectrum::EnvironmentWhite,
        samples: MAIN_FORWARD_SAMPLES,
        max_depth: MAIN_TRACER_DEPTH as usize,
        ..SetupSpec::default()
    });
    let label = format!("main tracer photos / {}", colour.label());
    let records = setup.trace();
    let photos: Vec<ObservedView> = render_main(&setup, MAIN_TRACER_SPP, 0xBEEF_0000)
        .iter()
        .map(MainView::observed)
        .collect();
    // The main tracer's photos carry no exposure drift: the truth gains are all 1.
    let truth_gains = vec![0.0; records.views.len()];
    let run = fit_photos(&setup, &records, &photos, &label, &truth_gains, true);
    check(
        &run,
        &setup,
        Limit::Fixed(MAIN_TRACER_LIMIT),
        Tier::Raw.lovo_limit(),
        &label,
        MAIN_TRACER_SYSTEMATIC,
    );
    run.fit
}

mod report;
mod tests_generator;
mod tests_matrix;

use report::{not_at_optimum_verdict, report, terms_line};
