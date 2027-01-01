//! Recover and verify the shared case baseline, then certify host deployment endpoints.

use pleochroma_ai::{inference::InferenceConfig, model::InferenceScratch};
use pleochroma_cut_core::ObjectiveWeights;

use super::{
    CaseProgress, DeploymentEndpoint, DesignEntry, EnvKind, EvalCase, EvalFidelity, EvalJob, Pilot,
    Played, RunnerError, Target, build_env, deployment_endpoint, objective_fidelity, recovery,
};

impl EvalJob<'_> {
    pub(super) fn validation_env(
        &self,
        item: &DesignEntry,
        (target, weights, salted): (Option<&Target>, ObjectiveWeights, u64),
        case: &mut EvalCase,
        progress: &CaseProgress<'_>,
        (journal, references): (
            Option<&recovery::CaseJournal>,
            Option<&recovery::CaseJournal>,
        ),
    ) -> Result<Option<EnvKind>, RunnerError> {
        let baseline: Option<pleochroma_ai::env::recovery::EpisodeSnapshot> = journal
            .map(|journal| journal.load("baseline"))
            .transpose()?
            .flatten();
        let baseline = match baseline {
            Some(saved) => Some(saved),
            None => references
                .map(|journal| journal.load("baseline"))
                .transpose()?
                .flatten(),
        };
        let legacy = journal
            .or(references)
            .is_some_and(recovery::CaseJournal::legacy);
        if baseline
            .as_ref()
            .is_some_and(|saved| !legacy && !saved.has_complete_identity())
        {
            return Err(RunnerError::Data(
                "current validation baseline has no complete episode identity".into(),
            ));
        }
        progress.stage(if baseline.is_some() {
            "verify and restore validation baseline measurements"
        } else {
            "build environment and score baseline on selected physics backend"
        });
        let result = baseline.as_ref().map_or_else(
            || {
                build_env(
                    self.cfg,
                    &item.design,
                    target,
                    weights,
                    (Some(objective_fidelity(self.fidelity)), self.execution),
                    salted,
                    item.authored_material.as_ref(),
                )
            },
            |saved| {
                crate::runner::envs::build_eval_env_from_episode(
                    self.cfg,
                    &item.design,
                    target,
                    weights,
                    salted,
                    item.authored_material.as_ref(),
                    crate::runner::envs::EvalRecovery {
                        snapshot: saved,
                        fidelity: objective_fidelity(self.fidelity),
                        execution: self.execution,
                    },
                )
            },
        );
        self.check_execution()?;
        let env = match result {
            Ok(env) => env,
            Err(e) => {
                if baseline.is_some() {
                    // A stale/corrupt recovery record is an error, not a failed design that
                    // could quietly poison an otherwise valid validation cohort.
                    return Err(e.into());
                }
                case.failure = Some(format!("'{}': {e}", item.title));
                return Ok(None);
            }
        };
        let baseline = if let Some(saved) = baseline {
            saved
        } else {
            env.snapshot_episode()?
        };
        if let Some(journal) = journal {
            self.check_cancellation()?;
            journal.save("baseline", &baseline)?;
        }
        if let Some(references) = references {
            self.check_cancellation()?;
            references.save("baseline", &baseline)?;
        }
        Ok(Some(env))
    }

    pub(super) fn case_deployment_endpoint(
        &self,
        env: &EnvKind,
        (model, case): (&Played, &mut EvalCase),
        scratch: &mut InferenceScratch,
        progress: &CaseProgress<'_>,
        journal: Option<&recovery::CaseJournal>,
    ) -> Result<Option<DeploymentEndpoint>, RunnerError> {
        let endpoint = if let Some(saved) = journal
            .map(|j| j.load("deployment-endpoint"))
            .transpose()?
            .flatten()
        {
            saved
        } else {
            let config = self.deployment_config();
            let result = if self.needs_deployment_rollout(env, &config) {
                let mut cfg = self.cfg.clone();
                cfg.line_search.clone_from(&config.line_search);
                let mut deployed = match host_deployment_env(env, &config) {
                    Ok(env) => env,
                    Err(error) => {
                        case.failure = Some(format!(
                            "'{}': deployment baseline: {error}",
                            case.design_title
                        ));
                        return Ok(None);
                    }
                };
                let job = EvalJob {
                    cfg: &cfg,
                    backend: crate::runner::CPU_LABEL,
                    execution: None,
                    inference: None,
                    fidelity: EvalFidelity::Fast,
                    ..*self
                };
                let played =
                    job.play(&mut deployed, Pilot::Deployment, scratch, progress, journal)?;
                progress.stage("score Full endpoints and certify the deployed design");
                deployment_endpoint(&deployed, &played, config.report_fidelity)
            } else {
                progress.stage("score Full endpoints and certify the deployed design");
                deployment_endpoint(env, model, config.report_fidelity)
            };
            match result {
                Ok(endpoint) => {
                    if let Some(journal) = journal {
                        journal.save("deployment-endpoint", &endpoint)?;
                    }
                    endpoint
                }
                Err(error) => {
                    case.failure = Some(format!(
                        "'{}': deployment endpoint: {error}",
                        case.design_title
                    ));
                    return Ok(None);
                }
            }
        };
        Ok(Some(endpoint))
    }
}

/// Keep the exact case (including its measured probe scale) while rebuilding the base stone
/// under the same host geometry, optics and horizon used by checkpoint inference.
fn host_deployment_env(
    source: &EnvKind,
    defaults: &InferenceConfig,
) -> Result<EnvKind, RunnerError> {
    use pleochroma_ai::env::{OptimizerEnv, OptimizerEnvConfig, RetargetEnv, RetargetEnvConfig};
    Ok(match source {
        EnvKind::Optimizer(env) => EnvKind::Optimizer(Box::new(OptimizerEnv::new(
            env.base_design().clone(),
            OptimizerEnvConfig {
                max_steps: defaults.steps,
                max_step_deg: defaults.max_step_deg,
                fidelity: defaults.rollout_fidelity,
                ..env.config().clone()
            },
        )?)),
        EnvKind::Retarget(env) => EnvKind::Retarget(Box::new(RetargetEnv::new(
            env.base_design().clone(),
            RetargetEnvConfig {
                max_steps: defaults.steps,
                max_step_deg: defaults.max_step_deg,
                fidelity: defaults.rollout_fidelity,
                ..env.config().clone()
            },
        )?)),
    })
}
