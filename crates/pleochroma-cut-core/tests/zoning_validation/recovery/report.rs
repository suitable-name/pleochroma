//! The failure report of a recovery run: the fit next to the truth, and the diagnosis it prints.

use std::fmt::Write as _;

use pleochroma::optics::absorption::BODY_COLOR_BASIS_NM;
use pleochroma_cut_core::rough_plan::colour_fit::{
    forward::SpectralModel,
    solve::{ColourFit, FIT_BASIS_NM, ModelKind, SmoothBasisModel},
};

use super::{Judgement, Run, SPREAD_COMPLETENESS};
use crate::synth::{
    FaceUpError, Setup, face_up_errors, illuminant_label, projection_errors,
    projection_max_alpha_error,
};

/// What a fit that is worse than the truth by more than the threshold means: the optimiser lost a
/// lower total objective, or a prior charges the truth more than the fit.
pub(super) fn not_at_optimum_verdict(run: &Run) -> String {
    let chosen = run.fit.chosen_fit();
    let truth = &run.at_truth;
    if truth.total < chosen.cost {
        format!(
            "the fit is not at the truth optimum, and the TOTAL objective is lower at the truth ({:.1}) than at the fit ({:.1}): OPTIMISER FAILURE",
            truth.total, chosen.cost
        )
    } else {
        let (name, at_fit, at_truth) =
            prior_term_charging_the_truth(&chosen.prior_terms, &truth.prior_terms);
        format!(
            "the fit is not at the truth optimum, but its total objective ({:.1}) is not above the truth's ({:.1}): PRIOR BIAS, the {name} prior charges the truth most ({at_truth:.1} at the truth against {at_fit:.1} at the fit)",
            chosen.cost, truth.total
        )
    }
}

/// A report of the fit next to the truth: per zone the face-up Lab (truth, fitted, the fit's own
/// CIEDE2000 posterior radius and its metamer spread, whether the truth lies inside the spread,
/// the projection of the truth onto the fit basis), the absorption at the basis centres, the gains
/// and chi-square, and the chi-square, the prior cost per term and Moran's I at the truth.
///
/// It is part of every failure message, so a failed run explains itself:
///
/// * `chi2 at truth` about the number of residuals: the photos and the records agree. If the fit
///   is clearly above it, the optimiser or a degeneracy (gain against absorption) lost the truth.
/// * `chi2 at truth` far above the number of residuals: the truth itself does not fit, a
///   generator or tracer mismatch.
/// * an error well inside `radius` is a data limit (identifiability), one far outside it is a bias
///   (prior, model or a bug); an error inside the `metamer spread` is a metamer limit of the
///   camera data and not a defect of the fit; an error at or below the `projection` figure is a
///   limit of the model class (the fit basis cannot represent the truth any better). The `limit`
///   of each prediction is its metamer spread scaled to the chi-square level the truth sits at
///   ([`Judgement::metamer_limit`]); an error inside it is what the data's own confidence region
///   allows.
/// * the prior cost per term at the fit and at the truth (`name fit/truth`): the truth's cost
///   should be a few units per zone; a term that charges the truth far more than the fit is the
///   prior bias.
pub(super) fn report(run: &Run, setup: &Setup, j: &Judgement) -> String {
    let mut out = String::new();
    let projection = projection_errors(&setup.truth);
    summary_lines(&mut out, (run, setup, j), &projection);
    gain_lines(&mut out, run);
    zone_lines(&mut out, (run, setup, j), &projection);
    out
}

