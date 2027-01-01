//! Constrained extremisation of the reported colors: the verified metamer spread.
//!
//! # What the spread is
//!
//! The spread is a profile-likelihood statement about the color of a zone. With the data
//! chi-square `chi2(x)` of the photos, the cost of the gain prior `G(x)` (calibration knowledge
//! about the exposure of each view) and the model parameters and gains `x`, define
//!
//! ```text
//! C(x) = chi2(x) + 2 G(x),      F = { x in bounds : C(x) <= C(x_data) + Delta },
//! ```
//!
//! where `x_data` minimises `C` WITHOUT the priors of the spectral model (smoothness, magnitude,
//! L1, zone pull: they are what hides the null space of the camera data) and `Delta` is 1, or
//! the Birge ratio when the noise model was too small. For every `(zone, size, illuminant)` and
//! every one of `+L*, -L*, +a*, -a*, +b*, -b*` the objective `f` is maximised over `F`
//! (`Delta = 1` is then the 68 % interval of that single color component), and once more for
//! the CIEDE2000 distance from the fit. The spread reported is the largest CIEDE2000 from the
//! fitted color among all end points.
//!
//! `x_data` is the optimum of the HUBER cost (the fit's loss) while the constraint uses the
//! plain chi-square. With outliers the plain chi-square is not minimal at `x_data`, so the
//! feasible set `F` is then a superset of the `Delta` level set about the true minimum of `C`:
//! the spread errs on the wide side, never on the narrow one.
//!
//! The search does not walk an ellipsoid around the fit. The fit is not a stationary point of the
//! data term (its gradient is balanced by the prior), so `{chi2 <= chi2(fit) + 1}` does not
//! contain the data optimum where the truth sits; a cap of 2 in a log-amplitude cannot reach "no
//! absorption" from the fitted floor; and six eigen directions do not span the direction from the
//! fit to the truth.
//!
//! # Algorithm
//!
//! Every pixel pass costs about a second at full size, so the search runs on a quadratic
//! surrogate of the constraint and only the end points are checked against the true `C`.
//!
//! * **Search space.** A model may offer a parametrisation in which the data term is closer to a
//!   quadratic (`FitModel::search_space`): for the smooth basis the linear amplitudes `a`, in
//!   which the absorption is linear, "no absorption" is the box bound `a = 0`, and `exp(-tau)`
//!   with `tau` linear in `a` is nearly quadratic for `tau` below about 0.3. In the logarithm
//!   the same move is eight units long and the Gauss-Newton curvature there vanishes.
//! * **Surrogate.** With the Gauss-Newton matrix `H` and gradient `g` of the cost (half the
//!   chi-square) at a centre `c`, `T(x) = e + 2 g^T (x - c) + (x - c)^T H (x - c)`, where `e` is
//!   the true excess `C(c) - C(x_data)`. At the data optimum `e = 0` and `g = 0` on the free
//!   parameters, and `T <= Delta` is the ellipsoid `Delta chi2 <= Delta`.
//! * **Climb.** From a point inside the surrogate set: linearise `f` there (central differences
//!   in the parameters of the zone), solve `max d^T delta` over `{T(x + delta) <= Delta} cap
//!   box` exactly, and take the best of `t delta` for `t = 1, 1/2, ...` by the true `f`. The set
//!   is convex, so every `t` stays inside. Repeat. The subproblem is solved through its dual:
//!   for a multiplier `lambda` the minimiser of `lambda (delta^T H delta + 2 g^T delta) - d^T
//!   delta` over the box is found by projected Newton steps (`box_qp`), and `lambda` is
//!   bisected (on a logarithmic scale) until `T` just meets `Delta`.
//! * **Starts.** The data optimum, the fit, the structured starts of the fit and the semi-axes
//!   of the data-metric ellipsoid about the fit (`ExtremeInput::extra_starts`: they
//!   lie along the weakest data directions, where the metamers are; the other starts all sit in
//!   one basin), each pulled along the line to the data optimum until it meets the surrogate
//!   set; the best by `f` wins.
//! * **Verification and relinearisation.** The end point is checked with the nonlinear `C` and
//!   the non-negativity of the absorption on a 5 nm grid; if it fails, it is pulled back along
//!   the segment from the last verified point by bisection. Then the surrogate is rebuilt at
//!   the verified point (one Gauss-Newton pass, which also gives its true excess) and the climb
//!   repeats, twice (`ROUNDS` = 3). Every returned point is verified.
//!
//! The tasks (one per objective) are independent and gathered in task order, so the result does
//! not depend on the thread count.

