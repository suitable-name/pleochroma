//! Presentation of iteration observations and legacy scalar fields.

use super::{IterationMetricPoint, observations};

impl IterationMetricPoint {
    /// Attach the latest evaluation while preserving the original update and rollout observation.
    pub(crate) fn attach_validation(&mut self, fresh: &Self) {
        self.validation_identity
            .clone_from(&fresh.validation_identity);
        self.val_score = fresh.val_score;
        self.val_deployed_score = fresh.val_deployed_score;
        self.val_brilliance = fresh.val_brilliance;
        self.val_windowing = fresh.val_windowing;
        self.val_improvement = fresh.val_improvement;
        self.val_improvement_sampled = fresh.val_improvement_sampled;
        self.val_improvement_oracle = fresh.val_improvement_oracle;
        self.val_evaluations_per_step = fresh.val_evaluations_per_step;
        self.val_designs = fresh.val_designs;
    }

    /// Measured imitation loss, including a finite zero. Legacy raw values have unknown support.
    #[must_use]
    pub fn measured_imitation_loss(&self) -> Option<f32> {
        self.imitation_loss_availability
            .and_then(observations::LossAvailability::value)
    }

    /// Whether an update attempt was reported, including refusal or lack of supervision.
    /// This also recognizes the timing field in older points with no source rollout ID.
    #[must_use]
    pub fn has_update(&self) -> bool {
        self.update_of_iteration.is_some() || self.update_secs > 0.0
    }

    /// Complete iteration wall time when measured. Old exports retain their partial
    /// rollout-plus-wait estimate. Only complete measurements establish throughput.
    #[must_use]
    #[cfg(any(test, feature = "gui"))]
    pub fn main_thread_secs(&self) -> f32 {
        if let Some(timing) = &self.timing {
            return pleochroma::cast::f64_to_f32(timing.secs);
        }
        let legacy = self.update_of_iteration.is_none() && self.update_secs > 0.0;
        let wait = if legacy {
            self.update_secs
        } else {
            self.update_wait_secs
        };
        self.rollout_secs + wait
    }

    /// Candidate evaluations per second measured over a complete iteration.
    /// Historical rollout-plus-wait measurements do not establish this rate.
    #[must_use]
    pub fn evaluations_per_sec(&self) -> Option<f32> {
        let timing = self.timing.as_ref()?;
        timing.rate(timing.evaluations)
    }
}