/// The header of the report: the fit's chi-square, the same at the truth, the objectives, the
/// priors and the diagnosis.
fn summary_lines(
    out: &mut String,
    (run, setup, j): (&Run, &Setup, &Judgement),
    projection: &[FaceUpError],
) {
    let fit = &run.fit;
    let chosen = fit.chosen_fit();
    let _ = writeln!(
        out,
        "model {:?}, chi2 {:.1} over {} residuals (chi2/dof {:.3}, {:.1} effective parameters), iterations {} (converged {}), roughness {:?}, Moran {:.3}, residual rms {:.3}",
        chosen.kind,
        chosen.chi2,
        chosen.n_data,
        chosen.chi2 / (chosen.n_data as f64 - chosen.effective_params).max(1.0),
        chosen.effective_params,
        chosen.iterations,
        chosen.converged,
        fit.roughness.as_ref().map(|r| r.roughness),
        fit.structured_score,
        fit.residual_rms
    );
    let truth = &run.at_truth;
    let per_fit = chosen.chi2 / chosen.n_data.max(1) as f64;
    let _ = writeln!(
        out,
        "chi2 at truth {:.1} over {} residuals (chi2/n {:.3}), Moran at truth {:.3}, rms at truth {:.3}; at the fit chi2/n {:.3}, Moran {:.3}",
        truth.chi2,
        truth.n_data,
        j.per_truth,
        truth.moran,
        truth.rms,
        per_fit,
        fit.structured_score
    );
    let _ = writeln!(
        out,
        "Birge ratio R {:.3} (the stone region: robust chi2 / (n - effective parameters); above {} the covariance and radii are inflated by it); {}",
        chosen.birge_ratio,
        pleochroma_cut_core::rough_plan::colour_fit::solve::BIRGE_THRESHOLD,
        run.noise.line()
    );
    // The TOTAL objective (data plus priors) at the fit and at the truth.
    let _ = writeln!(
        out,
        "objective at the fit {:.1} = data {:.1} + priors {:.1} [{}]",
        chosen.cost,
        chosen.data_cost,
        chosen.cost - chosen.data_cost,
        terms_line(&chosen.prior_terms)
    );
    let _ = writeln!(
        out,
        "objective at the truth {:.1} = data {:.1} + priors {:.1} [{}] (priors of the truth projected onto the {} fit bands, largest alpha difference {:.4}/mm)",
        truth.total,
        truth.data_cost,
        truth.prior_cost,
        terms_line(&truth.prior_terms),
        FIT_BASIS_NM.len(),
        truth.projection_max_error
    );
    let _ = writeln!(
        out,
        "prior cost per term, fit/truth: {} (the truth's smoothness and magnitude terms are expected at a few units per zone)",
        paired_terms_line(&chosen.prior_terms, &truth.prior_terms)
    );
    // The classification uses the chi2 difference, not the two chi2/n against 1.
    let _ = writeln!(
        out,
        "delta chi2 = truth - fit = {:.1} over {:.0} residuals (positive: the fit beats the truth) against the threshold max(k + 3 sqrt(2 k), 2 k, 10) for k = {:.1} effective parameters = {:.1}; chi2/n at truth {:.3} against {:.3}",
        j.truth_excess, j.n, j.k, j.threshold, j.per_truth, j.floor
    );
    let (inside, total) = truth_inside_spread(fit, setup);
    let worst_projection = projection.iter().map(|e| e.delta_e).fold(0.0, f64::max);
    let _ = writeln!(
        out,
        "truth within the verified 1 sigma metamer spread for {inside} of {total} predictions; projection of the truth onto the {} fit bands: worst dE2000 {worst_projection:.2}",
        FIT_BASIS_NM.len()
    );
    let verdict = if -j.truth_excess > j.threshold {
        not_at_optimum_verdict(run)
    } else if j.per_truth > j.floor {
        "the fit is as good as the truth, but both are above the noise floor: the photos and the records disagree (generator, tracer or noise-model mismatch)".to_owned()
    } else {
        // The spread is the 1 sigma set, `delta chi2 <= 1`. A correct fit beats the truth's data
        // term by about its effective parameter count, so the truth sits at `delta chi2 ~ chi2_k`
        // from the fit and lies outside that set along most directions when `k` is large. The
        // scaled spread is the set at the truth's level.
        let (inside_scaled, _) = truth_inside_scaled_spread(fit, setup, j);
        format!(
            "identifiability: fit and truth are both at the noise floor and the fit beats the truth by {:.1} chi2 against the {:.1} parameters' expectation: a metamer limit of the camera data (the truth sits at delta chi2 about k from a correct fit, so it lies outside the 1 sigma spread along most directions when k is large; it is within the 1 sigma spread for {inside} of {total} predictions and within {SPREAD_COMPLETENESS} x spread x sqrt(delta chi2) for {inside_scaled} of {total})",
            j.truth_excess, j.k
        )
    };
    let _ = writeln!(out, "diagnosis: {verdict}");
}

