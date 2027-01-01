//! Stage both device model owners before installing an iteration boundary.

use std::path::Path;

use super::{
    super::{BuildArgs, BurnTrainer, Updater, build_trainer, device_of_label},
    RunnerError, RunnerState, TrainingRunner,
};

impl TrainingRunner {
    pub(super) fn stage_recovery_models(
        &self,
        directory: &Path,
        state: &RunnerState,
    ) -> Result<(Updater, BurnTrainer, bool), RunnerError> {
        let device = device_of_label(self.device_label);
        let rollout_trainer = {
            let _task = self.progress.task("prepare saved rollout weights".into());
            let (mut staged, _, _) = build_trainer(
                &self.cfg.ppo,
                self.cfg.tier,
                self.split.max_tiers,
                device,
                self.cfg.seed,
            )?;
            staged.load_weights(&state.rollout_network)?;
            staged
        };
        let _task = self
            .progress
            .task("validate saved optimizer and training model".into());
        let (updater, built) = Updater::spawn(BuildArgs {
            ppo: self.cfg.ppo.clone(),
            tier: self.cfg.tier,
            max_tiers: self.split.max_tiers,
            device,
            seed: self.cfg.seed,
            net: state.network.clone(),
        })?;
        if built.label != self.device_label {
            return Err(RunnerError::Data(
                "recovery updater resolved to a different device".into(),
            ));
        }
        updater.restore_training_state(directory)?;
        let (config, ambiguous_decay) = updater.recovery_config()?;
        if config != self.cfg.ppo {
            return Err(RunnerError::Data(
                "optimizer PPO settings differ from the saved runner configuration".into(),
            ));
        }
        let restored = updater.export_weights()?;
        if restored != state.network {
            return Err(RunnerError::Data(
                "optimizer weights differ from the saved runner network".into(),
            ));
        }
        Ok((updater, rollout_trainer, ambiguous_decay))
    }
}
