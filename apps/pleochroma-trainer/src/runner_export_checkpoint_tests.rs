//! Weight acceptance through the fresh-run entry point used by the CLI.

use pleochroma_ai::model::{ModelTier, WeightError};

use super::*;
use crate::{dataset::DatasetSplit, runner::slot_tests::cpu_config};

const MODES: [TrainingMode; 2] = [TrainingMode::Optimizer, TrainingMode::Retarget];

fn cpu_runner(mode: TrainingMode) -> TrainingRunner {
    let mut config = cpu_config();
    config.mode = mode;
    TrainingRunner::new(config, DatasetSplit::fixture()).unwrap()
}

fn exported(mode: TrainingMode, tier: ModelTier) -> Checkpoint {
    Checkpoint::new(
        mode,
        tier,
        OBS_LAYOUT_VERSION,
        24,
        19,
        812,
        tier.init_network(71),
    )
}

#[test]
fn cli_warm_start_accepts_only_matching_checkpoint_modes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("weights.json");
    for checkpoint_mode in MODES {
        let checkpoint = exported(checkpoint_mode, ModelTier::Small);
        checkpoint.save(&path).unwrap();
        for run_mode in MODES {
            let mut runner = cpu_runner(run_mode);
            let before = runner.checkpoint();
            let result = runner.warm_start_checkpoint(&path);
            if run_mode == checkpoint_mode {
                result.unwrap();
                assert_eq!(runner.checkpoint().network, checkpoint.network);
                assert_eq!(runner.checkpoint().iteration, 0);
                assert_eq!(
                    runner.weight_source.as_ref().unwrap().iteration,
                    checkpoint.iteration
                );
            } else {
                assert!(matches!(
                    result,
                    Err(RunnerError::Weights(WeightError::ModeMismatch { expected, got }))
                        if expected == run_mode && got == checkpoint_mode
                ));
                assert_eq!(runner.checkpoint(), before);
                assert!(runner.weight_source.is_none());
            }
        }
    }
}

#[test]
fn cli_warm_start_checks_schema_layout_size_and_payload() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("invalid.json");
    let mut runner = cpu_runner(TrainingMode::Optimizer);
    let before = runner.checkpoint();
    let valid = exported(TrainingMode::Optimizer, ModelTier::Small);
    let mut schema = valid.clone();
    schema.schema_version += 1;
    let mut layout = valid.clone();
    layout.obs_layout_version += 1;
    let mut payload = valid;
    payload.max_tiers = 0;
    for (checkpoint, reason) in [
        (schema, "unsupported checkpoint schema version"),
        (layout, "checkpoint observation layout version"),
        (
            exported(TrainingMode::Optimizer, ModelTier::Medium),
            "checkpoint is for model tier",
        ),
        (payload, "checkpoint max_tiers must be"),
    ] {
        std::fs::write(&path, serde_json::to_vec(&checkpoint).unwrap()).unwrap();
        let error = runner.warm_start_checkpoint(&path).unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
        assert_eq!(runner.checkpoint(), before);
        assert!(runner.weight_source.is_none());
    }
}
