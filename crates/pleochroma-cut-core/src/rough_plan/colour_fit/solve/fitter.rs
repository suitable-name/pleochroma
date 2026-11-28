//! Fitting a model to the records.
//!
//! Deterministic multi-start, the reweighted L1 rounds of the chromophore model, the posterior
//! covariance, and [`fit_records`], which fits every available model, compares them and
//! validates the chosen one.
//!
//! # Multi-start and stages
//!
//! `config.seeds` (8) deterministic starts run Levenberg-Marquardt for `stage1_iterations` (12)
//! each with ALL gains held at 1, in parallel when `config.threads` allows (every start is
//! independent, so the result does not depend on the thread count). The best `finalists` (2) by
//! objective, ties by seed order, continue through three stages ([`run_staged`]): the
//! absorption with the gains at 1, then the per-view deviations, then the common mode. Two
//! structured starts from the best finalist (the flat component removed, one band at the most
//! absorbed channel) are staged too, and the lowest total objective wins. A warm start is one
//! plain run with every parameter free.
//!
//! # Warm starts of [`fit_records_with`]
//!
//! A caller that holds the solution of an earlier fit of nearly the same records (the roughness
//! search of `fit_colour`, the base geometry of the zone refinement) hands it in as
//! [`FitStarts`]: one solution vector per model kind. A start is used only for the model of its
//! own kind and only when its length is `model.n_params() + view_count`; any other start is
//! ignored and the model is fitted cold. A model without a start is fitted cold as before.
//!
//! The safety rule: a warm fit is taken as it is when it converged. When it did not (or failed),
//! the model is fitted cold as well and the fit with the lower objective (`normal.cost`, a
//! non-finite one after every finite one) is kept; on equal objectives the cold one. A start
//! that helps nothing therefore costs time but never gives a worse result. The progress reports
//! stay non-decreasing: the warm attempt reports nothing until it is accepted. `FitStarts::trusted`
//! switches the rule off (the warm fit is taken as it is), for the zone refinement.

use std::sync::atomic::AtomicBool;

use pleochroma::optics::absorption::BODY_COLOR_BASIS_NM;

use super::{
    FitConfig, FitError, FitProgress, FitStage, ObservedView,
    diagnostics::{SUGGEST_MORAN, SUGGEST_RMS, lovo, structure},
    extremes::{ExtremeInput, constrained_extremes},
    lm::{LmOutcome, LmSettings, LmStop, bounds, run_lm},
    models::{ChromophoreModel, FitModel, PriorContext, SmoothBasisModel},
    output::{ColourFit, FIT_VERSION, FitWarning, ModelFit, ModelKind, WarningKind},
    par::{collect_ok, inner_threads, par_map_progress},
    predict::{candidate_point, metamer_steps, predictions},
    problem::{Normal, Problem},
    select::{Candidate, compare},
};
use crate::rough_plan::colour_fit::forward::ForwardRecords;

mod posterior;
mod warnings;

use posterior::{EXPORT_DELTA_E_NOTICE, Posterior, export_misfit, posterior};
use warnings::collect_warnings;

/// A converged fit of one model.
pub(super) struct Fitted {
    pub x: Vec<f64>,
    pub normal: Normal,
    pub iterations: usize,
    /// The iterations of each stage on its own: the multi-start's first stage (absent when a
    /// structured start won), the staged runs of the winner and one entry per reweighted L1
    /// round (one entry for a warm start).
    pub iterations_per_stage: Vec<usize>,
    pub converged: bool,
    /// Why the last run stopped.
    pub stop: LmStop,
    pub seed_costs: Vec<f64>,
    pub l1: Vec<f64>,
}

/// The solutions of the fitted models: the start of a later fit of nearly the same records.
///
/// [`fit_records_with`] gives one entry per fitted model back (in model order) and takes them as
/// the warm start of the next fit; see the module docs for when a start is used.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FitStarts {
    /// The model kind and its solution vector (the model's parameters, then one log-gain per
    /// view).
    pub entries: Vec<(ModelKind, Vec<f64>)>,
    /// Take a warm fit as it is, converged or not (default `false`: the safety rule of the module
    /// docs applies). For a caller that compares fits of neighboring geometries and cannot afford
    /// a cold fit per evaluation (the zone refinement).
    pub trusted: bool,
}

