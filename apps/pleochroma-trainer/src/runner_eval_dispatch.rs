//! Recovery-aware evaluation dispatch; only unfinished cases request device inference.

use std::path::Path;

use super::{
    CaseProgress, DesignOutcome, DesignResult, EvalFidelity, EvalJob, EvalPasses, EvalReport,
    ObjectiveWeights, Optics, RunnerError, TrainingProgress, policy_inference, pool, recovery,
};

pub(in super::super) fn evaluate_designs(
    job: EvalJob<'_>,
    entries: &[usize],
    directory: Option<&Path>,
) -> Result<EvalReport, RunnerError> {
    evaluate_designs_with_legacy(job, entries, directory, None)
}

pub(in super::super) fn evaluate_designs_with_legacy(
    job: EvalJob<'_>,
    entries: &[usize],
    directory: Option<&Path>,
    original_inputs: Option<(&str, &str)>,
) -> Result<EvalReport, RunnerError> {
    job.check_execution()?;
    job.progress.clear_validation_cases();
    let tasks: Vec<_> = if job.cfg.objective_sweep {
        entries
            .iter()
            .flat_map(|&entry| {
                pleochroma_cut_core::ObjectivePreset::ALL
                    .into_iter()
                    .map(move |preset| (entry, Some(preset.weights())))
            })
            .collect()
    } else {
        entries.iter().map(|&entry| (entry, None)).collect()
    };
    job.progress
        .phase("validation recovery journal", tasks.len());
    let journal = directory
        .map(|directory| {
            recovery::Journal::open_with_legacy(directory, job, entries, &tasks, original_inputs)
        })
        .transpose()?;
    // Restore before touching the GPU. A fully completed journal needs no device calls.
    let tasks = tasks
        .into_iter()
        .enumerate()
        .map(|(i, (entry, weights))| {
            let restored = journal
                .as_ref()
                .map(|journal| journal.load(i, entry, weights))
                .transpose()?
                .flatten();
            Ok((entry, weights, restored))
        })
        .collect::<Result<Vec<_>, RunnerError>>()?;
    let policy_pending = tasks.iter().enumerate().try_fold(
        0usize,
        |count, (index, (entry, weights, restored))| -> Result<usize, RunnerError> {
            if restored.is_some() {
                return Ok(count);
            }
            let needs_policy = if let Some(journal) = &journal {
                super::episode::needs_policy(
                    &journal.case(index, *entry, *weights),
                    job.passes.sampled,
                )?
            } else {
                true
            };
            Ok(count + usize::from(needs_policy))
        },
    )?;
    let service = if policy_pending > 0 && job.backend != super::super::CPU_LABEL {
        job.progress
            .phase("initialize validation GPU policy", policy_pending);
        Some(policy_inference::Service::start(
            job.net.clone(),
            job.cfg.clone(),
            job.backend,
            job.split.max_tiers,
            policy_pending,
        )?)
    } else {
        None
    };
    // Reborrow immutable job inputs for the worker lifetime instead of extending its borrow.
    let job = EvalJob {
        inference: service.as_ref().map(policy_inference::Service::client),
        ..job
    };
    let phase = validation_phase(&job);
    job.progress.phase(phase, tasks.len());
    let results = run_pending_cases(
        tasks,
        job.progress,
        |entry| job.split.entries[entry].design.tiers.len() as u64,
        |index, entry, weights, progress| {
            evaluate_pending_case(&job, journal.as_ref(), index, entry, weights, progress)
        },
    );
    let mut report = reduce(job.fidelity, job.passes, results)?;
    job.check_execution()?;
    report.distinct_entries = entries
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    report.distinct_families = job.split.distinct_families(entries);
    Ok(report)
}

