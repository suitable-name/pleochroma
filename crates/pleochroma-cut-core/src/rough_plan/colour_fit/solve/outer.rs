//! The outer loops and the full pipeline [`fit_colour`]: trace, optional skin roughness search,
//! optional alignment refinement, then the final fit ([`fit_records_with`]).
//!
//! # Skin roughness
//!
//! Golden-section search over `[min, max]` (default 0.05 to 0.6) with `evaluations` (5) traces.
//! Each evaluation traces the rig with the surface map `surfaces_for(roughness)` (the tracer's
//! own disk cache, when a cache directory is given, makes a repeated value free) and fits the
//! search model (the chromophore model when a host is set, else the smooth basis) from a warm
//! start of the previous evaluation, except the first, which runs the full multi-start. The
//! objective compared is the total fit objective plus the `ln sigma` of every residual, per
//! residual (see `comparable_objective`): every roughness has its own records, with its own
//! valid pixels and weights. The best of the evaluated values wins (not necessarily the last
//! bracket); only the best records and one working set are held.
//!
//! # Alignment
//!
//! Optional (off by default). Six rigid parameters (a rotation vector and a translation, added to
//! the given alignment), two Levenberg-Marquardt steps: each step traces the rig at the base
//! alignment and six forward-difference shifts (`rotation_step_rad`, `translation_step_mm`; the
//! tracer's seed is the same in every trace, so the Monte-Carlo noise is common and cancels in
//! the differences), builds the Jacobian of the whitened residual on the pixels valid in all
//! seven traces at the fitted model, solves `(J^T J + mu diag) d = -J^T r` for two values of
//! `mu`, re-traces at the candidate and accepts the first that lowers the summed squared
//! residual on the pixels valid in both traces. The model parameters of the Jacobian are held
//! fixed within a step; the final fit ([`fit_records_with`]) refits everything at the refined
//! alignment, starting the search model from the solution at hand (the roughness search's, or the
//! fit the refinement was made at).

use std::sync::atomic::AtomicBool;

use super::{
    AlignmentRefine, FitConfig, FitError, FitInputs, FitProgress, FitStage, RoughnessSearch,
    fitter::{FitStarts, fit_model, fit_records_with},
    linalg::solve_spd,
    models::{ChromophoreModel, FitModel, SmoothBasisModel},
    output::{AlignmentReport, ColourFit, ModelKind, RoughnessReport},
    problem::{Normal, Problem},
};
use pleochroma::cast::f64_to_f32;

use crate::rough_plan::{
    colour_fit::forward::{ForwardInput, ForwardRecords, SurfaceMap, trace_rig},
    locate::Rigid,
};

/// The model the outer loops fit: the chromophore model when a host is set.
fn search_model(config: &FitConfig, zones: usize) -> Result<Box<dyn FitModel>, FitError> {
    match &config.host_id {
        Some(host) => Ok(Box::new(ChromophoreModel::new(
            host,
            &config.treatments,
            zones,
        )?)),
        None => Ok(Box::new(SmoothBasisModel::new(zones))),
    }
}

/// The kind of [`search_model`]: the chromophore model when a host is set, else the smooth basis.
const fn search_kind(config: &FitConfig) -> ModelKind {
    if config.host_id.is_some() {
        ModelKind::Chromophore
    } else {
        ModelKind::SmoothBasis
    }
}