use std::sync::atomic::{AtomicBool, Ordering};

use pleochroma::color::body_color::{Illuminant, delta_e_2000};

mod surrogate;

use surrogate::{Surrogate, box_qp, pull_into};

use super::{
    FitConfig, FitError,
    lm::{LmSettings, bounds, run_lm},
    models::{FitModel, PriorContext},
    par::{collect_ok, inner_threads, par_map_progress},
    predict::{face_up_path_mm, zone_lab},
    problem::Problem,
};

/// Climbing iterations (linearise, solve, line search) per surrogate.
const CLIMB_ITERATIONS: usize = 6;
/// Halvings of the step in the line search.
const LINE_SEARCH_HALVINGS: usize = 6;
/// Bisection steps on the logarithm of the multiplier.
const DUAL_STEPS: usize = 40;
/// The range of `log10(lambda)` of the dual bisection.
const LOG_LAMBDA_MIN: f64 = -14.0;
const LOG_LAMBDA_MAX: f64 = 14.0;
/// Bisection steps of the pull-back to the verified set (resolution 1/64 of the step).
const PULL_BACK_STEPS: usize = 6;
/// Further bisection steps between the last feasible and infeasible fractions of the pull-back
/// (total resolution 1/1024 of the step).
const PULL_BACK_REFINE_STEPS: usize = 4;
/// Verification rounds: the surrogate is rebuilt after every round but the last. The third round
/// relinearises once more at the verified point, because the surrogate of a saturated stone is
/// built far outside its validity.
const ROUNDS: usize = 3;
/// Iterations of the projected Newton method of `box_qp`.
const BOX_QP_ITERATIONS: usize = 50;
/// The share of the search's progress taken by the data-only optimum.
const OPTIMUM_SHARE: f32 = 0.2;

/// Everything the search needs.
pub(super) struct ExtremeInput<'a> {
    pub problem: &'a Problem<'a>,
    /// The fitted model.
    pub model: &'a dyn FitModel,
    /// `[parameters, log-gains]` of the fit.
    pub fit: &'a [f64],
    /// `Delta`: 1, or the Birge ratio above its threshold.
    pub delta: f64,
    /// Extra starting points, `[parameters, log-gains]` in the fitted model's own space: the
    /// candidates along the data-metric ellipsoid semi-axes. Each is mapped to the search space
    /// and pulled onto the surrogate surface like the other starts.
    pub extra_starts: &'a [Vec<f64>],
    pub config: &'a FitConfig,
    pub cancel: &'a AtomicBool,
}

/// What is extremised.
#[derive(Clone, Copy)]
enum Kind {
    /// `sign * Lab[component]`.
    Lab { component: usize, sign: f64 },
    /// The CIEDE2000 distance from a reference color.
    FromFit { reference: [f64; 3] },
}

/// One reported color: a zone, a path and an illuminant.
#[derive(Clone, Copy)]
struct Group {
    zone: usize,
    path_mm: f64,
    illuminant: Illuminant,
    /// The color of the fit.
    fit_lab: [f64; 3],
}

struct Objective {
    group: Group,
    kind: Kind,
}

impl Objective {
    const fn directional(group: Group, index: usize) -> Self {
        Self {
            group,
            kind: Kind::Lab {
                component: index / 2,
                sign: if index & 1 == 0 { 1.0 } else { -1.0 },
            },
        }
    }

    /// The objective at the model parameters `params` (no gains) of `search`. Non-finite values
    /// count as the worst.
    fn value(&self, search: &dyn FitModel, params: &[f64]) -> f64 {
        let lab = zone_lab(
            search.as_spectral(),
            self.group.zone,
            params,
            self.group.path_mm,
            self.group.illuminant,
        );
        let v = match self.kind {
            Kind::Lab { component, sign } => sign * lab[component],
            Kind::FromFit { reference } => delta_e_2000(reference, lab),
        };
        if v.is_finite() { v } else { f64::NEG_INFINITY }
    }

