//! The warnings of a finished fit that come from the records and the fitted models.

use crate::rough_plan::colour_fit::{
    forward::{ForwardRecords, status},
    solve::{
        lm::LmStop,
        output::{BIRGE_THRESHOLD, FitWarning, ModelFit, WarningKind},
        problem::Problem,
    },
};

pub(super) fn collect_warnings(
    records: &ForwardRecords,
    problem: &Problem<'_>,
    fits: &[ModelFit],
    stops: &[LmStop],
    warnings: &mut Vec<FitWarning>,
) {
    record_warnings(records, warnings);
    view_warnings(problem, fits, warnings);
    fit_warnings(fits, stops, warnings);
}

/// Pixels dropped by the tracer, paths lost at the depth limit and coarse record compression.
fn record_warnings(records: &ForwardRecords, warnings: &mut Vec<FitWarning>) {
    let total: usize = records
        .views
        .iter()
        .map(crate::rough_plan::colour_fit::forward::ViewRecords::pixel_count)
        .sum();
    let valid = records.valid_pixels();
    let skipped_by_tracer: usize = records
        .views
        .iter()
        .map(|v| {
            v.status
                .iter()
                .filter(|s| **s & (status::FLAGGED_LIGHT | status::INCLUSION) != 0)
                .count()
        })
        .sum();
    if total > 0 && skipped_by_tracer as f64 > 0.2 * (valid + skipped_by_tracer) as f64 {
        warnings.push(FitWarning {
            kind: WarningKind::PixelsDropped,
            message: format!(
                "{skipped_by_tracer} pixels were dropped (unseen backlight or inclusions), \
                 more than a fifth of the traced pixels"
            ),
        });
    }
    let depth = records.lost_depth_fraction();
    if depth > 0.05 {
        warnings.push(FitWarning {
            kind: WarningKind::DepthLoss,
            message: format!(
                "paths cut off at the depth limit carry {:.1} % of the weight",
                100.0 * depth
            ),
        });
    }
    if records.stats.max_cluster_range_mm > 0.5 {
        warnings.push(FitWarning {
            kind: WarningKind::CompressionCoarse,
            message: format!(
                "the record compression merged paths up to {:.2} mm apart; strongly absorbing \
                 stones lose accuracy (raise max_records)",
                records.stats.max_cluster_range_mm
            ),
        });
    }
}

/// Views without a usable pixel and large gains.
fn view_warnings(problem: &Problem<'_>, fits: &[ModelFit], warnings: &mut Vec<FitWarning>) {
    for (slot, view) in problem.views.iter().enumerate() {
        if view.used_pixels == 0 {
            warnings.push(FitWarning {
                kind: WarningKind::EmptyView,
                message: format!("view {} has no usable pixel", view.view + 1),
            });
        }
        for fit in fits {
            if let Some(g) = fit.log_gains.get(slot)
                && g.abs() > 0.3
            {
                warnings.push(FitWarning {
                    kind: WarningKind::LargeGain,
                    message: format!(
                        "the {} model needs a gain of {:.2} for view {}",
                        fit.kind.name(),
                        g.exp(),
                        view.view + 1
                    ),
                });
            }
        }
    }
}

/// Fits that did not converge, noise that was underestimated and parameters at a bound.
fn fit_warnings(fits: &[ModelFit], stops: &[LmStop], warnings: &mut Vec<FitWarning>) {
    for (fit, stop) in fits.iter().zip(stops) {
        if !fit.converged {
            // The last stage is the one that stopped; the sum over the stages is not a cap.
            let last = fit
                .iterations_per_stage
                .last()
                .copied()
                .unwrap_or(fit.iterations);
            let message = match stop {
                LmStop::NoDescent => format!(
                    "the {} model's last stage stopped after {last} iterations because no step \
                     lowered the objective although it is not at a stationary point ({} in all \
                     stages); the colors may not be the best fit",
                    fit.kind.name(),
                    fit.iterations
                ),
                LmStop::NonFinite => format!(
                    "the {} model's objective was not finite; the colors cannot be trusted",
                    fit.kind.name()
                ),
                LmStop::IterationCap | LmStop::Tolerance => format!(
                    "the {} model's last stage stopped at the iteration limit after {last} \
                     iterations without converging ({} in all stages); the colors may not be \
                     the best fit",
                    fit.kind.name(),
                    fit.iterations
                ),
            };
            warnings.push(FitWarning {
                kind: WarningKind::NotConverged,
                message,
            });
        }
        if fit.birge_ratio > BIRGE_THRESHOLD {
            warnings.push(FitWarning {
                kind: WarningKind::NoiseUnderestimated,
                message: format!(
                    "the photos scatter {:.1} times more (in variance) than the noise model \
                     expects; the uncertainties of the {} model were widened by that factor",
                    fit.birge_ratio,
                    fit.kind.name()
                ),
            });
        }
        if !fit.at_bound.is_empty() {
            warnings.push(FitWarning {
                kind: WarningKind::ParameterAtBound,
                message: format!(
                    "{} parameters of the {} model sit on a bound (for example {})",
                    fit.at_bound.len(),
                    fit.kind.name(),
                    fit.at_bound[0]
                ),
            });
        }
    }
}