impl FitStarts {
    /// The solution stored for `kind`, if any.
    #[must_use]
    pub fn get(&self, kind: ModelKind) -> Option<&[f64]> {
        self.entries
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, x)| x.as_slice())
    }
}

/// The key a start is ranked by: its objective, with a non-finite one after every finite one.
/// `total_cmp` would order a NaN by its sign bit.
const fn rank_key(cost: f64) -> f64 {
    if cost.is_finite() {
        cost
    } else {
        f64::INFINITY
    }
}

/// Runs three stages from `x0` (its gains are reset to 1):
///
/// 1. the absorption with ALL gains held at 1 (`stage_one_budget` iterations);
/// 2. the per-view deviations freed, the common mode pinned;
/// 3. the common mode freed too (skipped when `config.fix_common_gain` already pins it).
///
/// Each stage starts from the previous result and gets `config.max_iterations` (the first one
/// `stage_one_budget`). The returned outcome is the last stage's, with the iterations summed;
/// `stages` holds the iterations of every stage on its own (so that a stage that hit its cap is
/// not hidden in the sum).
struct Staged {
    out: LmOutcome,
    stages: Vec<usize>,
}

/// The first-stage iteration budget of [`run_staged`] and the threads of its pixel passes.
#[derive(Clone, Copy)]
struct StageLimits {
    /// Iterations of stage 1.
    stage_one_budget: usize,
    /// Threads per normal-equation pixel pass (`par::inner_threads` of the running phase).
    inner_threads: usize,
}

fn run_staged(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    x0: &[f64],
    ctx: &PriorContext<'_>,
    config: &FitConfig,
    cancel: &AtomicBool,
    limits: StageLimits,
) -> Result<Staged, FitError> {
    let np = model.n_params();
    let active = vec![true; problem.view_count()];
    let StageLimits {
        stage_one_budget,
        inner_threads,
    } = limits;
    let settings = |max_iterations: usize, freeze_gains: bool, pin_common_gain: bool| LmSettings {
        max_iterations,
        rel_tol: config.rel_cost_tol,
        freeze_gains,
        pin_common_gain,
        inner_threads,
    };
    let mut start = x0.to_vec();
    for gain in &mut start[np..] {
        *gain = 0.0;
    }
    let mut out = run_lm(
        problem,
        model,
        &start,
        &active,
        ctx,
        &settings(stage_one_budget.max(1), true, false),
        cancel,
    )?;
    let mut stages = vec![out.iterations];
    out = run_lm(
        problem,
        model,
        &out.x,
        &active,
        ctx,
        &settings(config.max_iterations, false, true),
        cancel,
    )?;
    stages.push(out.iterations);
    if !config.fix_common_gain {
        out = run_lm(
            problem,
            model,
            &out.x,
            &active,
            ctx,
            &settings(config.max_iterations, false, false),
            cancel,
        )?;
        stages.push(out.iterations);
    }
    out.iterations = stages.iter().sum();
    Ok(Staged { out, stages })
}