    /// The gradient with respect to the search-space parameters of the objective's zone (central
    /// differences clamped at the bounds); zero for everything else, gains included.
    fn gradient(&self, search: &dyn FitModel, y: &[f64], lo: &[f64], hi: &[f64]) -> Vec<f64> {
        let np = search.n_params();
        let per = search.per_zone();
        let step = search.fd_step();
        let mut out = vec![0.0; y.len()];
        let mut moved = y[..np].to_vec();
        for p in self.group.zone * per..(self.group.zone + 1) * per {
            let up = (y[p] + step).min(hi[p]);
            let down = (y[p] - step).max(lo[p]);
            if up - down < 1e-12 {
                continue;
            }
            moved[p] = up;
            let f_up = self.value(search, &moved);
            moved[p] = down;
            let f_down = self.value(search, &moved);
            moved[p] = y[p];
            let slope = (f_up - f_down) / (up - down);
            if slope.is_finite() {
                out[p] = slope;
            }
        }
        out
    }
}

/// The read-only state shared by all tasks.
struct Env<'a> {
    problem: &'a Problem<'a>,
    np: usize,
    lo: Vec<f64>,
    hi: Vec<f64>,
    active: Vec<bool>,
    ctx: PriorContext<'a>,
    /// The data optimum without model priors, in search space.
    y0: Vec<f64>,
    /// `C(x_data)`.
    c0: f64,
    delta: f64,
    /// The surrogate around `y0`.
    s0: Surrogate,
    cancel: &'a AtomicBool,
}

