//! Levenberg-Marquardt with dense normal equations, box bounds and a fixed iteration order.
//!
//! One iteration solves `(H + mu diag(H)) delta = -g` on the free parameters (those not pinned
//! at a bound by the gradient), clamps the step to the bounds, and accepts it when the objective
//! does not rise (`mu` shrinks by 3, floor 1e-9); otherwise `mu` grows by 4 and the step is tried
//! again (at most 16 tries). A try evaluates the objective alone; the normal equations are built
//! only for the step that is accepted. The cancel flag is read before every try and between the
//! chunks of every pixel pass.
//!
//! The run ends with a reason ([`LmStop`]): an accepted step lowered the objective by less than
//! `rel_tol` (relative) under light damping, or moved nothing, or no step helped at a point whose
//! free gradient is zero (all [`LmStop::Tolerance`]); no step helped although the gradient is not
//! zero ([`LmStop::NoDescent`]); the objective was not finite ([`LmStop::NonFinite`]); or the
//! iteration limit ([`LmStop::IterationCap`]).
//!
//! # Damped least-squares loops of the photo pipeline
//!
//! Six loops solve damped normal equations. They are kept apart: their damping and acceptance
//! rules differ, and a shared loop would move the last bits of every fit.
//!
//! | Loop | Damping added to the diagonal | `mu` or lambda after a try |
//! |---|---|---|
//! | `run_lm` (this file) | `mu * max(h, 1e-12) + 1e-12` | accepted: `mu / 3` (floor 1e-9); refused: `mu * 4` |
//! | `models::project_onto` | `mu * max(jtj, 1e-12) + 1e-12` | accepted (cost not higher): `mu / 3` (floor 1e-9); refused: `mu * 4` |
//! | the outer alignment (`outer::refine_alignment`) | `mu * max(jtj, 1e-12) + 1e-12` | two fixed tries, `mu` = 1e-2 then 1 |
//! | `locate/solve` | `lambda * max(diag, 1e-12)` | accepted: `lambda / 3` (floor 1e-12); refused: `lambda * 5`, `* 10` when the system is singular |
//! | `zones/geometry` | `lambda * max(jtj, 1e-12)` | accepted: `lambda * 0.1` (floor 1e-12); refused: `lambda * 10` |
//! | `zones/refine` | `lambda * max(jtj, 1e-12)` | at most three tries, `lambda * 10` after each refusal |
//!
//! The linear solvers are separate for the same reason: see the notes of `linalg` here and of
//! `camera_spectral::linalg`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    FitError,
    linalg::solve_spd,
    models::{FitModel, PriorContext},
    problem::{GAIN_LOG_LIMIT, Normal, Problem},
};

/// Limits of one run.
#[derive(Debug, Clone, Copy)]
pub(super) struct LmSettings {
    pub max_iterations: usize,
    pub rel_tol: f64,
    /// Hold every log-gain at its starting value (stage 1 of the staged fit).
    pub freeze_gains: bool,
    /// Pin the common mode of the log-gains by the numerical sigma (stage 2).
    pub pin_common_gain: bool,
    /// Threads for the pixel pass of each normal-equation build (at least 1). Starts that run
    /// side by side share the cores, see `par::inner_threads`. The result does not depend on it.
    pub inner_threads: usize,
}

impl LmSettings {
    /// All parameters free, the config's gain prior, a serial pixel pass.
    pub(super) const fn new(max_iterations: usize, rel_tol: f64) -> Self {
        Self {
            max_iterations,
            rel_tol,
            freeze_gains: false,
            pin_common_gain: false,
            inner_threads: 1,
        }
    }

    /// The same settings with `threads` threads for the pixel pass.
    pub(super) const fn with_inner_threads(mut self, threads: usize) -> Self {
        self.inner_threads = threads;
        self
    }
}

/// Why a run stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LmStop {
    /// An accepted step lowered the objective by less than the tolerance, the step moved
    /// nothing, every parameter sits on a bound the gradient pushes against, or no step helped
    /// and the gradient of the free parameters is zero.
    Tolerance,
    /// No step lowered the objective although the gradient of the free parameters is not zero:
    /// the run is not at a stationary point (a wrong gradient, or the numerical floor).
    NoDescent,
    /// The iteration limit.
    IterationCap,
    /// The objective was not finite.
    NonFinite,
}