/// The deterministic multi-start of a cold fit:
///
/// * `config.seeds` starts run the first stage (gains held at 1, `stage1_iterations`), in
///   parallel; the best `finalists` by objective (ties by seed order) go through the three
///   stages of [`run_staged`];
/// * two structured starts from the best finalist (`FitModel::structured_starts`: the flat
///   component of the absorption removed, one band at the most absorbed channel) go through the
///   same stages from gains of 1;
/// * the lowest TOTAL objective (data plus priors) wins, ties by start order.
///
/// Returns the winner, the seeds' objectives after the first stage (in seed order) and the
/// iterations of each of the winner's stages. `progress` gets the finished share in `0.0..=1.0`
/// (first stage 30 %, the finalists 40 %, the structured starts 30 %).
fn multi_start(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    config: &FitConfig,
    cancel: &AtomicBool,
    ctx: &PriorContext<'_>,
    progress: &mut dyn FnMut(f32),
) -> Result<(LmOutcome, Vec<f64>, Vec<usize>), FitError> {
    let share = |from: f32, to: f32, finished: usize, count: usize| -> f32 {
        from + (to - from) * (finished as f32 / count.max(1) as f32)
    };
    let nv = problem.view_count();
    let np = model.n_params();
    let active = vec![true; nv];
    let starts: Vec<Vec<f64>> = (0..config.seeds.max(1))
        .map(|s| {
            let mut x = model.seed(s);
            x.extend(std::iter::repeat_n(0.0, nv));
            x
        })
        .collect();
    let first_stage = LmSettings {
        max_iterations: config.stage1_iterations.min(config.max_iterations),
        rel_tol: config.rel_cost_tol,
        freeze_gains: true,
        pin_common_gain: false,
        inner_threads: inner_threads(config.threads, starts.len()),
    };
    let stage_one = {
        let work = |i: usize| -> Result<LmOutcome, FitError> {
            let copy = model.duplicate();
            run_lm(
                problem,
                &*copy,
                &starts[i],
                &active,
                ctx,
                &first_stage,
                cancel,
            )
        };
        let count = starts.len();
        collect_ok(par_map_progress(
            count,
            config.threads,
            cancel,
            &work,
            &mut |finished| progress(share(0.0, 0.3, finished, count)),
        ))?
    };
    let seed_costs: Vec<f64> = stage_one.iter().map(|o| o.normal.cost).collect();

    let mut order: Vec<usize> = (0..stage_one.len()).collect();
    order.sort_by(|&a, &b| {
        rank_key(seed_costs[a])
            .total_cmp(&rank_key(seed_costs[b]))
            .then(a.cmp(&b))
    });
    let finalists: Vec<usize> = order.into_iter().take(config.finalists.max(1)).collect();

    let staged = {
        let finalist_inner = inner_threads(config.threads, finalists.len());
        let work = |i: usize| -> Result<Staged, FitError> {
            let copy = model.duplicate();
            let start = &stage_one[finalists[i]];
            let done = start.iterations;
            let budget = config.max_iterations.saturating_sub(done).max(1);
            let limits = StageLimits {
                stage_one_budget: budget,
                inner_threads: finalist_inner,
            };
            let mut staged = run_staged(problem, &*copy, &start.x, ctx, config, cancel, limits)?;
            staged.out.iterations += done;
            // The multi-start's own first stage comes first.
            staged.stages.insert(0, done);
            Ok(staged)
        };
        let count = finalists.len();
        collect_ok(par_map_progress(
            count,
            config.threads,
            cancel,
            &work,
            &mut |finished| progress(share(0.3, 0.7, finished, count)),
        ))?
    };

    // Structured starts from the best finalist.
    let leader = staged
        .iter()
        .enumerate()
        .min_by(|(ia, a), (ib, b)| {
            rank_key(a.out.normal.cost)
                .total_cmp(&rank_key(b.out.normal.cost))
                .then(ia.cmp(ib))
        })
        .map(|(i, _)| i)
        .ok_or(FitError::Numerical("no start produced a fit"))?;
    let extra_starts: Vec<Vec<f64>> = model
        .structured_starts(&staged[leader].out.x[..np])
        .into_iter()
        .map(|mut x| {
            x.extend(std::iter::repeat_n(0.0, nv));
            x
        })
        .collect();
    let extras = {
        let limits = StageLimits {
            stage_one_budget: config.max_iterations,
            inner_threads: inner_threads(config.threads, extra_starts.len()),
        };
        let work = |i: usize| -> Result<Staged, FitError> {
            let copy = model.duplicate();
            run_staged(
                problem,
                &*copy,
                &extra_starts[i],
                ctx,
                config,
                cancel,
                limits,
            )
        };
        let count = extra_starts.len();
        collect_ok(par_map_progress(
            count,
            config.threads,
            cancel,
            &work,
            &mut |finished| progress(share(0.7, 1.0, finished, count)),
        ))?
    };

    let best = staged
        .into_iter()
        .chain(extras)
        .enumerate()
        .min_by(|(ia, a), (ib, b)| {
            rank_key(a.out.normal.cost)
                .total_cmp(&rank_key(b.out.normal.cost))
                .then(ia.cmp(ib))
        })
        .map(|(_, s)| s)
        .ok_or(FitError::Numerical("no start produced a fit"))?;
    if !best.out.normal.cost.is_finite() {
        return Err(FitError::Numerical(
            "every start ended with a non-finite objective",
        ));
    }
    progress(1.0);
    Ok((best.out, seed_costs, best.stages))
}

