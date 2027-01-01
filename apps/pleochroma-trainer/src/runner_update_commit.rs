//! Installs synchronization results and records their original update identity.

use std::time::Instant;

use super::{InstalledUpdate, RunnerError, TrainingRunner};
use crate::stats::observations::{Phase, UpdateBoundary, UpdateEvent};

impl TrainingRunner {
    /// Waits for the update in flight and installs its weights into the network that validation
    /// and the checkpoints read. A no-op when none is in flight. It does **not** change what the
    /// rollouts act with (see the module docs), so calling it at any time leaves a run
    /// reproducible. The figures of the installed update go into the next
    /// [`super::IterationReport`]. An imitation update that skipped non-finite mini-batches is
    /// installed normally and raises a warning naming how many it skipped.
    ///
    /// # Errors
    ///
    /// The update's own [`RunnerError`] (an update whose every labelled mini-batch diverged
    /// included). `net` then keeps the weights before that update, but the update thread's
    /// trainer may hold steps the failed update applied first (see `Updater::wait`), so the run is
    /// marked failed ([`Self::needs_resync`]) until [`Self::restore_recovery`],
    /// [`Self::resync_after_failure`], a reset or a weight load reloads that trainer from `net`.
    pub fn sync_update(&mut self) -> Result<(), RunnerError> {
        self.sync_update_at(UpdateBoundary::Drain)
    }

    /// Drains the last owned update and measures the uncovered elapsed time.
    pub(crate) fn drain_update(&mut self) -> Result<(), RunnerError> {
        let start = Phase::FinalDrain.start();
        let result = self.sync_update();
        self.observe_external(Phase::FinalDrain, start);
        result
    }

    #[cfg(feature = "gui")]
    pub(crate) const fn has_pending_update(&self) -> bool {
        self.updater.in_flight.is_some()
    }

    pub(crate) fn observe_external(&mut self, phase: Phase, start: Instant) {
        self.stats.telemetry.start_if_legacy();
        self.stats.telemetry.training_wall_secs += start.elapsed().as_secs_f64();
        self.stats.telemetry.phase(phase, start);
    }

    fn sync_update_at(
        &mut self,
        boundary: crate::stats::observations::UpdateBoundary,
    ) -> Result<(), RunnerError> {
        let wait_started = self.updater.in_flight.map(|_| Phase::Wait.start());
        let _wait = self.updater.in_flight.map(|iteration| {
            self.progress.phase("wait for previous update", 1);
            self.progress.task(format!(
                "optimizer update for iteration {}",
                crate::stats::observations::display_rollout(iteration),
            ))
        });
        let reply = self.updater.wait();
        if let Some(started) = wait_started {
            self.stats.telemetry.phase(Phase::Wait, started);
        }
        let done = match reply {
            Ok(done) => done,
            Err(error) => {
                self.recovery_safe = false;
                return Err(error);
            }
        };
        let Some(done) = done else {
            return Ok(());
        };
        let install_started = Phase::Install.start();
        if let Some(metrics) = done.imitation
            && metrics.skipped_minibatches > 0
        {
            self.warnings.push(format!(
                "the imitation update of iteration #{} skipped {} of {} attempted mini-batches \
                 whose loss or gradient norm was not finite (no optimizer step for those)",
                crate::stats::observations::display_rollout(done.iteration),
                metrics.skipped_minibatches,
                metrics.attempted_minibatches,
            ));
        }
        if let Some(net) = done.net {
            self.net = net;
        }
        // A drain is itself an install boundary. Keep final/checkpoint statistics current even
        // when no subsequent rollout consumes `installed_update` for its lagged report.
        self.stats.last_train = done.train.clone();
        if done.imitation.is_some() {
            self.stats.last_imitation = done.imitation;
        }
        self.stats.update_secs = done.secs;
        self.stats.weight_export_secs = done.export_secs;
        self.stats.update_of_iteration = Some(done.iteration);
        self.stats.telemetry.start_if_legacy();
        self.stats.telemetry.updates.push(UpdateEvent {
            rollout: done.iteration,
            boundary,
            received_after_iteration: self.stats.iteration,
            adam_before: done.adam_before,
            adam_generation: self.stats.telemetry.adam_generation,
            adam_after: done.adam_after,
            host_secs: done.secs,
            weight_export_secs: done.export_secs,
            ppo: done.imitation.is_none().then(|| done.train.clone()),
            imitation: done.imitation,
        });
        self.installed_update = Some(InstalledUpdate {
            iteration: done.iteration,
            secs: done.secs,
            export_secs: done.export_secs,
            train: done.train,
            imitation: done.imitation,
        });
        self.stats.telemetry.phase(Phase::Install, install_started);
        Ok(())
    }

    /// The wait point: installs the update in flight, then points the rollout copy of the model
    /// at the installed weights. Returns the seconds spent waiting.
    pub(super) fn install_pending(&mut self) -> Result<f32, RunnerError> {
        let started = Instant::now();
        let replay_wait = self.updater.replay_wait;
        self.sync_update_at(UpdateBoundary::Iteration)?;
        let waited = (replay_wait + started.elapsed()).as_secs_f32();
        let refresh_started = Phase::PolicyRefresh.start();
        self.refresh_rollout_model()?;
        self.stats
            .telemetry
            .phase(Phase::PolicyRefresh, refresh_started);
        Ok(waited)
    }
}