/// The gains of the fit next to the gains the photos were made with.
fn gain_lines(out: &mut String, run: &Run) {
    let chosen = run.fit.chosen_fit();
    let gains: Vec<String> = chosen
        .view_ids
        .iter()
        .zip(&chosen.log_gains)
        .map(|(v, g)| format!("view {v}: {:.4}", g.exp()))
        .collect();
    let truth_gains: Vec<String> = run
        .truth_gains
        .iter()
        .map(|g| format!("{:.4}", g.exp()))
        .collect();
    let _ = writeln!(
        out,
        "gains {} (truth [{}])",
        gains.join(", "),
        truth_gains.join(", ")
    );
}

/// Write predictions in size and illuminant order, consuming one projection per pair.
fn zone_predictions(
    out: &mut String,
    (run, setup, j): (&Run, &Setup, &Judgement),
    zone: usize,
    projection_iter: &mut std::slice::Iter<'_, FaceUpError>,
) {
    let fit = &run.fit;
    for size_mm in crate::synth::SIZES_MM {
        for illuminant in crate::synth::illuminants() {
            let truth_lab = setup.truth.face_up_lab(zone, size_mm, illuminant);
            let projected = projection_iter.next().map_or(f64::NAN, |e| e.delta_e);
            if let Some(p) = fit.prediction(zone, size_mm, illuminant) {
                let error = pleochroma::color::body_color::delta_e_2000(truth_lab, p.lab);
                let _ = writeln!(
                    out,
                    "  {size_mm} mm {}: truth Lab [{:.1} {:.1} {:.1}] fitted [{:.1} {:.1} {:.1}] dE2000 {:.2} (posterior radius {:.2}, verified metamer spread {:.2}, unverified {:.2}, truth {} the 1 sigma spread; projection dE2000 {:.2}, limit {:.2})",
                    illuminant_label(illuminant),
                    truth_lab[0],
                    truth_lab[1],
                    truth_lab[2],
                    p.lab[0],
                    p.lab[1],
                    p.lab[2],
                    error,
                    p.delta_e_radius,
                    p.metamer_spread,
                    p.metamer_spread_unverified,
                    if error <= p.metamer_spread {
                        "within"
                    } else {
                        "OUTSIDE"
                    },
                    projected,
                    j.metamer_limit(p.metamer_spread)
                );
            }
        }
    }
}

/// Per zone: the face-up colors, and the absorption at the fit centres and of the 7-band export.
fn zone_lines(
    out: &mut String,
    (run, setup, j): (&Run, &Setup, &Judgement),
    projection: &[FaceUpError],
) {
    let fit = &run.fit;
    let chosen = fit.chosen_fit();
    let fitted = fit.zone_absorptions();
    let smooth_model = SmoothBasisModel::new(setup.truth.zone_count());
    let mut projection_iter = projection.iter();
    for zone in 0..setup.truth.zone_count() {
        let _ = writeln!(
            out,
            "zone {zone}: (truth projected onto the fit basis: largest alpha difference {:.4}/mm)",
            projection_max_alpha_error(&setup.truth, zone)
        );
        zone_predictions(out, (run, setup, j), zone, &mut projection_iter);
        // The fit is evaluated on the 14 fit centres; the 7-band export (what the GPU renderer
        // sees) is printed separately, so a refit misfit is visible.
        let truth_fit_alpha: Vec<String> = FIT_BASIS_NM
            .iter()
            .map(|&(c, _)| format!("{:.4}", setup.truth.alpha(zone, f64::from(c))))
            .collect();
        let fit_alpha: Vec<String> = FIT_BASIS_NM
            .iter()
            .map(|&(c, _)| {
                if chosen.kind == ModelKind::SmoothBasis {
                    format!(
                        "{:.4}",
                        smooth_model.alpha(zone, f64::from(c), &chosen.params)
                    )
                } else {
                    "n/a".to_owned()
                }
            })
            .collect();
        let fit_centres: Vec<String> = FIT_BASIS_NM
            .iter()
            .map(|&(c, _)| format!("{c:.0}"))
            .collect();
        let _ = writeln!(
            out,
            "  alpha/mm at the fit centers {} nm: truth [{}] fit [{}]",
            fit_centres.join(" "),
            truth_fit_alpha.join(" "),
            fit_alpha.join(" ")
        );
        let truth_alpha: Vec<String> = BODY_COLOR_BASIS_NM
            .iter()
            .map(|&(c, _)| format!("{:.4}", setup.truth.alpha(zone, f64::from(c))))
            .collect();
        let fitted_alpha: Vec<String> = BODY_COLOR_BASIS_NM
            .iter()
            .map(|&(c, _)| {
                format!(
                    "{:.4}",
                    fitted
                        .get(zone)
                        .map_or(f64::NAN, |z| z.alpha(f64::from(c), None))
                )
            })
            .collect();
        let centres: Vec<String> = BODY_COLOR_BASIS_NM
            .iter()
            .map(|&(c, _)| format!("{c:.0}"))
            .collect();
        let _ = writeln!(
            out,
            "  alpha/mm of the 7-band export at {} nm: truth [{}] export [{}]",
            centres.join(" "),
            truth_alpha.join(" "),
            fitted_alpha.join(" ")
        );
    }
}

