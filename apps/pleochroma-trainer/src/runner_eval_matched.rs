//! Sampled train and validation diagnostics. Neither cohort is scored for model selection.

use super::{
    CaseProgress, EnvKind, EvalFidelity, EvalJob, InferenceScratch, OracleKey, Pilot, Prng,
    RunnerError, build_env, draw_weights, pick_target, policy_inference, pool,
};
use crate::{
    runner::{Algorithm, CPU_LABEL, MIN_GAP_DESIGNS, config::training_fidelity},
    stats::matched::{FamilySample, MatchedContract, MatchedDiagnostic, MatchedPair},
};
use pleochroma_ai::env::{EnvError, design_source_material, recovery::resolved_material_identity};
use pleochroma_cut_core::{ResolvedMaterial, optimize::ObjectiveFidelity};
use std::collections::BTreeMap;

pub(in crate::runner) fn matched_diagnostics(
    job: EvalJob<'_>,
    count: usize,
    model: &str,
) -> Result<MatchedDiagnostic, RunnerError> {
    let split = job.split;
    let train = families(job, &split.train);
    let held_out = families(job, &split.val);
    let available_train = train.len();
    let available_held_out = held_out.len();
    let eligible = stratified_pairs(job, train, held_out)?;
    let mut pairs: Vec<_> = eligible
        .into_iter()
        .take(count)
        .enumerate()
        .map(|(index, (train, held_out))| {
            let seed = job.seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            MatchedPair {
                seed,
                train,
                held_out,
                difference: None,
            }
        })
        .collect();
    let n = pairs.len();
    if n < MIN_GAP_DESIGNS {
        return Ok(summarize(model, pairs, available_train, available_held_out));
    }
    let costs: Vec<_> = pairs
        .iter()
        .map(|pair| {
            let tiers = |entry: usize| split.entries[entry].design.tiers.len() as u64;
            tiers(pair.train.entry) + tiers(pair.held_out.entry)
        })
        .collect();
    job.progress.phase(
        "sample matched train and held-out diagnostic cohorts",
        n * 2,
    );
    let service = (job.backend != CPU_LABEL)
        .then(|| {
            policy_inference::Service::start(
                job.net.clone(),
                job.cfg.clone(),
                job.backend,
                split.max_tiers,
                n * 2,
            )
        })
        .transpose()?;
    let job = EvalJob {
        inference: service.as_ref().map(policy_inference::Service::client),
        ..job
    };
    let results = pool::run_items_ranked(
        &mut pairs,
        &costs,
        pool::pass_threads(n),
        |index, pair, tail| {
            for sample in [&mut pair.train, &mut pair.held_out] {
                let entry = sample.entry;
                let progress = CaseProgress {
                    task: job.progress.validation_task(
                        format!("diagnostic family {}", sample.family),
                        index + 1,
                        entry,
                    ),
                    case: index + 1,
                    entry,
                    tail,
                };
                job.sample_matched(model, pair.seed, sample, &progress)?;
                progress.result_completed();
            }
            Ok::<(), RunnerError>(())
        },
    );
    for result in results {
        result?;
    }
    job.check_execution()?;
    Ok(summarize(model, pairs, available_train, available_held_out))
}

fn summarize(
    model: &str,
    pairs: Vec<MatchedPair>,
    train: usize,
    held_out: usize,
) -> MatchedDiagnostic {
    let mut report = MatchedDiagnostic::reduce(model.to_owned(), pairs);
    report.available_train = train;
    report.available_held_out = held_out;
    report
}

fn stratified_pairs(
    job: EvalJob<'_>,
    train: Vec<FamilySample>,
    held_out: Vec<FamilySample>,
) -> Result<Vec<(FamilySample, FamilySample)>, RunnerError> {
    use std::collections::VecDeque;
    let stratum = |sample: &FamilySample| -> Result<_, RunnerError> {
        let item = &job.split.entries[sample.entry];
        let (authored, material) = if let Some(material) = &item.authored_material {
            (true, resolved_material_identity(material)?)
        } else {
            (
                false,
                resolved_material_identity(&design_source_material(&item.design))?,
            )
        };
        Ok((authored, material))
    };
    let mut right = BTreeMap::<_, VecDeque<_>>::new();
    for sample in held_out {
        right
            .entry(stratum(&sample)?)
            .or_default()
            .push_back(sample);
    }
    let mut pairs = Vec::new();
    for sample in train {
        let key = stratum(&sample)?;
        if let Some(other) = right.get_mut(&key).and_then(VecDeque::pop_front) {
            pairs.push((sample, other));
        }
    }
    Ok(pairs)
}