/// Traces the rig at `alignment`; `progress` gets the finished share of the trace.
fn trace(
    forward: &ForwardInput<'_>,
    surfaces: &SurfaceMap,
    alignment: Rigid,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ForwardRecords, FitError> {
    let mut input = *forward;
    input.surfaces = surfaces;
    input.alignment = alignment;
    trace_rig(&input, cancel, progress).map_err(FitError::from)
}

/// The objective two fits of different records are compared by: the total objective plus the
/// `ln sigma` of every residual (the normalisation of the likelihood), per residual. Records
/// that drop other pixels or carry other Monte-Carlo variances give other residual counts and
/// other weights, and the plain total would favor the trace with fewer or noisier pixels.
pub(super) fn comparable_objective(problem: &Problem<'_>, normal: &Normal) -> f64 {
    (normal.cost + problem.log_sigma_sum()) / normal.n_data.max(1) as f64
}

/// One evaluated roughness.
struct Point {
    cost: f64,
    x: Vec<f64>,
}

/// The best evaluation so far.
struct Best {
    roughness: f32,
    cost: f64,
    records: ForwardRecords,
    surfaces: SurfaceMap,
    x: Vec<f64>,
}

fn golden_roughness(
    inputs: &FitInputs<'_>,
    search: &RoughnessSearch,
    surfaces_for: &(dyn Fn(f32) -> SurfaceMap + Sync),
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(FitProgress),
) -> Result<(ForwardRecords, SurfaceMap, Vec<f64>, RoughnessReport), FitError> {
    let config = inputs.config;
    let alignment = inputs.forward.alignment;
    let total = search.evaluations.max(2);
    let mut evaluations: Vec<(f32, f64)> = Vec::new();
    let mut best: Option<Best> = None;
    let mut evaluate = |roughness: f64, warm: Option<Vec<f64>>| -> Result<Point, FitError> {
        progress(FitProgress {
            stage: FitStage::Roughness,
            fraction: evaluations.len() as f32 / total as f32,
        });
        let alpha = f64_to_f32(roughness);
        let surfaces = surfaces_for(alpha);
        let done = evaluations.len() as f32;
        let records = trace(
            &inputs.forward,
            &surfaces,
            alignment,
            cancel,
            &mut |share| {
                progress(FitProgress {
                    stage: FitStage::Roughness,
                    fraction: {
                        let half = 0.5 * share;
                        (done + half) / total as f32
                    },
                });
            },
        )?;
        let model = search_model(config, records.n_zones)?;
        let (cost, x) = {
            let problem = Problem::new(&records, inputs.observed, config)?;
            let fitted = fit_model(&problem, &*model, config, cancel, warm.as_deref())?;
            (comparable_objective(&problem, &fitted.normal), fitted.x)
        };
        evaluations.push((alpha, cost));
        if best.as_ref().is_none_or(|b| cost < b.cost) {
            best = Some(Best {
                roughness: alpha,
                cost,
                records,
                surfaces,
                x: x.clone(),
            });
        }
        Ok(Point { cost, x })
    };

    let phi = 0.618_033_988_749_894_9_f64;
    let (mut a, mut b) = (f64::from(search.min), f64::from(search.max));
    let first_span = phi * (b - a);
    let mut c = b - first_span;
    let mut d = a + first_span;
    let mut fc = evaluate(c, None)?;
    let mut fd = evaluate(d, Some(fc.x.clone()))?;
    for _ in 2..total {
        if fc.cost < fd.cost {
            b = d;
            d = c;
            fd = fc;
            let span = phi * (b - a);
            c = b - span;
            fc = evaluate(c, Some(fd.x.clone()))?;
        } else {
            a = c;
            c = d;
            fc = fd;
            let span = phi * (b - a);
            d = a + span;
            fd = evaluate(d, Some(fc.x.clone()))?;
        }
    }
    let Some(best) = best else {
        return Err(FitError::Numerical(
            "the roughness search evaluated nothing",
        ));
    };
    Ok((
        best.records,
        best.surfaces,
        best.x,
        RoughnessReport {
            roughness: best.roughness,
            evaluations,
        },
    ))
}

/// The alignment shifted by `amount` in rigid parameter `k` (0 to 2 rotation vector, 3 to 5
/// translation).
fn displaced(alignment: Rigid, k: usize, amount: f64) -> Rigid {
    let mut out = alignment;
    if k < 3 {
        out.rotation[k] += amount;
    } else {
        out.translation[k - 3] += amount;
    }
    out
}

struct AlignmentOutcome {
    records: ForwardRecords,
    report: AlignmentReport,
}

/// The whitened residuals of every view and pixel (`None` where a pixel is not valid).
type Whitened = Vec<Vec<Option<[f64; 3]>>>;

/// What the alignment refinement works on: the inputs, the surfaces, and the model at its
/// parameters `x`.
struct RefineTarget<'a> {
    inputs: &'a FitInputs<'a>,
    refine: &'a AlignmentRefine,
    surfaces: &'a SurfaceMap,
    model: &'a dyn FitModel,
    x: &'a [f64],
    cancel: &'a AtomicBool,
}

impl RefineTarget<'_> {
    /// The whitened residuals of `records` at the model.
    fn whitened(&self, records: &ForwardRecords) -> Result<Whitened, FitError> {
        let problem = Problem::new(records, self.inputs.observed, self.inputs.config)?;
        problem.whitened_all(self.model, self.x, self.cancel)
    }

    /// The rig traced at `rigid`.
    fn traced(&self, rigid: Rigid) -> Result<ForwardRecords, FitError> {
        trace(
            &self.inputs.forward,
            self.surfaces,
            rigid,
            self.cancel,
            &mut |_| {},
        )
    }
}