/// The end point of a run.
pub(super) struct LmOutcome {
    pub x: Vec<f64>,
    /// The normal equations at `x` (the Hessian for the covariance).
    pub normal: Normal,
    pub iterations: usize,
    /// Whether the run stopped on [`LmStop::Tolerance`].
    pub converged: bool,
    /// Why the run stopped.
    pub stop: LmStop,
}

/// The damping above which a small relative gain says nothing about the distance to a minimum.
const HEAVY_DAMPING: f64 = 1e3;

/// The largest gradient component of the free parameters, relative to `1 + |cost|`, that still
/// counts as stationary when no step helps.
const STATIONARY_GRADIENT: f64 = 1e-6;

/// The stop reason of a run whose line search found no step that lowers the objective: a
/// stationary point only when the largest free gradient component (`gradient`) is zero relative
/// to `1 + |cost|`; a gradient that is not finite is [`LmStop::NonFinite`]; anything else is
/// [`LmStop::NoDescent`], never "converged".
pub(super) fn rejected_search_stop(gradient: f64, cost: f64) -> LmStop {
    if !gradient.is_finite() {
        LmStop::NonFinite
    } else if gradient <= STATIONARY_GRADIENT * (1.0 + cost.abs()) {
        LmStop::Tolerance
    } else {
        LmStop::NoDescent
    }
}

/// The bounds of `[model parameters, log-gains]`.
pub(super) fn bounds(model: &dyn FitModel, views: usize) -> (Vec<f64>, Vec<f64>) {
    let (mut lo, mut hi) = model.bounds();
    lo.extend(std::iter::repeat_n(-GAIN_LOG_LIMIT, views));
    hi.extend(std::iter::repeat_n(GAIN_LOG_LIMIT, views));
    (lo, hi)
}

/// The start point inside the bounds; a value that is not finite becomes the bounds' midpoint.
fn clamped_start(x0: &[f64], lo: &[f64], hi: &[f64]) -> Vec<f64> {
    x0.iter()
        .enumerate()
        .map(|(i, v)| {
            if v.is_finite() {
                v.clamp(lo[i], hi[i])
            } else {
                f64::midpoint(lo[i], hi[i])
            }
        })
        .collect()
}

/// The indices of the parameters a step may move: not a frozen gain, not pinned at a bound by
/// the gradient. `bounds` is `(lo, hi)`.
fn free_parameters(
    x: &[f64],
    normal: &Normal,
    bounds: (&[f64], &[f64]),
    np: usize,
    freeze_gains: bool,
) -> Vec<usize> {
    let (lo, hi) = bounds;
    (0..x.len())
        .filter(|&i| {
            if freeze_gains && i >= np {
                return false;
            }
            let pinned_low = x[i] <= lo[i] + 1e-12 && normal.g[i] > 0.0;
            let pinned_high = x[i] >= hi[i] - 1e-12 && normal.g[i] < 0.0;
            !(pinned_low || pinned_high)
        })
        .collect()
}

/// Fills the damped system `(H + mu diag(H)) delta = -g` of the `free` parameters (`n` is the
/// parameter count, the row length of `normal.h`), reusing the buffers.
fn fill_damped_system(
    normal: &Normal,
    free: &[usize],
    n: usize,
    mu: f64,
    damped: &mut Vec<f64>,
    rhs: &mut Vec<f64>,
) {
    let free_count = free.len();
    damped.clear();
    damped.resize(free_count * free_count, 0.0);
    rhs.clear();
    rhs.resize(free_count, 0.0);
    for (ri, &i) in free.iter().enumerate() {
        rhs[ri] = -normal.g[i];
        for (ci, &j) in free.iter().enumerate() {
            damped[ri * free_count + ci] = normal.h[i * n + j];
        }
        let damping_term = mu * normal.h[i * n + i].max(1e-12);
        damped[ri * free_count + ri] += damping_term + 1e-12;
    }
}

/// The point after the step `delta` of the `free` parameters, clamped to the bounds, and the
/// largest coordinate it moved.
fn candidate_step(
    x: &[f64],
    free: &[usize],
    delta: &[f64],
    lo: &[f64],
    hi: &[f64],
) -> (Vec<f64>, f64) {
    let mut candidate = x.to_vec();
    for (ri, &i) in free.iter().enumerate() {
        candidate[i] = (x[i] + delta[ri]).clamp(lo[i], hi[i]);
    }
    let moved = candidate
        .iter()
        .zip(x)
        .map(|(new, old)| (new - old).abs())
        .fold(0.0_f64, f64::max);
    (candidate, moved)
}