/// Fits `model`: the staged multi-start of [`multi_start`] (or one warm start with every
/// parameter free), then the reweighted L1 rounds when the model has an L1 prior.
pub(super) fn fit_model(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    config: &FitConfig,
    cancel: &AtomicBool,
    warm: Option<&[f64]>,
) -> Result<Fitted, FitError> {
    fit_model_reporting(problem, model, config, cancel, warm, &mut |_| {})
}

/// [`fit_model`] with a progress hook: `progress` gets the finished share of the fit in
/// `0.0..=1.0`, non-decreasing (the multi-start reports as its starts finish).
pub(super) fn fit_model_reporting(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    config: &FitConfig,
    cancel: &AtomicBool,
    warm: Option<&[f64]>,
    progress: &mut dyn FnMut(f32),
) -> Result<Fitted, FitError> {
    let nv = problem.view_count();
    let np = model.n_params();
    let active = vec![true; nv];
    let ones = vec![1.0; np];
    let ctx = PriorContext {
        config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: true,
    };
    // One run at a time here (warm start, L1 rounds): the pixel pass may use the whole width.
    let full = LmSettings::new(config.max_iterations, config.rel_cost_tol)
        .with_inner_threads(inner_threads(config.threads, 1));

    let (mut best, seed_costs, mut stages) = match warm {
        Some(x) => {
            let outcome = run_lm(problem, model, x, &active, &ctx, &full, cancel)?;
            let cost = outcome.normal.cost;
            progress(1.0);
            let stages = vec![outcome.iterations];
            (outcome, vec![cost], stages)
        }
        None => multi_start(problem, model, config, cancel, &ctx, progress)?,
    };

    let mut l1 = vec![1.0; np];
    if model.kind() == ModelKind::Chromophore && config.l1_weight > 0.0 {
        for _ in 0..config.l1_rounds {
            let weights = model.l1_weights(&best.x[..np]);
            let round_ctx = PriorContext {
                config,
                l1_weights: &weights,
                pin_common_gain: false,
                model_priors: true,
            };
            best = run_lm(problem, model, &best.x, &active, &round_ctx, &full, cancel)?;
            stages.push(best.iterations);
            l1 = weights;
        }
    }
    Ok(Fitted {
        x: best.x,
        normal: best.normal,
        iterations: stages.iter().sum(),
        iterations_per_stage: stages,
        converged: best.converged,
        stop: best.stop,
        seed_costs,
        l1,
    })
}

/// Fits `model` from the solution `start` when there is one that fits it, else cold.
///
/// A start is used when its length is `model.n_params() + problem.view_count()`; any other start
/// is ignored. A warm fit that converged (or any warm fit when `trusted`) is taken as it is.
/// Otherwise (it did not converge, or it failed for another reason than cancellation) the model
/// is fitted cold as well and the fit with the lower objective is kept, the cold one on equal
/// objectives. `progress` gets nothing from the warm attempt until it is accepted, so the
/// reports stay non-decreasing.
fn fit_from_start(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    config: &FitConfig,
    cancel: &AtomicBool,
    start: Option<&[f64]>,
    trusted: bool,
    progress: &mut dyn FnMut(f32),
) -> Result<Fitted, FitError> {
    let usable = start.filter(|x| x.len() == model.n_params() + problem.view_count());
    let Some(x) = usable else {
        return fit_model_reporting(problem, model, config, cancel, None, progress);
    };
    let warm = match fit_model_reporting(problem, model, config, cancel, Some(x), &mut |_| {}) {
        Ok(fitted) => Some(fitted),
        Err(FitError::Cancelled) => return Err(FitError::Cancelled),
        Err(_) => None,
    };
    if let Some(fitted) = warm {
        if fitted.converged || trusted {
            progress(1.0);
            return Ok(fitted);
        }
        #[cfg(test)]
        super::seam::count_fallback();
        let cold = fit_model_reporting(problem, model, config, cancel, None, progress)?;
        return Ok(
            if rank_key(fitted.normal.cost) < rank_key(cold.normal.cost) {
                fitted
            } else {
                cold
            },
        );
    }
    #[cfg(test)]
    super::seam::count_fallback();
    fit_model_reporting(problem, model, config, cancel, None, progress)
}

