//! Evidence that profiling covered completed training, updates and validation.

use std::path::Path;

use crate::stats::observations::RunTelemetry;
use serde::{Deserialize, Serialize};

use super::{
    Result,
    args::Config,
    capture::{Manifest, State},
    files,
};

#[derive(Deserialize)]
struct Stats {
    total_iterations: usize,
    total_steps: usize,
    device: String,
    mode: String,
    algo: String,
    metrics_history: Vec<Metric>,
    #[serde(default)]
    telemetry: Option<RunTelemetry>,
}

#[derive(Deserialize)]
struct Metric {
    val_designs: usize,
    val_deployed_score: Option<f64>,
    validation_identity: Option<crate::stats::observations::EvaluationIdentity>,
}

#[derive(Deserialize)]
struct Progress {
    status: String,
}

#[derive(Serialize)]
pub(super) struct Completed {
    iterations: usize,
    steps: usize,
    backend: String,
    validation_designs: usize,
    imitation_action_samples: usize,
    optimizer_steps: u64,
}

pub(super) fn complete(
    directory: &Path,
    config: &Config,
    mode: &str,
    algorithm: &str,
) -> Result<Completed> {
    let stats: Stats = files::read_json(&directory.join("run.json"))?;
    let manifest: Manifest = files::read_json(&directory.join("run.latest.json"))?;
    manifest.validate()?;
    let root = directory.join("run.run");
    files::regular_directory(&root)?;
    let generation = root.join(&manifest.generation);
    files::regular_directory(&generation)?;
    let resume: State = files::read_json(&generation.join("resume.json"))?;
    let progress: Progress = files::read_json(&directory.join("run.json.progress.json"))?;
    if stats.total_iterations != config.iterations
        || stats.total_steps != config.iterations * config.batch_size
        || manifest.iteration != config.iterations
        || resume.iteration != config.iterations
        || resume.phase != "Complete"
        || progress.status != "completed"
    {
        return Err("training did not complete its requested profiling work".into());
    }
    if stats.device != config.device.label()
        || stats.mode.to_lowercase() != mode
        || stats.algo != algorithm
    {
        return Err("actual training configuration differs from the profiling request".into());
    }
    let last = stats
        .metrics_history
        .last()
        .ok_or("missing iteration metrics")?;
    if last.val_designs == 0
        || last
            .val_deployed_score
            .is_none_or(|score| !score.is_finite())
        || last
            .validation_identity
            .as_ref()
            .is_none_or(|identity| identity.iteration != config.iterations)
    {
        return Err("no completed held-out validation; use a larger profiling corpus".into());
    }
    let telemetry = stats
        .telemetry
        .as_ref()
        .filter(|telemetry| telemetry.valid(algorithm, stats.total_iterations))
        .ok_or("missing or invalid optimizer observations")?;
    let (optimizer_steps, imitation_action_samples) = optimizer_evidence(telemetry, algorithm)?;
    files::regular_file(&directory.join("run.ckpt.json"))?;
    Ok(Completed {
        iterations: stats.total_iterations,
        steps: stats.total_steps,
        backend: stats.device,
        validation_designs: last.val_designs,
        imitation_action_samples,
        optimizer_steps,
    })
}

fn optimizer_evidence(telemetry: &RunTelemetry, algorithm: &str) -> Result<(u64, usize)> {
    let optimizer_steps = telemetry
        .updates
        .iter()
        .try_fold(0_u64, |total, update| total.checked_add(update.applied()))
        .ok_or("optimizer step count overflow")?;
    if optimizer_steps == 0 {
        return Err("profiling did not exercise a committed Adam step".into());
    }
    let action_samples = telemetry
        .updates
        .iter()
        .filter(|update| update.applied() > 0)
        .filter_map(|update| update.imitation.as_ref())
        .map(|metrics| metrics.applied_action_samples)
        .max()
        .unwrap_or_default();
    if algorithm == "imitation" && action_samples == 0 {
        return Err("no action supervision in a committed imitation step".into());
    }
    Ok((optimizer_steps, action_samples))
}

#[cfg(test)]
mod tests {
    use super::{super::args::Device, *};
    use crate::stats::observations::{UpdateBoundary, UpdateEvent};

