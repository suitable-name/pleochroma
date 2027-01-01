//! Admit an ownership-complete update only while the caller still wants work.

use super::{OwnedImitationBatch, RunnerError, TrainingRunner, UpdateJob};
use crate::{
    runner::{Algorithm, imitation::LabelledSample},
    stats::observations::Phase,
};

impl TrainingRunner {
    /// Hold only one immutable replay read lease. A received result belongs to its original
    /// installation boundary even when replay needs it to finish early.
    pub(in crate::runner) fn admit_replay_row(
        &mut self,
        sample: LabelledSample,
    ) -> Result<(), RunnerError> {
        if self.aggregate.is_pinned() {
            let started = Phase::Wait.start();
            let _task = self.progress.task("wait for the replay read lease".into());
            self.updater.finish_replay_read(started);
            self.stats.telemetry.phase(Phase::Wait, started);
        }
        self.aggregate.push(sample)
    }

    /// Wait for previously owned work, then queue a complete batch at the next safe boundary.
    /// The caller retains the rollout's completed steps when this returns `None`.
    pub(in crate::runner) fn update_step(
        &mut self,
        iteration: usize,
        keep_going: &mut dyn FnMut() -> bool,
    ) -> Result<Option<f32>, RunnerError> {
        let prior_ppo = (self.stats.reward_scale, self.stats.explained_variance);
        let waited = self.install_pending()?;
        let job = match self.cfg.algo {
            Algorithm::Imitation => self.imitation_job(iteration),
            Algorithm::Ppo => self.ppo_job(),
        };
        let queue = job.and_then(|job| {
            self.check_cancellation()?;
            Ok(keep_going().then_some(job))
        });
        if !matches!(queue, Ok(Some(_))) && self.cfg.algo == Algorithm::Ppo {
            (self.stats.reward_scale, self.stats.explained_variance) = prior_ppo;
        }
        let Some(job) = queue? else {
            return Ok(None);
        };
        self.progress.phase("queue update", 0);
        let queue_started = Phase::Queue.start();
        self.updater.start(iteration, job)?;
        self.stats.telemetry.phase(Phase::Queue, queue_started);
        if self.cfg.algo == Algorithm::Ppo {
            return Ok(Some(waited + self.install_pending()?));
        }
        Ok(Some(waited))
    }

    fn imitation_job(&mut self, iteration: usize) -> Result<UpdateJob, RunnerError> {
        self.progress.phase("replay snapshot", 0);
        let started = Phase::Snapshot.start();
        let config = self.cfg.imitation.clone();
        let row_budget = (config.updates_per_round > 0).then(|| {
            config
                .updates_per_round
                .saturating_mul(config.mini_batch_size)
        });
        let seed = self.cfg.seed ^ (iteration as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let batch = OwnedImitationBatch::snapshot(&self.aggregate, seed, row_budget)?;
        self.stats.telemetry.phase(Phase::Snapshot, started);
        Ok(UpdateJob::Imitation { batch, config })
    }
}