/// The report of one fitted model (the information criterion is filled in by the caller after
/// the comparison), and the warnings that belong to it.
///
/// * The metamer spread comes from the constrained extremisation of `extremes` with `Delta` the
///   Birge ratio when it exceeds [`BIRGE_THRESHOLD`](super::output::BIRGE_THRESHOLD), else 1. It is the long part of this
///   function and runs only when `spread_progress` is given; without it the spread fields of the
///   predictions are 0 (not computed), and every other figure is the same.
/// * The exported tensors may differ from the fitted spectrum (the smooth basis is refitted onto
///   seven bands); a face-up colour change of [`EXPORT_DELTA_E_NOTICE`] or more is a
///   [`WarningKind::ExportRefit`] warning.
///
/// `spread_progress` gets the finished share of the constrained search in `0.0..=1.0`.
///
/// # Errors
///
/// [`FitError::Cancelled`] and the forward evaluator's errors (the constrained search evaluates
/// the data term).
fn build_model_fit(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    fitted: &Fitted,
    posterior: &Posterior,
    config: &FitConfig,
    cancel: &AtomicBool,
    spread_progress: Option<&mut dyn FnMut(f32)>,
) -> Result<(ModelFit, Vec<FitWarning>), FitError> {
    let np = model.n_params();
    let nv = problem.view_count();
    let n = np + nv;
    let names = model.param_names();
    let (lo, hi) = bounds(model, nv);
    let at_bound: Vec<String> = (0..np)
        // Only the upper bound is a finding: the lower one is "absent" for a chromophore and
        // "no absorption in this band" for the basis.
        .filter(|&i| fitted.x[i] >= hi[i] - 1e-9)
        .map(|i| names[i].clone())
        .collect();
    let (verified, unverified) = if let Some(progress) = spread_progress {
        // The metric of the unverified (ellipsoid) figure: the data alone plus the gain prior
        // (calibration knowledge), without the model's smoothness and magnitude priors.
        let gain_h = problem.gain_prior_hessian(np);
        let metric: Vec<f64> = posterior
            .data_h
            .iter()
            .zip(&gain_h)
            .map(|(d, g)| d + g)
            .collect();
        let steps = metamer_steps(&metric, n, np, posterior.threshold);
        let unverified: Vec<Vec<f64>> = steps
            .iter()
            .map(|step| candidate_point(&fitted.x, step, 1.0, &lo, &hi))
            .collect();
        let verified = constrained_extremes(
            &ExtremeInput {
                problem,
                model,
                fit: &fitted.x,
                delta: posterior.threshold,
                // The semi-axes of the data ellipsoid point along the weakest data directions,
                // which is where the metamers are.
                extra_starts: &unverified,
                config,
                cancel,
            },
            progress,
        )?;
        (verified, unverified)
    } else {
        (Vec::new(), Vec::new())
    };
    let zone_tensors = model.tensors(&fitted.x[..np]);
    let mut warnings = posterior.warnings.clone();
    // What the model's resolver did not apply as given, once, at the fitted parameters.
    for note in model.resolver_notes(&fitted.x[..np]) {
        warnings.push(FitWarning {
            kind: WarningKind::ResolverNote,
            message: format!("the {} model: {note}", model.kind().name()),
        });
    }
    let (alpha_error, delta_e) = export_misfit(model, &fitted.x[..np], &zone_tensors, config);
    if delta_e >= EXPORT_DELTA_E_NOTICE {
        warnings.push(FitWarning {
            kind: WarningKind::ExportRefit,
            message: format!(
                "the {} model's spectrum was refitted onto the {}-band renderer basis: the \
                 refit changes a face-up color by up to {delta_e:.2} CIEDE2000 (absorption by up \
                 to {alpha_error:.4} per mm)",
                model.kind().name(),
                BODY_COLOR_BASIS_NM.len(),
            ),
        });
    }
    let fit = ModelFit {
        kind: model.kind(),
        host_id: model.host().map(str::to_owned),
        param_names: names,
        params: fitted.x[..np].to_vec(),
        view_ids: problem.views.iter().map(|v| v.view).collect(),
        log_gains: fitted.x[np..].to_vec(),
        zone_tensors,
        cost: fitted.normal.cost,
        data_cost: fitted.normal.data_cost,
        prior_terms: fitted.normal.prior.named(),
        birge_ratio: posterior.birge_ratio,
        chi2: fitted.normal.chi2,
        n_data: fitted.normal.n_data,
        effective_params: posterior.effective_params,
        aic: 0.0,
        iterations: fitted.iterations,
        iterations_per_stage: fitted.iterations_per_stage.clone(),
        converged: fitted.converged,
        seed_costs: fitted.seed_costs.clone(),
        at_bound,
        predictions: predictions(
            model,
            &fitted.x[..np],
            &posterior.covariance,
            n,
            config,
            &verified,
            &unverified,
        ),
        covariance: posterior.covariance.clone(),
    };
    Ok((fit, warnings))
}