    #[test]
    fn profiling_rejects_a_ppo_refusal_with_no_committed_adam_step() {
        let mut telemetry = RunTelemetry::new();
        telemetry.updates.push(UpdateEvent {
            rollout: 0,
            boundary: UpdateBoundary::Iteration,
            received_after_iteration: 0,
            adam_before: 0,
            adam_generation: 0,
            adam_after: 0,
            host_secs: 1.0,
            weight_export_secs: 0.0,
            ppo: Some(pleochroma_ai::training::TrainingMetrics {
                attempted_minibatches: 1,
                refused_minibatches: 1,
                early_stopped: true,
                refused_kl: Some(1.0),
                ..Default::default()
            }),
            imitation: None,
        });
        assert!(optimizer_evidence(&telemetry, "ppo").is_err());
        let update = telemetry.updates.last_mut().unwrap();
        update.adam_after = 1;
        let metrics = update.ppo.as_mut().unwrap();
        metrics.attempted_minibatches += 1;
        metrics.applied_minibatches = 1;
        assert_eq!(optimizer_evidence(&telemetry, "ppo").unwrap(), (1, 0));
    }

    use serde_json::json;

    fn complete_telemetry(algorithm: &str) -> RunTelemetry {
        let mut telemetry = RunTelemetry::new();
        telemetry.updates.push(UpdateEvent {
            rollout: 0,
            boundary: UpdateBoundary::Iteration,
            received_after_iteration: 1,
            adam_before: 0,
            adam_generation: 0,
            adam_after: 1,
            host_secs: 1.0,
            weight_export_secs: 0.0,
            ppo: (algorithm == "ppo").then(|| pleochroma_ai::training::TrainingMetrics {
                attempted_minibatches: 1,
                applied_minibatches: 1,
                ..pleochroma_ai::training::TrainingMetrics::default()
            }),
            imitation: (algorithm == "imitation").then(|| {
                pleochroma_ai::training::ImitationMetrics {
                    updates: 1,
                    attempted_minibatches: 1,
                    applied_action_samples: 3,
                    ..pleochroma_ai::training::ImitationMetrics::default()
                }
            }),
        });
        telemetry
    }

    fn write_json(path: &Path, value: &serde_json::Value) {
        std::fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
    }

    fn edit_json(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        change(&mut value);
        write_json(path, &value);
    }

    fn manifest_files() -> serde_json::Value {
        let mut files = serde_json::Map::new();
        for name in [
            "resume.json",
            "model.ckpt.json",
            "runner-state.mpk",
            "replay.mpk",
            "trainer.json",
            "trainer-model.bpk",
            "trainer-optimizer.bpk",
        ] {
            files.insert(name.to_owned(), json!({"bytes": 1}));
        }
        serde_json::Value::Object(files)
    }

    /// Writes a complete profiling case tree for `algorithm` and returns its configuration.
    fn fixture(directory: &Path, algorithm: &str) -> Config {
        let config = Config {
            device: Device::Cpu,
            ..Config::default()
        };
        let total = config.iterations;
        let identity = crate::stats::observations::EvaluationIdentity {
            iteration: total,
            installed_adam_steps: Some(1),
            adam_generation: 0,
            configuration: "configuration".into(),
            diagnostic_configuration: "diagnostic".into(),
            requested_designs: config.validation_designs,
            weights: "digest".into(),
            host_secs: 1.0,
        };
        let generation = directory.join("run.run").join("generation-1");
        std::fs::create_dir_all(&generation).unwrap();
        write_json(
            &directory.join("run.json"),
            &json!({
                "total_iterations": total,
                "total_steps": total * config.batch_size,
                "device": config.device.label(),
                "mode": "Retarget",
                "algo": algorithm,
                "metrics_history": [{
                    "val_designs": 1,
                    "val_deployed_score": 1.5,
                    "validation_identity": identity,
                }],
                "telemetry": complete_telemetry(algorithm),
            }),
        );
        write_json(
            &directory.join("run.latest.json"),
            &json!({
                "schema": 1,
                "iteration": total,
                "generation": "generation-1",
                "files": manifest_files(),
            }),
        );
        write_json(
            &generation.join("resume.json"),
            &json!({"iteration": total, "phase": "Complete"}),
        );
        write_json(
            &directory.join("run.json.progress.json"),
            &json!({"status": "completed"}),
        );
        std::fs::write(directory.join("run.ckpt.json"), b"{}").unwrap();
        config
    }

    fn refusal(directory: &Path, config: &Config, mode: &str, algorithm: &str) -> String {
        complete(directory, config, mode, algorithm)
            .err()
            .expect("the profile must be refused")
            .to_string()
    }