/// The residual of a pixel, zero where it is not valid.
fn pixel_value(map: &[Vec<Option<[f64; 3]>>], slot: usize, pixel: usize) -> [f64; 3] {
    map[slot][pixel].unwrap_or([0.0; 3])
}

/// The pixels (view slot, index) that are valid in the base trace and in every shifted one.
fn common_pixels(base: &Whitened, shifted: &[Whitened]) -> Vec<(usize, usize)> {
    let mut common = Vec::new();
    for (slot, view) in base.iter().enumerate() {
        for (pixel, residual) in view.iter().enumerate() {
            if residual.is_some() && shifted.iter().all(|map| map[slot][pixel].is_some()) {
                common.push((slot, pixel));
            }
        }
    }
    common
}

/// `J^T J` (row-major 6 x 6) and `J^T r` of the forward differences `shifted` against `base` on
/// the `common` pixels.
fn normal_system(
    base: &Whitened,
    shifted: &[Whitened],
    common: &[(usize, usize)],
    steps: &[f64; 6],
) -> ([f64; 36], [f64; 6]) {
    let mut jtj = [0.0_f64; 36];
    let mut jtr = [0.0_f64; 6];
    for &(slot, pixel) in common {
        let base_residual = pixel_value(base, slot, pixel);
        for (channel, &r0) in base_residual.iter().enumerate() {
            let mut column = [0.0_f64; 6];
            for (k, entry) in column.iter_mut().enumerate() {
                *entry = (pixel_value(&shifted[k], slot, pixel)[channel] - r0) / steps[k];
            }
            for i in 0..6 {
                let residual_term = column[i] * r0;
                jtr[i] += residual_term;
                for j in 0..6 {
                    let normal_term = column[i] * column[j];
                    jtj[i * 6 + j] += normal_term;
                }
            }
        }
    }
    (jtj, jtr)
}

/// The summed squared residual of the `common` pixels in `base` and in `after` (pixels that
/// `after` lost are skipped).
fn squared_sums(base: &Whitened, after: &Whitened, common: &[(usize, usize)]) -> (f64, f64) {
    let (mut old, mut new) = (0.0, 0.0);
    for &(slot, pixel) in common {
        if after[slot][pixel].is_none() {
            continue;
        }
        let before_residual = pixel_value(base, slot, pixel);
        let after_residual = pixel_value(after, slot, pixel);
        for (before_value, after_value) in before_residual.iter().zip(&after_residual) {
            let old_square = before_value * before_value;
            old += old_square;
            let new_square = after_value * after_value;
            new += new_square;
        }
    }
    (old, new)
}

fn refine_alignment(
    target: &RefineTarget<'_>,
    mut records: ForwardRecords,
    progress: &mut dyn FnMut(FitProgress),
) -> Result<AlignmentOutcome, FitError> {
    let refine = target.refine;
    let initial = target.inputs.forward.alignment;
    let mut alignment = initial;
    let steps = [
        refine.rotation_step_rad,
        refine.rotation_step_rad,
        refine.rotation_step_rad,
        refine.translation_step_mm,
        refine.translation_step_mm,
        refine.translation_step_mm,
    ];
    let (mut chi_before, mut chi_after, mut accepted_steps) = (None, 0.0, 0);
    for step in 0..refine.steps {
        progress(FitProgress {
            stage: FitStage::Alignment,
            fraction: step as f32 / refine.steps.max(1) as f32,
        });
        let base = target.whitened(&records)?;
        let mut shifted = Vec::with_capacity(6);
        for (k, &amount) in steps.iter().enumerate() {
            let moved = target.traced(displaced(alignment, k, amount))?;
            shifted.push(target.whitened(&moved)?);
            // The base trace and the candidates take the rest of the step: 8 traces in all.
            progress(FitProgress {
                stage: FitStage::Alignment,
                fraction: (step as f32 + (k + 1) as f32 / 8.0) / refine.steps.max(1) as f32,
            });
        }
        let common = common_pixels(&base, &shifted);
        if common.is_empty() {
            break;
        }
        let (jtj, jtr) = normal_system(&base, &shifted, &common, &steps);
        let mut accepted = false;
        for mu in [1e-2, 1.0] {
            let mut damped = jtj;
            for i in 0..6 {
                let damping = mu * jtj[i * 6 + i].max(1e-12);
                damped[i * 6 + i] += damping + 1e-12;
            }
            let rhs: Vec<f64> = jtr.iter().map(|v| -v).collect();
            let Some(delta) = solve_spd(&damped, 6, &rhs) else {
                continue;
            };
            let mut candidate = alignment;
            for (k, &shift) in delta.iter().enumerate() {
                candidate = displaced(candidate, k, shift);
            }
            let moved = target.traced(candidate)?;
            let after = target.whitened(&moved)?;
            let (old, new) = squared_sums(&base, &after, &common);
            if chi_before.is_none() {
                chi_before = Some(old);
            }
            if new < old {
                alignment = candidate;
                records = moved;
                chi_after = new;
                accepted_steps += 1;
                accepted = true;
                break;
            }
        }
        if !accepted {
            break;
        }
    }
    let before = chi_before.unwrap_or(0.0);
    Ok(AlignmentOutcome {
        records,
        report: AlignmentReport {
            initial,
            refined: alignment,
            chi2_before: before,
            chi2_after: if accepted_steps > 0 {
                chi_after
            } else {
                before
            },
            steps: accepted_steps,
        },
    })
}