/// The prior term that charges the truth most against the fit, as `(name, fit, truth)`: the
/// largest `truth - fit`, the term that drives the fit away from the truth.
fn prior_term_charging_the_truth(
    fit: &[(String, f64)],
    truth: &[(String, f64)],
) -> (String, f64, f64) {
    let mut best = (String::from("none"), 0.0, 0.0);
    let mut best_gap = f64::NEG_INFINITY;
    for (name, fit_value) in fit {
        let truth_value = truth
            .iter()
            .find(|(n, _)| n == name)
            .map_or(0.0, |(_, v)| *v);
        let gap = truth_value - fit_value;
        if gap > best_gap {
            best_gap = gap;
            best = (name.clone(), *fit_value, truth_value);
        }
    }
    best
}

/// `name fit/truth` pairs on one line.
fn paired_terms_line(fit: &[(String, f64)], truth: &[(String, f64)]) -> String {
    fit.iter()
        .map(|(name, fit_value)| {
            let truth_value = truth
                .iter()
                .find(|(n, _)| n == name)
                .map_or(f64::NAN, |(_, v)| *v);
            format!("{name} {fit_value:.1}/{truth_value:.1}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `name value` pairs on one line.
pub(super) fn terms_line(terms: &[(String, f64)]) -> String {
    terms
        .iter()
        .map(|(name, value)| format!("{name} {value:.1}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How many predictions have the truth inside their verified metamer spread (the CIEDE2000 from
/// the fit's color to the truth's is at most `metamer_spread`), out of how many.
fn truth_inside_spread(fit: &ColourFit, setup: &Setup) -> (usize, usize) {
    let (mut inside, mut total) = (0, 0);
    for e in face_up_errors(fit, &setup.truth) {
        if let Some(p) = fit.prediction(e.zone, e.size_mm, e.illuminant) {
            total += 1;
            if e.delta_e <= p.metamer_spread {
                inside += 1;
            }
        }
    }
    (inside, total)
}

/// How many predictions have the truth within the scaled metamer limit
/// ([`Judgement::metamer_limit`] of their verified spread), out of how many: the same count as
/// [`truth_inside_spread`] with the spread stretched to the chi-square level the truth sits at.
fn truth_inside_scaled_spread(fit: &ColourFit, setup: &Setup, j: &Judgement) -> (usize, usize) {
    let (mut inside, mut total) = (0, 0);
    for e in face_up_errors(fit, &setup.truth) {
        if let Some(p) = fit.prediction(e.zone, e.size_mm, e.illuminant) {
            total += 1;
            if e.delta_e <= j.metamer_limit(p.metamer_spread) {
                inside += 1;
            }
        }
    }
    (inside, total)
}