    /// MET-03: profile completion requires the durable manifest, completed progress and a
    /// certified final validation, with committed Adam steps of the requested algorithm.
    #[test]
    fn complete_accepts_a_complete_run_and_refuses_each_missing_evidence() {
        for algorithm in ["imitation", "ppo"] {
            let temporary = tempfile::tempdir().unwrap();
            let config = fixture(temporary.path(), algorithm);
            let completed = complete(temporary.path(), &config, "retarget", algorithm).unwrap();
            assert_eq!(completed.iterations, config.iterations);
            assert_eq!(completed.steps, config.iterations * config.batch_size);
            assert_eq!(completed.backend, config.device.label());
            assert_eq!(completed.validation_designs, 1);
            assert_eq!(completed.optimizer_steps, 1);
            assert_eq!(
                completed.imitation_action_samples,
                usize::from(algorithm == "imitation") * 3
            );
        }

        // Resume phase not Complete and progress not completed.
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        edit_json(
            &temporary
                .path()
                .join("run.run")
                .join("generation-1")
                .join("resume.json"),
            |value| {
                value["phase"] = json!("Training");
            },
        );
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "imitation"),
            "training did not complete its requested profiling work"
        );
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        edit_json(&temporary.path().join("run.json.progress.json"), |value| {
            value["status"] = json!("failed");
        });
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "imitation"),
            "training did not complete its requested profiling work"
        );
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        edit_json(&temporary.path().join("run.json"), |value| {
            value["total_steps"] = json!(1);
        });
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "imitation"),
            "training did not complete its requested profiling work"
        );

        // Manifest validation and the checkpoint artifact.
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        edit_json(&temporary.path().join("run.latest.json"), |value| {
            value["schema"] = json!(2);
        });
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "imitation"),
            "Unsupported recovery manifest; update the profiling workload"
        );
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        std::fs::remove_file(temporary.path().join("run.ckpt.json")).unwrap();
        assert!(complete(temporary.path(), &config, "retarget", "imitation").is_err());

        final_validation_evidence_is_required();

        // Configuration identity and missing or invalid optimizer observations.
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        edit_json(&temporary.path().join("run.json"), |value| {
            value["algo"] = json!("ppo");
        });
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "imitation"),
            "actual training configuration differs from the profiling request"
        );
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        edit_json(&temporary.path().join("run.json"), |value| {
            value["telemetry"] = serde_json::Value::Null;
        });
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "imitation"),
            "missing or invalid optimizer observations"
        );

        noop_workloads_are_refused();
    }

    fn final_validation_evidence_is_required() {
        // Final validation evidence.
        let invalid_validations: [fn(&mut serde_json::Value); 3] = [
            |value| value["val_designs"] = json!(0),
            |value| value["val_deployed_score"] = serde_json::Value::Null,
            |value| value["validation_identity"]["iteration"] = json!(1),
        ];
        for change in invalid_validations {
            let temporary = tempfile::tempdir().unwrap();
            let config = fixture(temporary.path(), "imitation");
            edit_json(&temporary.path().join("run.json"), |value| {
                change(&mut value["metrics_history"][0]);
            });
            assert_eq!(
                refusal(temporary.path(), &config, "retarget", "imitation"),
                "no completed held-out validation; use a larger profiling corpus"
            );
        }
    }

    fn noop_workloads_are_refused() {
        // No-op workloads: a refusal-only PPO round and an imitation step without action rows.
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "ppo");
        let refusal_only = {
            let mut telemetry = RunTelemetry::new();
            telemetry.updates.push(UpdateEvent {
                rollout: 0,
                boundary: UpdateBoundary::Iteration,
                received_after_iteration: 1,
                adam_before: 0,
                adam_generation: 0,
                adam_after: 0,
                host_secs: 1.0,
                weight_export_secs: 0.0,
                ppo: Some(pleochroma_ai::training::TrainingMetrics {
                    attempted_minibatches: 1,
                    refused_minibatches: 1,
                    refused_kl: Some(1.0),
                    early_stopped: true,
                    ..pleochroma_ai::training::TrainingMetrics::default()
                }),
                imitation: None,
            });
            telemetry
        };
        edit_json(&temporary.path().join("run.json"), |value| {
            value["telemetry"] = serde_json::to_value(&refusal_only).unwrap();
        });
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "ppo"),
            "profiling did not exercise a committed Adam step"
        );
        let temporary = tempfile::tempdir().unwrap();
        let config = fixture(temporary.path(), "imitation");
        edit_json(&temporary.path().join("run.json"), |value| {
            value["telemetry"]["updates"][0]["imitation"]["applied_action_samples"] = json!(0);
        });
        assert_eq!(
            refusal(temporary.path(), &config, "retarget", "imitation"),
            "no action supervision in a committed imitation step"
        );
    }
}