/// One representative and one episode per family, ordered by a seeded sampling priority.
fn families(job: EvalJob<'_>, entries: &[usize]) -> Vec<FamilySample> {
    let priority =
        |id: u64| crate::hash::fnv1a64(job.seed.to_le_bytes().into_iter().chain(id.to_le_bytes()));
    let mut by_family = BTreeMap::<i64, usize>::new();
    for &entry in entries {
        let family = job.split.family_by_entry()[entry];
        by_family
            .entry(family)
            .and_modify(|previous| {
                if priority(entry as u64) < priority(*previous as u64) {
                    *previous = entry;
                }
            })
            .or_insert(entry);
    }
    let mut representatives: Vec<_> = by_family
        .into_iter()
        .map(|(family, entry)| FamilySample {
            family,
            entry,
            contract: None,
            drop: None,
            steps: 0,
            evaluations: 0,
            failure: None,
        })
        .collect();
    representatives
        .sort_unstable_by_key(|sample| (priority(sample.family.cast_unsigned()), sample.family));
    representatives
}

fn diagnostic_material_identity(
    material: &ResolvedMaterial,
    observed: &impl serde::Serialize,
    role: &str,
) -> Result<String, RunnerError> {
    let observed = serde_json::to_vec(observed).map_err(|error| {
        RunnerError::Data(format!(
            "cannot identify diagnostic {role} material: {error}"
        ))
    })?;
    Ok(format!(
        "{}:{:016x}",
        resolved_material_identity(material)?,
        crate::hash::fnv1a64(observed)
    ))
}

fn play_diagnostic_sample(
    job: &EvalJob<'_>,
    env: &mut EnvKind,
    sample: &mut FamilySample,
    seed: u64,
    explore_std: Option<f32>,
    stall_limit: usize,
    progress: &CaseProgress<'_>,
) -> Result<(), RunnerError> {
    let pilot = Pilot::DiagnosticSample {
        rng: Prng::new(seed),
        explore_std,
        stall_limit,
    };
    let played = job.play(env, pilot, &mut InferenceScratch::default(), progress, None)?;
    sample.steps = played.steps;
    sample.evaluations = played.evaluations;
    let (before, after) = (env.base_score(), env.current_score());
    if before.is_finite() && after.is_finite() {
        sample.drop = Some(f64::from(before) - f64::from(after));
    } else {
        sample.failure = Some("nonfinite sampled score pair".into());
    }
    Ok(())
}

impl EvalJob<'_> {
    fn sample_matched(
        &self,
        model: &str,
        seed: u64,
        sample: &mut FamilySample,
        progress: &CaseProgress<'_>,
    ) -> Result<(), RunnerError> {
        self.check_execution()?;
        let item = &self.split.entries[sample.entry];
        let target = pick_target(
            self.cfg,
            seed,
            &item.design,
            item.authored_material.as_ref(),
        )?;
        let weights = draw_weights(self.cfg.objectives, seed);
        let fidelity = training_fidelity(self.cfg, seed);
        let mut env = match build_env(
            self.cfg,
            &item.design,
            target.as_ref(),
            weights,
            (Some(fidelity), self.execution),
            seed,
            item.authored_material.as_ref(),
        ) {
            Ok(env) => env,
            Err(error @ (EnvError::Cancelled | EnvError::InvalidConfig(_))) => {
                return Err(error.into());
            }
            Err(error) => {
                sample.failure = Some(error.to_string());
                return Ok(());
            }
        };
        let eval_fidelity = match fidelity {
            ObjectiveFidelity::Fast => EvalFidelity::Fast,
            ObjectiveFidelity::Full => EvalFidelity::Full,
        };
        let job = EvalJob {
            seed,
            fidelity: eval_fidelity,
            ..*self
        };
        let explore_std = job.explore_std();
        let stall_limit = if self.cfg.algo == Algorithm::Imitation {
            self.cfg.max_rejected_steps
        } else {
            0
        };
        let source = env.source_material();
        let (horizon, target, lighting, shape_target) = match &env {
            EnvKind::Optimizer(env) => {
                let config = env.config();
                (
                    config.max_steps,
                    source,
                    &config.lighting,
                    &config.shape_target,
                )
            }
            EnvKind::Retarget(env) => {
                let config = env.config();
                (
                    config.max_steps,
                    &config.target_material,
                    &config.lighting,
                    &config.shape_target,
                )
            }
        };
        let environment = OracleKey::new(self.cfg, &[], seed, env.max_step_deg())
            .with_environment(self.execution.is_some());
        let baseline = env.build_observation();
        let source_material =
            diagnostic_material_identity(source, &baseline.global.source_material, "source")?;
        let target_material =
            diagnostic_material_identity(target, &baseline.global.target_material, "target")?;
        sample.contract = Some(MatchedContract {
            weights: model.to_owned(),
            policy: format!("{}:{}:{explore_std:?}", self.backend, self.cfg.algo),
            horizon,
            stall_limit,
            fidelity: format!("{fidelity:?}"),
            environment: format!("{environment:?}"),
            source_material,
            target_material,
            lighting: format!("{lighting:?}"),
            shape_target: format!("{shape_target:?}"),
            objective_weights: format!("{weights:?}"),
        });
        play_diagnostic_sample(
            &job,
            &mut env,
            sample,
            seed,
            explore_std,
            stall_limit,
            progress,
        )?;
        Ok(())
    }
}