/// `ctx` with the common gain pinned when `pin` is set (or when it already was).
const fn pinned_context<'a>(ctx: &PriorContext<'a>, pin: bool) -> PriorContext<'a> {
    PriorContext {
        config: ctx.config,
        l1_weights: ctx.l1_weights,
        pin_common_gain: ctx.pin_common_gain || pin,
        model_priors: ctx.model_priors,
    }
}

/// The largest gradient component over the `free` parameters.
fn free_gradient(free: &[usize], normal: &Normal) -> f64 {
    free.iter()
        .map(|&i| normal.g[i].abs())
        .fold(0.0_f64, f64::max)
}

/// The end point of a run that stopped for `stop`; only a tolerance stop is converged.
fn outcome(x: Vec<f64>, normal: Normal, iterations: usize, stop: LmStop) -> LmOutcome {
    LmOutcome {
        x,
        normal,
        iterations,
        converged: stop == LmStop::Tolerance,
        stop,
    }
}

/// Runs Levenberg-Marquardt from `x0` over the views marked `active`.
///
/// # Errors
///
/// [`FitError::Cancelled`] when `cancel` is raised, and the forward evaluator's errors.
pub(super) fn run_lm(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    x0: &[f64],
    active: &[bool],
    ctx: &PriorContext<'_>,
    settings: &LmSettings,
    cancel: &AtomicBool,
) -> Result<LmOutcome, FitError> {
    let n = x0.len();
    let np = model.n_params();
    let pinned_ctx = pinned_context(ctx, settings.pin_common_gain);
    let ctx = &pinned_ctx;
    let (lo, hi) = bounds(model, problem.view_count());
    let mut x = clamped_start(x0, &lo, &hi);
    let mut normal = problem.normal(model, &x, active, ctx, settings.inner_threads, cancel)?;
    let mut mu = 1e-3_f64;
    // The damped system of one try, reused across tries and iterations.
    let mut damped: Vec<f64> = Vec::new();
    let mut rhs: Vec<f64> = Vec::new();
    let mut stop = LmStop::IterationCap;
    let mut iterations = 0;
    if !normal.cost.is_finite() {
        return Ok(outcome(x, normal, iterations, LmStop::NonFinite));
    }
    while iterations < settings.max_iterations {
        if cancel.load(Ordering::Relaxed) {
            return Err(FitError::Cancelled);
        }
        iterations += 1;
        let free = free_parameters(&x, &normal, (&lo, &hi), np, settings.freeze_gains);
        if free.is_empty() {
            stop = LmStop::Tolerance;
            break;
        }
        let free_count = free.len();
        let mut accepted = false;
        let mut finished = false;
        for _try in 0..16 {
            // The flag is also read between the chunks of each pixel pass, so a cancel is seen
            // within one chunk of pixels; this check spares the damped solve of a try.
            if cancel.load(Ordering::Relaxed) {
                return Err(FitError::Cancelled);
            }
            fill_damped_system(&normal, &free, n, mu, &mut damped, &mut rhs);
            let Some(delta) = solve_spd(&damped, free_count, &rhs) else {
                mu *= 10.0;
                if mu > 1e12 {
                    break;
                }
                continue;
            };
            let (candidate, moved) = candidate_step(&x, &free, &delta, &lo, &hi);
            // The objective alone first: a rejected try needs nothing more, and only an accepted
            // one builds the normal equations.
            let trial_cost = problem.cost(
                model,
                &candidate,
                active,
                ctx,
                settings.inner_threads,
                cancel,
            )?;
            if trial_cost <= normal.cost {
                let trial = problem.normal(
                    model,
                    &candidate,
                    active,
                    ctx,
                    settings.inner_threads,
                    cancel,
                )?;
                let rel = (normal.cost - trial.cost) / normal.cost.abs().max(1e-300);
                let damping = mu;
                x = candidate;
                normal = trial;
                mu = (mu / 3.0).max(1e-9);
                accepted = true;
                // A small gain under heavy damping only says the step was short.
                if moved < 1e-12 || (rel < settings.rel_tol && damping < HEAVY_DAMPING) {
                    stop = LmStop::Tolerance;
                    finished = true;
                }
                break;
            }
            mu *= 4.0;
            if mu > 1e12 {
                break;
            }
        }
        if !accepted {
            // No step lowers the objective: a stationary point only when the gradient of the
            // free parameters says so.
            stop = rejected_search_stop(free_gradient(&free, &normal), normal.cost);
            break;
        }
        if finished {
            break;
        }
    }
    Ok(outcome(x, normal, iterations, stop))
}
