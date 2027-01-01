//! The deterministic multi-start of a cold fit and its three stages.

use std::sync::atomic::AtomicBool;

use crate::rough_plan::colour_fit::solve::{
    FitConfig, FitError,
    lm::{LmOutcome, LmSettings, run_lm},
    models::{FitModel, PriorContext},
    par::{collect_ok, inner_threads, par_map_progress},
    problem::Problem,
};

/// The key a start is ranked by: its objective, with a non-finite one after every finite one.
/// `total_cmp` would order a NaN by its sign bit.
pub(super) const fn rank_key(cost: f64) -> f64 {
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
pub(super) fn multi_start(
    problem: &Problem<'_>,
    model: &dyn FitModel,
    config: &FitConfig,
    cancel: &AtomicBool,
    ctx: &PriorContext<'_>,
    progress: &mut dyn FnMut(f32),
) -> Result<(LmOutcome, Vec<f64>, Vec<usize>), FitError> {
    let search = StartSearch {
        problem,
        model,
        config,
        cancel,
        ctx,
    };
    let nv = problem.view_count();
    let np = model.n_params();
    let starts: Vec<Vec<f64>> = (0..config.seeds.max(1))
        .map(|s| {
            let mut x = model.seed(s);
            x.extend(std::iter::repeat_n(0.0, nv));
            x
        })
        .collect();
    let stage_one = search.first_stage(&starts, progress)?;
    let seed_costs: Vec<f64> = stage_one.iter().map(|o| o.normal.cost).collect();

    let mut order: Vec<usize> = (0..stage_one.len()).collect();
    order.sort_by(|&a, &b| {
        rank_key(seed_costs[a])
            .total_cmp(&rank_key(seed_costs[b]))
            .then(a.cmp(&b))
    });
    let finalists: Vec<usize> = order.into_iter().take(config.finalists.max(1)).collect();

    let staged = search.finalist_stage(&stage_one, &finalists, progress)?;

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
    let extras = search.extra_stage(&extra_starts, progress)?;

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
    // A start whose objective is not finite never wins; if the winner is such, nothing is.
    if !best.out.normal.cost.is_finite() {
        return Err(FitError::Numerical(
            "every start ended with a non-finite objective",
        ));
    }
    progress(1.0);
    Ok((best.out, seed_costs, best.stages))
}

/// The share of the progress between `from` and `to` after `finished` of `count` tasks.
fn share(from: f32, to: f32, finished: usize, count: usize) -> f32 {
    let advance = (to - from) * (finished as f32 / count.max(1) as f32);
    from + advance
}

/// What the stages of [`multi_start`] share.
struct StartSearch<'a> {
    problem: &'a Problem<'a>,
    model: &'a dyn FitModel,
    config: &'a FitConfig,
    cancel: &'a AtomicBool,
    ctx: &'a PriorContext<'a>,
}

impl StartSearch<'_> {
    /// The seeds' first stage (gains frozen), in seed order; the first 30 % of the progress.
    fn first_stage(
        &self,
        starts: &[Vec<f64>],
        progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<LmOutcome>, FitError> {
        let config = self.config;
        let active = vec![true; self.problem.view_count()];
        let settings = LmSettings {
            max_iterations: config.stage1_iterations.min(config.max_iterations),
            rel_tol: config.rel_cost_tol,
            freeze_gains: true,
            pin_common_gain: false,
            inner_threads: inner_threads(config.threads, starts.len()),
        };
        let work = |i: usize| -> Result<LmOutcome, FitError> {
            let copy = self.model.duplicate();
            run_lm(
                self.problem,
                &*copy,
                &starts[i],
                &active,
                self.ctx,
                &settings,
                self.cancel,
            )
        };
        let count = starts.len();
        collect_ok(par_map_progress(
            count,
            config.threads,
            self.cancel,
            &work,
            &mut |finished| progress(share(0.0, 0.3, finished, count)),
        ))
    }

    /// The remaining stages of the finalists; progress 30 % to 70 %.
    fn finalist_stage(
        &self,
        stage_one: &[LmOutcome],
        finalists: &[usize],
        progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<Staged>, FitError> {
        let config = self.config;
        let finalist_inner = inner_threads(config.threads, finalists.len());
        let work = |i: usize| -> Result<Staged, FitError> {
            let copy = self.model.duplicate();
            let start = &stage_one[finalists[i]];
            let done = start.iterations;
            let budget = config.max_iterations.saturating_sub(done).max(1);
            let limits = StageLimits {
                stage_one_budget: budget,
                inner_threads: finalist_inner,
            };
            let mut staged = run_staged(
                self.problem,
                &*copy,
                &start.x,
                self.ctx,
                config,
                self.cancel,
                limits,
            )?;
            staged.out.iterations += done;
            // The multi-start's own first stage comes first.
            staged.stages.insert(0, done);
            Ok(staged)
        };
        let count = finalists.len();
        collect_ok(par_map_progress(
            count,
            config.threads,
            self.cancel,
            &work,
            &mut |finished| progress(share(0.3, 0.7, finished, count)),
        ))
    }

    /// The structured starts, through all stages from gains of 1; progress 70 % to 100 %.
    fn extra_stage(
        &self,
        extra_starts: &[Vec<f64>],
        progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<Staged>, FitError> {
        let config = self.config;
        let limits = StageLimits {
            stage_one_budget: config.max_iterations,
            inner_threads: inner_threads(config.threads, extra_starts.len()),
        };
        let work = |i: usize| -> Result<Staged, FitError> {
            let copy = self.model.duplicate();
            run_staged(
                self.problem,
                &*copy,
                &extra_starts[i],
                self.ctx,
                config,
                self.cancel,
                limits,
            )
        };
        let count = extra_starts.len();
        collect_ok(par_map_progress(
            count,
            config.threads,
            self.cancel,
            &work,
            &mut |finished| progress(share(0.7, 1.0, finished, count)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::rank_key;

    /// A non-finite objective ranks after every finite one, whatever the sign bit of its
    /// NaN (`total_cmp` alone would rank a NaN with the sign bit set first).
    #[test]
    fn a_non_finite_objective_ranks_after_every_finite_one() {
        let negative_nan = f64::from_bits(f64::NAN.to_bits() | (1 << 63));
        assert!(negative_nan.is_sign_negative() && negative_nan.is_nan());
        assert!(negative_nan.total_cmp(&-1.0e300).is_lt(), "the old order");
        let mut costs = [negative_nan, f64::NAN, f64::NEG_INFINITY, 5.0, -1.0e300];
        costs.sort_by(|a, b| rank_key(*a).total_cmp(&rank_key(*b)));
        assert_eq!(costs[0].to_bits(), (-1.0e300_f64).to_bits());
        assert_eq!(costs[1].to_bits(), 5.0_f64.to_bits());
        assert!(costs[2..].iter().all(|c| !c.is_finite()));
        assert_eq!(rank_key(5.0).to_bits(), 5.0_f64.to_bits());
    }
}