impl Env<'_> {
    fn check_cancel(&self) -> Result<(), FitError> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(FitError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Whether the absorption of every zone is non-negative on a 5 nm grid from 400 to 720 nm.
fn physical(search: &dyn FitModel, params: &[f64]) -> bool {
    (0..search.zone_count()).all(|zone| {
        (0..=64).all(|i| {
            let step = 5.0 * f64::from(i);
            search.alpha(zone, 400.0 + step, params) >= -1e-9
        })
    })
}

/// Whether `y` satisfies the nonlinear constraint and the absorption is physical.
fn feasible(env: &Env<'_>, search: &dyn FitModel, y: &[f64]) -> Result<bool, FitError> {
    if !physical(search, &y[..env.np]) {
        return Ok(false);
    }
    Ok(env.problem.constraint_value(search, y, env.cancel)? <= env.c0 + env.delta)
}

/// The point of the segment `ok -> bad` with the largest bisected fraction that is feasible
/// (`ok` itself when none is). In the first round `ok` is the data optimum, so an overshooting
/// climb is scaled back along the direction it chose; [`PULL_BACK_STEPS`] bisections locate the
/// feasible fraction to 1/64 and [`PULL_BACK_REFINE_STEPS`] more refine the bracket between the
/// last feasible and infeasible fractions to 1/1024, so a weak direction is not given up to the
/// start.
fn pull_back(
    env: &Env<'_>,
    search: &dyn FitModel,
    ok: &[f64],
    bad: &[f64],
) -> Result<Vec<f64>, FitError> {
    let mut best = ok.to_vec();
    let (mut low, mut high) = (0.0_f64, 1.0_f64);
    for _ in 0..PULL_BACK_STEPS + PULL_BACK_REFINE_STEPS {
        env.check_cancel()?;
        let middle = f64::midpoint(low, high);
        let point: Vec<f64> = ok
            .iter()
            .zip(bad)
            .map(|(from, to)| {
                let advance = middle * (to - from);
                from + advance
            })
            .collect();
        if feasible(env, search, &point)? {
            low = middle;
            best = point;
        } else {
            high = middle;
        }
    }
    Ok(best)
}

/// Solves `max d^T delta` s.t. `T(y + delta) <= limit`, `lo <= y + delta <= hi` through the dual
/// (see the module notes). `None` when even the smallest step violates the constraint.
fn linear_step(
    env: &Env<'_>,
    surrogate: &Surrogate,
    y: &[f64],
    direction: &[f64],
) -> Option<Vec<f64>> {
    let unknowns = y.len();
    let half_gradient = surrogate.half_gradient(y);
    let value_at_start = surrogate.value(y);
    let lower: Vec<f64> = (0..unknowns).map(|i| env.lo[i] - y[i]).collect();
    let upper: Vec<f64> = (0..unknowns).map(|i| env.hi[i] - y[i]).collect();
    let evaluate = |log_lambda: f64| -> (Vec<f64>, f64) {
        let lambda = 10.0_f64.powf(log_lambda);
        let quadratic: Vec<f64> = surrogate.h.iter().map(|v| 2.0 * lambda * v).collect();
        let linear: Vec<f64> = (0..unknowns)
            .map(|i| {
                let scaled = 2.0 * lambda * half_gradient[i];
                scaled - direction[i]
            })
            .collect();
        let delta = box_qp(&quadratic, &linear, &lower, &upper);
        let (mut linear_sum, mut quadratic_sum) = (0.0, 0.0);
        for i in 0..unknowns {
            let linear_term = half_gradient[i] * delta[i];
            linear_sum += linear_term;
            let mut row = 0.0;
            for j in 0..unknowns {
                let row_term = surrogate.h[i * unknowns + j] * delta[j];
                row += row_term;
            }
            let quadratic_term = delta[i] * row;
            quadratic_sum += quadratic_term;
        }
        let doubled_linear = 2.0 * linear_sum;
        (delta, value_at_start + doubled_linear + quadratic_sum)
    };
    let (small, value_small) = evaluate(LOG_LAMBDA_MIN);
    if value_small <= env.delta {
        return Some(small);
    }
    let (mut best, value_large) = evaluate(LOG_LAMBDA_MAX);
    if value_large > env.delta {
        return None;
    }
    let (mut low, mut high) = (LOG_LAMBDA_MIN, LOG_LAMBDA_MAX);
    for _ in 0..DUAL_STEPS {
        let middle = f64::midpoint(low, high);
        let (delta, value) = evaluate(middle);
        if value <= env.delta {
            high = middle;
            best = delta;
        } else {
            low = middle;
        }
    }
    Some(best)
}

/// Climbs the objective from `start` (inside the surrogate set) over the surrogate set.
fn climb(
    env: &Env<'_>,
    search: &dyn FitModel,
    objective: &Objective,
    surrogate: &Surrogate,
    start: Vec<f64>,
) -> Result<Vec<f64>, FitError> {
    let np = env.np;
    let mut y = start;
    let mut best_value = objective.value(search, &y[..np]);
    for _ in 0..CLIMB_ITERATIONS {
        env.check_cancel()?;
        let direction = objective.gradient(search, &y, &env.lo, &env.hi);
        if direction.iter().all(|v| *v == 0.0) {
            break;
        }
        let Some(delta) = linear_step(env, surrogate, &y, &direction) else {
            break;
        };
        let mut fraction = 1.0;
        let mut moved = false;
        for _ in 0..LINE_SEARCH_HALVINGS {
            let candidate: Vec<f64> = (0..y.len())
                .map(|i| {
                    let advance = fraction * delta[i];
                    (y[i] + advance).clamp(env.lo[i], env.hi[i])
                })
                .collect();
            let value = objective.value(search, &candidate[..np]);
            if value > best_value {
                y = candidate;
                best_value = value;
                moved = true;
                break;
            }
            fraction *= 0.5;
        }
        if !moved {
            break;
        }
    }
    Ok(y)
}

/// Where an extremisation starts.
#[derive(Clone, Copy)]
enum Start<'a> {
    /// From several starting points, pulled into the surrogate set around the data optimum.
    Fresh(&'a [Vec<f64>]),
    /// From a verified point, with the surrogate rebuilt there first.
    From(&'a [f64]),
}

/// Extremises `objective` over the verified set; the result is verified feasible.
fn extremise(
    env: &Env<'_>,
    search: &dyn FitModel,
    objective: &Objective,
    start: Start<'_>,
    normal_threads: usize,
) -> Result<Vec<f64>, FitError> {
    let np = env.np;
    let value = |y: &[f64]| objective.value(search, &y[..np]);
    let mut ok = env.y0.clone();
    let mut candidate: Option<Vec<f64>> = None;
    match start {
        Start::Fresh(starts) => {
            let mut best: Option<(f64, Vec<f64>)> = None;
            for point in starts {
                env.check_cancel()?;
                let inside = pull_into(&env.s0, point, env.delta);
                let climbed = climb(env, search, objective, &env.s0, inside)?;
                let climbed_value = value(&climbed);
                if best
                    .as_ref()
                    .is_none_or(|(best_value, _)| climbed_value > *best_value)
                {
                    best = Some((climbed_value, climbed));
                }
            }
            candidate = best.map(|(_, point)| point);
        }
        Start::From(point) => ok = point.to_vec(),
    }
    for round in 0..ROUNDS {
        env.check_cancel()?;
        if let Some(end_point) = candidate.take() {
            let verified = if feasible(env, search, &end_point)? {
                end_point
            } else {
                pull_back(env, search, &ok, &end_point)?
            };
            if value(&verified) > value(&ok) {
                ok = verified;
            }
        }
        if round + 1 == ROUNDS {
            break;
        }
        let normal = env.problem.normal(
            search,
            &ok,
            &env.active,
            &env.ctx,
            normal_threads,
            env.cancel,
        )?;
        let doubled_gain_prior = 2.0 * normal.prior.gain;
        let surrogate = Surrogate {
            centre: ok.clone(),
            excess: normal.chi2 + doubled_gain_prior - env.c0,
            g: normal.g,
            h: normal.h,
        };
        let climbed = climb(env, search, objective, &surrogate, ok.clone())?;
        if climbed == ok {
            break;
        }
        candidate = Some(climbed);
    }
    Ok(ok)
}

/// The reported colors: every zone, size and illuminant of `config.prediction`, in the order of
/// `predict::predictions`.
fn groups(input: &ExtremeInput<'_>) -> Vec<Group> {
    let mut out = Vec::new();
    let params = &input.fit[..input.model.n_params()];
    for zone in 0..input.model.zone_count() {
        for &size_mm in &input.config.prediction.sizes() {
            let path_mm = face_up_path_mm(size_mm);
            for &illuminant in &input.config.prediction.illuminants {
                out.push(Group {
                    zone,
                    path_mm,
                    illuminant,
                    fit_lab: zone_lab(input.model.as_spectral(), zone, params, path_mm, illuminant),
                });
            }
        }
    }
    out
}

fn make_search(model: &dyn FitModel) -> Box<dyn FitModel> {
    model.search_space().unwrap_or_else(|| model.duplicate())
}

#[cfg(test)]
thread_local! {
    /// How often [`constrained_extremes`] ran on this thread (a test counts the searches
    /// a fit makes).
    pub(super) static SEARCH_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The starts of the extremisation, clamped to the box of the search space: the data optimum,
/// the fit, the structured starts of the fit and the extra starts of the input.
fn start_points(
    input: &ExtremeInput<'_>,
    env: &Env<'_>,
    to_search: &dyn Fn(&[f64]) -> Vec<f64>,
    fit_search: Vec<f64>,
) -> Vec<Vec<f64>> {
    let np = input.model.n_params();
    let clamp = |mut point: Vec<f64>| -> Vec<f64> {
        for (i, value) in point.iter_mut().enumerate() {
            *value = value.clamp(env.lo[i], env.hi[i]);
        }
        point
    };
    let mut starts = vec![env.y0.clone(), clamp(fit_search)];
    for structured in input.model.structured_starts(&input.fit[..np]) {
        let mut full = structured;
        full.extend_from_slice(&input.fit[np..]);
        starts.push(clamp(to_search(&full)));
    }
    for extra in input.extra_starts {
        starts.push(clamp(to_search(extra)));
    }
    starts
}

/// The second phase: per group the color distance from the fit, started at `farthest`;
/// `report` receives the number of finished tasks.
fn distance_phase(
    env: &Env<'_>,
    model: &dyn FitModel,
    groups: &[Group],
    farthest: &[&[f64]],
    report: &mut dyn FnMut(usize),
) -> Result<Vec<Vec<f64>>, FitError> {
    let threads = env.problem.config.threads;
    let inner = inner_threads(threads, groups.len());
    let work = |index: usize| -> Result<Vec<f64>, FitError> {
        let objective = Objective {
            group: groups[index],
            kind: Kind::FromFit {
                reference: groups[index].fit_lab,
            },
        };
        let copy = make_search(model);
        extremise(env, &*copy, &objective, Start::From(farthest[index]), inner)
    };
    collect_ok(par_map_progress(
        groups.len(),
        threads,
        env.cancel,
        &work,
        report,
    ))
}

/// For every group, the directional end point (of its six) farthest from the fit color, where
/// the distance from the fit starts.
fn farthest_endpoints<'p>(
    groups: &[Group],
    phase_one: &'p [Vec<f64>],
    search: &dyn FitModel,
    np: usize,
) -> Vec<&'p [f64]> {
    groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let mut best = (f64::NEG_INFINITY, &phase_one[index * 6][..]);
            for point in &phase_one[index * 6..index * 6 + 6] {
                let lab = zone_lab(
                    search.as_spectral(),
                    group.zone,
                    &point[..np],
                    group.path_mm,
                    group.illuminant,
                );
                let distance = delta_e_2000(group.fit_lab, lab);
                if distance.is_finite() && distance > best.0 {
                    best = (distance, &point[..]);
                }
            }
            best.1
        })
        .collect()
}