/// Fits every available model to the records and the observations, compares them, and validates
/// the chosen one (cross-validation, residual maps, zoning suggestion).
///
/// The metamer spread of the predictions is searched for the chosen model only; the other models
/// of [`ColourFit::fits`] report 0 there.
///
/// This does not trace: use [`fit_colour`](super::fit_colour) for the full pipeline with the
/// roughness search and the alignment refinement.
///
/// # Errors
///
/// [`FitError`] for unusable input, [`FitError::Cancelled`] when `cancel` is raised.
pub fn fit_records(
    records: &ForwardRecords,
    observed: &[ObservedView],
    config: &FitConfig,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(FitProgress),
) -> Result<ColourFit, FitError> {
    fit_records_with(records, observed, config, cancel, progress, true, None).map(|(fit, _)| fit)
}

/// [`fit_records`] without the metamer search.
///
/// The spread of every prediction is 0 (not
/// computed) and everything else is the same. The search is the long part of a fit; a caller
/// that reads only the residuals or the chosen colors' uncertainty radii does not need it.
///
/// # Errors
///
/// As [`fit_records`].
pub fn fit_records_without_spread(
    records: &ForwardRecords,
    observed: &[ObservedView],
    config: &FitConfig,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(FitProgress),
) -> Result<ColourFit, FitError> {
    fit_records_with(records, observed, config, cancel, progress, false, None).map(|(fit, _)| fit)
}

