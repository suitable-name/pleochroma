//! Checkpoint admission and optimizer mode compatibility.

use super::{tests::fast_config, *};
use crate::{
    env::OBS_LAYOUT_VERSION,
    model::{ModelTier, WeightError},
};
use std::path::PathBuf;

fn checkpoint_of(mode: TrainingMode) -> Checkpoint {
    let tier = ModelTier::Small;
    Checkpoint::new(
        mode,
        tier,
        OBS_LAYOUT_VERSION,
        16,
        0,
        0,
        tier.init_network(2),
    )
}

#[test]
fn probe_displacement_survives_in_memory_and_file_loading() {
    let checkpoint = checkpoint_of(TrainingMode::Optimizer).with_probe_scale_deg(0.03125);
    let direct =
        RlOptimizerModel::from_checkpoint(checkpoint.clone(), InferenceConfig::optimizer())
            .unwrap();
    let path = checkpoint_file(TrainingMode::Optimizer, "probe-displacement");
    checkpoint.save(&path).unwrap();
    let loaded = RlOptimizerModel::load(&path, InferenceConfig::optimizer()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(direct.config().probe_scale_deg, Some(0.03125));
    assert_eq!(direct.config(), loaded.config());
}

/// Writes a checkpoint of `mode` to a file of its own in the temp directory.
fn checkpoint_file(mode: TrainingMode, name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "pleochroma-ai-{}-optimizer-{name}.json",
        std::process::id()
    ));
    checkpoint_of(mode)
        .save(&path)
        .expect("the checkpoint is written");
    path
}

#[test]
fn only_an_optimizer_checkpoint_serves_the_optimizer() {
    let model =
        RlOptimizerModel::from_checkpoint(checkpoint_of(TrainingMode::Optimizer), fast_config())
            .expect("an optimizer checkpoint serves the optimizer");
    assert_eq!(model.config(), &fast_config());
    // Checkpoints are task-specific: a retarget model is refused by its mode.
    assert!(matches!(
        RlOptimizerModel::from_checkpoint(checkpoint_of(TrainingMode::Retarget), fast_config()),
        Err(InferenceError::Weights(WeightError::ModeMismatch {
            expected: TrainingMode::Optimizer,
            got: TrainingMode::Retarget,
        }))
    ));
}

#[test]
fn a_damaged_checkpoint_is_still_refused_whatever_its_mode() {
    let damaged = |mode: TrainingMode| {
        let mut checkpoint = checkpoint_of(mode);
        checkpoint.network.tier_proj.weights.pop();
        checkpoint
    };
    assert!(matches!(
        RlOptimizerModel::from_checkpoint(damaged(TrainingMode::Optimizer), fast_config()),
        Err(InferenceError::Weights(
            WeightError::DimensionMismatch { .. }
        ))
    ));
    // The mode is checked before the network: a damaged retarget checkpoint is refused for
    // its mode, and never reaches the optimizer.
    assert!(matches!(
        RlOptimizerModel::from_checkpoint(damaged(TrainingMode::Retarget), fast_config()),
        Err(InferenceError::Weights(WeightError::ModeMismatch { .. }))
    ));
}

#[test]
fn loading_a_file_follows_the_same_mode_rule() {
    let optimizer = checkpoint_file(TrainingMode::Optimizer, "optimizer-file");
    let retarget = checkpoint_file(TrainingMode::Retarget, "retarget-file");
    let from_optimizer = RlOptimizerModel::load(&optimizer, fast_config());
    let from_retarget = RlOptimizerModel::load(&retarget, fast_config());
    let _ = std::fs::remove_file(&optimizer);
    let _ = std::fs::remove_file(&retarget);
    assert!(from_optimizer.is_ok());
    assert!(matches!(
        from_retarget,
        Err(InferenceError::Weights(WeightError::ModeMismatch { .. }))
    ));
}