/// The progress phase label of a validation job.
fn validation_phase(job: &EvalJob<'_>) -> &'static str {
    match job.backend {
        super::super::CUDA_LABEL if job.execution.is_some() => {
            "validation: CUDA policy/physics; host search control"
        }
        super::super::CUDA_LABEL => "validation: CUDA policy; CPU physics/search",
        super::super::GPU_LABEL => "validation: WGPU policy; CPU physics/search",
        _ => "validation: CPU policy/physics/search",
    }
}

/// Evaluates one pending validation case, restoring its journal records and committing the result.
fn evaluate_pending_case(
    job: &EvalJob<'_>,
    journal: Option<&recovery::Journal>,
    index: usize,
    entry: usize,
    weights: Option<ObjectiveWeights>,
    progress: &CaseProgress<'_>,
) -> DesignOutcome {
    progress.stage("initialize material on CPU");
    let parts = journal.map(|journal| journal.case(index, entry, weights));
    let references = journal
        .map(|journal| journal.reference_case(*job, entry, weights))
        .transpose()?;
    let result = job.evaluate_design_with_recovery(
        entry,
        weights,
        progress,
        parts.as_ref(),
        references.as_ref(),
    )?;
    job.check_backend()?;
    progress.result_completed();
    job.check_cancellation()?;
    if let Some(journal) = journal {
        progress.stage("commit completed validation case");
        journal.save(index, entry, weights, &result)?;
        progress.result_published();
    }
    Ok(result)
}

/// Completed cases occupy their original result slots, but never count as unfinished pool work.
/// Otherwise their zero-cost tasks wait behind pending cases and suppress spare-worker sharing.
fn run_pending_cases(
    tasks: Vec<(usize, Option<ObjectiveWeights>, Option<DesignResult>)>,
    progress: &TrainingProgress,
    cost: impl Fn(usize) -> u64,
    evaluate: impl Fn(usize, usize, Option<ObjectiveWeights>, &CaseProgress<'_>) -> DesignOutcome + Sync,
) -> Vec<DesignOutcome> {
    let mut results = Vec::with_capacity(tasks.len());
    let mut pending = Vec::new();
    for (index, (entry, weights, restored)) in tasks.into_iter().enumerate() {
        if let Some(mut result) = restored {
            if let DesignResult::Figures(figures) = &mut result {
                figures.case.oracle_reference_cached =
                    figures.oracle_final_score.is_some_and(f32::is_finite);
                figures.case.noise_reference_cached =
                    figures.case.noise_final_score.is_some_and(f32::is_finite);
                figures.case.references_cached =
                    figures.case.oracle_reference_cached || figures.case.noise_reference_cached;
            }
            results.push(Some(Ok(result)));
            let task = progress.validation_task(
                format!(
                    "case {} entry {entry}: restored completed validation case",
                    index + 1
                ),
                index + 1,
                entry,
            );
            task.update_validation(|case| {
                case.result_completed = true;
                case.result_durable = true;
            });
        } else {
            results.push(None);
            pending.push((index, entry, weights));
        }
    }
    let costs: Vec<_> = pending.iter().map(|(_, entry, _)| cost(*entry)).collect();
    let threads = pool::pass_threads(pending.len());
    let completed = pool::run_items_ranked(&mut pending, &costs, threads, |_, task, tail| {
        let (index, entry, weights) = task;
        let progress = CaseProgress {
            task: progress.validation_task(
                format!("case {} entry {entry}: initialize material", *index + 1),
                *index + 1,
                *entry,
            ),
            case: *index + 1,
            entry: *entry,
            tail,
        };
        let result = evaluate(*index, *entry, *weights, &progress);
        if result.is_ok() {
            progress.result_completed();
        }
        result
    });
    for ((index, _, _), result) in pending.into_iter().zip(completed) {
        results[index] = Some(result);
    }
    results
        .into_iter()
        .map(|result| result.expect("every validation case is restored or evaluated"))
        .collect()
}

/// Adds the readings of `v` to the running sums in `acc`.
fn add_optics(acc: &mut Optics, v: Optics) {
    acc.brilliance += v.brilliance;
    acc.windowing += v.windowing;
    acc.extinction += v.extinction;
    acc.yield_pct += v.yield_pct;
}

/// The sums in `o` divided by the design count `n`.
fn mean_optics(o: Optics, n: f32) -> Optics {
    Optics {
        brilliance: o.brilliance / n,
        windowing: o.windowing / n,
        extinction: o.extinction / n,
        yield_pct: o.yield_pct / n,
    }
}

/// Serial reduction in entry order: sums, failure count and the first failure (the first failing
/// entry), or the first hard error. The order is the entry order whatever the thread count, so
/// the sums round identically.
pub(super) fn reduce(
    fidelity: EvalFidelity,
    passes: EvalPasses,
    results: Vec<DesignOutcome>,
) -> Result<EvalReport, RunnerError> {
    let mut report = EvalReport {
        full_fidelity: fidelity == EvalFidelity::Full,
        ..EvalReport::default()
    };
    let (mut base_score, mut final_score) = (0.0f64, 0.0f64);
    let mut model = PairMean::default();
    let mut sampled = PairMean::default();
    let mut oracle = PairMean::default();
    let mut noise = PairMean::default();
    let (mut cached_oracles, mut cached_noise) = (0usize, 0usize);
    let (mut model_evaluations, mut model_steps) = (0usize, 0usize);
    let (mut base, mut fin) = (Optics::default(), Optics::default());
    for result in results {
        match result? {
            DesignResult::Failed(case) => {
                report.failed += 1;
                report
                    .first_failure
                    .get_or_insert_with(|| case.failure.clone().unwrap_or_default());
                report.cases.push(case);
            }
            DesignResult::Figures(f) => {
                report.designs += 1;
                if model.add(f.base_score, Some(f.final_score)) {
                    base_score += f64::from(f.base_score);
                    final_score += f64::from(f.final_score);
                }
                sampled.add(f.base_score, f.sampled_final_score);
                if oracle.add(f.base_score, f.oracle_final_score) {
                    cached_oracles += usize::from(f.case.oracle_reference_cached);
                }
                if noise.add(f.base_score, f.case.noise_final_score) {
                    cached_noise += usize::from(f.case.noise_reference_cached);
                }
                model_evaluations = model_evaluations
                    .checked_add(f.model_evaluations)
                    .ok_or_else(|| {
                        RunnerError::Data("validation evaluation count overflow".into())
                    })?;
                model_steps = model_steps
                    .checked_add(f.model_steps)
                    .ok_or_else(|| RunnerError::Data("validation step count overflow".into()))?;
                add_optics(&mut base, f.base);
                add_optics(&mut fin, f.fin);
                report.cases.push(f.case);
            }
        }
    }
    if report.designs > 0 {
        let n = report.designs as f32;
        if report.failed == 0 {
            report.mean_deployed_score = report
                .cases
                .iter()
                .try_fold(0.0f64, |sum, case| {
                    let before = case.deployment_base_score?;
                    let after = case.deployed_score?;
                    (before.is_finite() && after.is_finite() && after <= before)
                        .then(|| sum + f64::from(after))
                })
                .map(|sum| pleochroma::cast::f64_to_f32(sum / report.designs as f64));
        }
        report.mean_base_score =
            pleochroma::cast::f64_to_f32(base_score / model.count.max(1) as f64);
        report.mean_final_score =
            pleochroma::cast::f64_to_f32(final_score / model.count.max(1) as f64);
        report.mean_improvement = model.mean().unwrap_or_default();
        report.mean_improvement_sampled = sampled.mean().filter(|_| passes.sampled);
        report.mean_improvement_oracle = oracle
            .mean()
            .filter(|_| passes.oracle && oracle.count == report.designs);
        report.mean_improvement_noise = noise
            .mean()
            .filter(|_| passes.noise && noise.count == report.designs);
        report.oracle_cached =
            report.mean_improvement_oracle.is_some() && cached_oracles == report.designs;
        report.noise_cached =
            report.mean_improvement_noise.is_some() && cached_noise == report.designs;
        report.mean_evaluations_per_step = if model_steps == 0 {
            0.0
        } else {
            model_evaluations as f32 / model_steps as f32
        };
        report.base_optics = mean_optics(base, n);
        report.final_optics = mean_optics(fin, n);
    }
    report.mean_counts = Some(super::super::EvaluationMeanCounts {
        model: model.count,
        sampled: sampled.count,
        oracle: oracle.count,
        noise: noise.count,
    });
    Ok(report)
}

#[derive(Default)]
struct PairMean {
    sum: f64,
    correction: f64,
    count: usize,
}

impl PairMean {
    fn add(&mut self, before: f32, after: Option<f32>) -> bool {
        let Some(after) = after.filter(|score| before.is_finite() && score.is_finite()) else {
            return false;
        };
        let delta = f64::from(before) - f64::from(after);
        let sum = self.sum + delta;
        self.correction += if self.sum.abs() >= delta.abs() {
            (self.sum - sum) + delta
        } else {
            (delta - sum) + self.sum
        };
        self.sum = sum;
        self.count += 1;
        true
    }

    fn mean(&self) -> Option<f32> {
        (self.count > 0).then_some(pleochroma::cast::f64_to_f32(
            (self.sum + self.correction) / self.count as f64,
        ))
    }
}

#[cfg(test)]
#[path = "runner_eval_dispatch_tests.rs"]
mod tests;