/// The fit of [`fit_records`] (`with_spread`) or [`fit_records_without_spread`] (without), with
/// an optional warm start per model, and the solution of every fitted model given back.
///
/// `starts` is the earlier solutions of nearly the same records: a model takes the start of its
/// own kind when its length is `n_params() + view_count`, otherwise it is fitted cold; a warm fit
/// that did not converge is checked against a cold fit and the better is kept (module docs). With
/// `None` the result is the one `fit_records` / `fit_records_without_spread` give. The returned
/// [`FitStarts`] holds the solution of every model of the fit, in model order.
///
/// # Errors
///
/// As [`fit_records`].
pub fn fit_records_with(
    records: &ForwardRecords,
    observed: &[ObservedView],
    config: &FitConfig,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(FitProgress),
    with_spread: bool,
    starts: Option<&FitStarts>,
) -> Result<(ColourFit, FitStarts), FitError> {
    config.validate()?;
    let problem = Problem::new(records, observed, config)?;
    if problem.used_pixels() == 0 {
        return Err(FitError::NoData);
    }
    let zones = records.n_zones;
    let mut models: Vec<Box<dyn FitModel>> = Vec::new();
    if let Some(host) = &config.host_id {
        models.push(Box::new(ChromophoreModel::new(
            host,
            &config.treatments,
            zones,
        )?));
    }
    models.push(Box::new(SmoothBasisModel::new(zones)));

    // The models take the first part of the fitting stage; the metamer search of the chosen
    // model, when it runs, the second half.
    let model_share = if with_spread { 0.5_f32 } else { 1.0 };
    let mut fitted_all: Vec<Fitted> = Vec::new();
    let mut posteriors: Vec<Posterior> = Vec::new();
    for (i, model) in models.iter().enumerate() {
        let count = models.len() as f32;
        let mut report = |within: f32| {
            progress(FitProgress {
                stage: FitStage::Fitting,
                fraction: model_share * (i as f32 + within.clamp(0.0, 1.0)) / count,
            });
        };
        report(0.0);
        let start = starts.and_then(|s| s.get(model.kind()));
        let trusted = starts.is_some_and(|s| s.trusted);
        #[cfg(test)]
        let fit_started = std::time::Instant::now();
        let fitted = fit_from_start(
            &problem,
            &**model,
            config,
            cancel,
            start,
            trusted,
            &mut |p| {
                report(p);
            },
        )?;
        #[cfg(test)]
        super::seam::add_fit_time(fit_started.elapsed());
        posteriors.push(posterior(&**model, &fitted, config, problem.view_count())?);
        fitted_all.push(fitted);
    }

    progress(FitProgress {
        stage: FitStage::Selection,
        fraction: 0.0,
    });
    let candidates: Vec<Candidate> = models
        .iter()
        .zip(fitted_all.iter().zip(&posteriors))
        .map(|(model, (fitted, post))| Candidate {
            kind: model.kind(),
            chi2: fitted.normal.chi2,
            effective_params: post.effective_params,
        })
        .collect();
    let n_data = fitted_all.first().map_or(0, |f| f.normal.n_data);
    let (comparison, chosen_index) = compare(&candidates, n_data, config.preferred_model);

    let mut fits: Vec<ModelFit> = Vec::new();
    let mut fit_warnings: Vec<FitWarning> = Vec::new();
    for (i, model) in models.iter().enumerate() {
        let mut search = |q: f32| {
            progress(FitProgress {
                stage: FitStage::Fitting,
                fraction: (1.0 - model_share).mul_add(q.clamp(0.0, 1.0), model_share),
            });
        };
        let spread: Option<&mut dyn FnMut(f32)> = if with_spread && i == chosen_index {
            Some(&mut search)
        } else {
            None
        };
        let (mut fit, warnings) = build_model_fit(
            &problem,
            &**model,
            &fitted_all[i],
            &posteriors[i],
            config,
            cancel,
            spread,
        )?;
        fit.aic = comparison.scores[i].aic;
        fits.push(fit);
        fit_warnings.extend(warnings);
    }

    let mut warnings = fit_warnings;
    if let Some(kind) = config.preferred_model
        && !fits.iter().any(|f| f.kind == kind)
    {
        warnings.push(FitWarning {
            kind: WarningKind::PreferenceIgnored,
            message: format!(
                "the {} model was asked for but no host was set; the smooth basis was used",
                kind.name()
            ),
        });
    }

    let chosen_model = &*models[chosen_index];
    let chosen_fitted = &fitted_all[chosen_index];

    progress(FitProgress {
        stage: FitStage::CrossValidation,
        fraction: 0.0,
    });
    let lovo_report = if config.lovo {
        let report = lovo(
            &problem,
            chosen_model,
            &chosen_fitted.x,
            &chosen_fitted.l1,
            config,
            cancel,
        )?;
        if report.is_none() {
            warnings.push(FitWarning {
                kind: WarningKind::LovoSkipped,
                message: "fewer than two views have usable pixels; no cross-validation".to_owned(),
            });
        }
        report
    } else {
        None
    };

    let scored = structure(&problem, chosen_model, &chosen_fitted.x, cancel)?;
    let suggest_zoning = scored.score > SUGGEST_MORAN && scored.rms > SUGGEST_RMS;

    let stops: Vec<LmStop> = fitted_all.iter().map(|fitted| fitted.stop).collect();
    collect_warnings(records, &problem, &fits, &stops, &mut warnings);
    progress(FitProgress {
        stage: FitStage::Done,
        fraction: 1.0,
    });
    let solutions = FitStarts {
        entries: models
            .iter()
            .zip(&fitted_all)
            .map(|(model, fitted)| (model.kind(), fitted.x.clone()))
            .collect(),
        trusted: false,
    };
    let fit = ColourFit {
        version: FIT_VERSION,
        n_zones: zones,
        fits,
        chosen_index,
        comparison,
        roughness: None,
        alignment: None,
        lovo: lovo_report,
        residuals: scored.maps,
        structured_score: scored.score,
        residual_rms: scored.rms,
        suggest_zoning,
        warnings,
    };
    Ok((fit, solutions))
}