/// The verified end points of the constrained extremisation, as full model parameter vectors
/// (`[parameters, log-gains]` in the fitted model's own parameters). Includes the data optimum.
///
/// `progress` receives the finished share of the whole search, non-decreasing in `0.0..=1.0`:
/// the data-only optimum is the first 20 %, the objectives of both phases share the rest in
/// proportion to their number (reported from the calling thread as tasks finish).
///
/// # Errors
///
/// [`FitError::Cancelled`] (also from inside a climb) and the forward evaluator's errors.
pub(super) fn constrained_extremes(
    input: &ExtremeInput<'_>,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<Vec<f64>>, FitError> {
    #[cfg(test)]
    SEARCH_CALLS.with(|calls| calls.set(calls.get() + 1));
    let problem = input.problem;
    let model = input.model;
    let config = input.config;
    let cancel = input.cancel;
    let np = model.n_params();
    let nv = problem.view_count();
    let search = make_search(model);
    let to_search = |x: &[f64]| -> Vec<f64> {
        let mut mapped = model.to_search_space(&x[..np]);
        mapped.extend_from_slice(&x[np..]);
        mapped
    };
    let from_search = |y: &[f64]| -> Vec<f64> {
        let mut mapped = model.search_to_model_params(&y[..np]);
        mapped.extend_from_slice(&y[np..]);
        mapped
    };
    let (lo, hi) = bounds(&*search, nv);
    let active = vec![true; nv];
    let ones = vec![1.0; np];
    let ctx = PriorContext {
        config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: false,
    };
    let fit_search = to_search(input.fit);
    let optimum = run_lm(
        problem,
        &*search,
        &fit_search,
        &active,
        &ctx,
        &LmSettings::new(config.max_iterations, config.rel_cost_tol)
            .with_inner_threads(inner_threads(config.threads, 1)),
        cancel,
    )?;
    progress(OPTIMUM_SHARE);
    let doubled_gain_prior = 2.0 * optimum.normal.prior.gain;
    let c0 = optimum.normal.chi2 + doubled_gain_prior;
    let y0 = optimum.x;
    let s0 = Surrogate {
        centre: y0.clone(),
        excess: 0.0,
        g: optimum.normal.g,
        h: optimum.normal.h,
    };
    let env = Env {
        problem,
        np,
        lo,
        hi,
        active,
        ctx,
        y0: y0.clone(),
        c0,
        delta: input.delta,
        s0,
        cancel,
    };

    let starts = start_points(input, &env, &to_search, fit_search);

    let groups = groups(input);
    let total_tasks = (groups.len() * 7).max(1);
    let share = |finished: usize| -> f32 {
        let finished_share = (1.0 - OPTIMUM_SHARE) * (finished as f32 / total_tasks as f32);
        OPTIMUM_SHARE + finished_share
    };
    let phase_one = {
        let inner = inner_threads(config.threads, groups.len() * 6);
        let work = |t: usize| -> Result<Vec<f64>, FitError> {
            let objective = Objective::directional(groups[t / 6], t % 6);
            let copy = make_search(model);
            extremise(&env, &*copy, &objective, Start::Fresh(&starts), inner)
        };
        collect_ok(par_map_progress(
            groups.len() * 6,
            config.threads,
            cancel,
            &work,
            &mut |finished| progress(share(finished)),
        ))?
    };

    // The distance from the fit, started at the farthest directional end point of each group.
    let farthest = farthest_endpoints(&groups, &phase_one, &*search, np);
    let offset = groups.len() * 6;
    let phase_two = distance_phase(&env, model, &groups, &farthest, &mut |finished| {
        progress(share(offset + finished));
    })?;
    progress(1.0);

    let mut out = vec![from_search(&y0)];
    out.extend(phase_one.iter().map(|y| from_search(y)));
    out.extend(phase_two.iter().map(|y| from_search(y)));
    Ok(out)
}

#[cfg(test)]
mod tests;