/// The full pipeline: traces the rig (searching the skin roughness when configured), refines the
/// alignment when configured, and fits.
///
/// The final fit starts from the solution of the search model that the pipeline already holds:
/// the roughness search's best fit, or, without a search but with an alignment refinement, the
/// fit that refinement needed. That start is used for the model of the same kind only (the
/// chromophore model when a host is set, else the smooth basis); the other model is fitted from
/// the seeds. A warm fit that did not converge is checked against a cold fit and the better is
/// kept (see [`fit_records_with`]). Without a search and without a refinement the final fit is
/// cold, as before.
///
/// # Errors
///
/// [`FitError`] for unusable input, [`FitError::Cancelled`] when `cancel` is raised, and the
/// tracer's errors.
pub fn fit_colour(
    inputs: &FitInputs<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(FitProgress),
) -> Result<ColourFit, FitError> {
    let config = inputs.config;
    config.validate()?;
    let mut surfaces = inputs.forward.surfaces.clone();
    let alignment = inputs.forward.alignment;

    let (mut records, mut warm, roughness) =
        match (&config.roughness, inputs.surfaces_for_roughness) {
            (Some(search), Some(surfaces_for)) => {
                let (records, chosen, x, report) =
                    golden_roughness(inputs, search, surfaces_for, cancel, progress)?;
                surfaces = chosen;
                (records, Some(x), Some(report))
            }
            (Some(_), None) => {
                return Err(FitError::BadConfig(
                    "a roughness search needs surfaces_for_roughness",
                ));
            }
            (None, _) => {
                progress(FitProgress {
                    stage: FitStage::Tracing,
                    fraction: 0.0,
                });
                let records = trace(
                    &inputs.forward,
                    &surfaces,
                    alignment,
                    cancel,
                    &mut |share| {
                        progress(FitProgress {
                            stage: FitStage::Tracing,
                            fraction: share,
                        });
                    },
                )?;
                (records, None, None)
            }
        };

    // The solution the final fit starts from: the roughness search's, or the fit the alignment
    // refinement needed anyway. Without either the final fit is cold.
    let (alignment_report, starts) = if let Some(refine) = &config.alignment {
        let model = search_model(config, records.n_zones)?;
        let x0 = if let Some(x) = warm.take() {
            x
        } else {
            let problem = Problem::new(&records, inputs.observed, config)?;
            fit_model(&problem, &*model, config, cancel, None)?.x
        };
        let target = RefineTarget {
            inputs,
            refine,
            surfaces: &surfaces,
            model: &*model,
            x: &x0,
            cancel,
        };
        let outcome = refine_alignment(&target, records, progress)?;
        records = outcome.records;
        let starts = FitStarts {
            entries: vec![(model.kind(), x0)],
            trusted: false,
        };
        (Some(outcome.report), Some(starts))
    } else {
        let starts = warm.map(|x| FitStarts {
            entries: vec![(search_kind(config), x)],
            trusted: false,
        });
        (None, starts)
    };

    // Test builds can start the final fit cold, as it was before the warm start.
    #[cfg(test)]
    let starts = if super::seam::cold_final_fit() {
        None
    } else {
        starts
    };
    #[cfg(test)]
    let stage_started = std::time::Instant::now();
    let (mut fit, _) = fit_records_with(
        &records,
        inputs.observed,
        config,
        cancel,
        progress,
        true,
        starts.as_ref(),
    )?;
    #[cfg(test)]
    super::seam::add_stage_time(stage_started.elapsed());
    fit.roughness = roughness;
    fit.alignment = alignment_report;
    Ok(fit)
}
