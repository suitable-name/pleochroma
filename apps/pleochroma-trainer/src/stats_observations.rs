//! Versioned observations shared by live telemetry, recovery and imported runs.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use pleochroma_ai::training::{ImitationMetrics, TrainingMetrics};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateBoundary {
    Iteration,
    Drain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateEvent {
    pub rollout: usize,
    pub boundary: UpdateBoundary,
    /// Number of completed rollouts at the time the result was received.
    pub received_after_iteration: usize,
    pub adam_before: u64,
    pub adam_generation: u64,
    pub adam_after: u64,
    pub host_secs: f32,
    pub weight_export_secs: f32,
    pub ppo: Option<TrainingMetrics>,
    pub imitation: Option<ImitationMetrics>,
}

impl UpdateEvent {
    #[cfg(feature = "gui")]
    #[must_use]
    pub const fn display_rollout(&self) -> usize {
        display_rollout(self.rollout)
    }

    #[must_use]
    pub const fn applied(&self) -> u64 {
        self.adam_after.saturating_sub(self.adam_before)
    }

    pub(crate) fn counts(&self) -> Option<UpdateCounts> {
        if let Some(metrics) = &self.ppo {
            return Some(UpdateCounts {
                attempted: metrics.attempted_minibatches,
                applied: metrics.applied_minibatches,
                skipped: metrics.skipped_minibatches,
                refused: metrics.refused_minibatches,
                unsupported: 0,
            });
        }
        self.imitation.as_ref().map(|metrics| UpdateCounts {
            attempted: metrics.attempted_minibatches,
            applied: metrics.updates,
            skipped: metrics.skipped_minibatches,
            refused: 0,
            unsupported: metrics.unsupported_minibatches,
        })
    }

    fn valid(&self, algorithm: &str, iteration: usize) -> bool {
        let applied = match (&self.ppo, &self.imitation, algorithm) {
            (Some(ppo), None, "ppo") => {
                let counted = ppo
                    .applied_minibatches
                    .checked_add(ppo.refused_minibatches)
                    .and_then(|n| n.checked_add(ppo.skipped_minibatches));
                if counted != Some(ppo.attempted_minibatches)
                    || ppo.refused_minibatches != usize::from(ppo.refused_kl.is_some())
                {
                    return false;
                }
                ppo.applied_minibatches
            }
            (None, Some(imitation), "imitation") => {
                let counted = imitation
                    .updates
                    .checked_add(imitation.skipped_minibatches)
                    .and_then(|n| n.checked_add(imitation.unsupported_minibatches));
                if counted != Some(imitation.attempted_minibatches) {
                    return false;
                }
                imitation.updates
            }
            _ => return false,
        };
        self.rollout <= self.received_after_iteration
            && self.received_after_iteration <= iteration
            && self.adam_after >= self.adam_before
            && u64::try_from(applied).ok() == Some(self.applied())
            && self.host_secs.is_finite()
            && self.weight_export_secs.is_finite()
            && self.host_secs >= self.weight_export_secs
            && self.weight_export_secs >= 0.0
    }

    #[must_use]
    pub const fn imitation_loss(&self) -> LossAvailability {
        let Some(metrics) = &self.imitation else {
            return LossAvailability::Ppo;
        };
        if !metrics.loss.is_finite() || (self.applied() == 0 && metrics.skipped_minibatches > 0) {
            return LossAvailability::NonFinite;
        }
        if self.applied() == 0 {
            return LossAvailability::NoSupervision;
        }
        LossAvailability::Measured(metrics.loss)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCounts {
    pub attempted: usize,
    pub applied: usize,
    pub skipped: usize,
    pub refused: usize,
    pub unsupported: usize,
}

impl UpdateCounts {
    pub(crate) fn describe(self) -> String {
        format!(
            "{} applied / {} attempted, {} refused, {} nonfinite, {} without support",
            self.applied, self.attempted, self.refused, self.skipped, self.unsupported
        )
    }
}

/// Historical points lack this metadata and keep their original raw scalar.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LossAvailability {
    Measured(f32),
    NoUpdate,
    NoSupervision,
    NonFinite,
    Ppo,
}

impl LossAvailability {
    #[must_use]
    pub const fn value(self) -> Option<f32> {
        match self {
            Self::Measured(loss) if loss.is_finite() => Some(loss),
            _ => None,
        }
    }
}

#[must_use]
pub const fn display_rollout(rollout: usize) -> usize {
    rollout.saturating_add(1)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationIdentity {
    pub iteration: usize,
    pub installed_adam_steps: Option<u64>,
    pub adam_generation: u64,
    pub configuration: String,
    pub diagnostic_configuration: String,
    pub requested_designs: usize,
    /// Digest of the actual frozen weights, including before the first Adam update.
    pub weights: String,
    pub host_secs: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exploration {
    Imitation { standard_deviation: f32 },
    Ppo { mean_policy_log_std: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Rollout,
    Snapshot,
    Bootstrap,
    Gae,
    Queue,
    Wait,
    Install,
    PolicyRefresh,
    Validation,
    Save,
    FinalDrain,
}

impl Phase {
    pub(crate) fn start(self) -> Instant {
        let start = Instant::now();
        self.test_delay();
        start
    }

    #[cfg(not(test))]
    const fn test_delay(self) {
        let _ = self;
    }

    #[cfg(test)]
    fn test_delay(self) {
        PHASE_DELAY.with(|delay| {
            if let Some((phase, time)) = delay.get()
                && phase == self
            {
                std::thread::sleep(time);
            }
        });
    }
}

#[cfg(test)]
thread_local! {
    static PHASE_DELAY: std::cell::Cell<Option<(Phase, std::time::Duration)>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub fn with_phase_delay<T>(phase: Phase, delay: std::time::Duration, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<(Phase, std::time::Duration)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PHASE_DELAY.with(|slot| slot.set(self.0));
        }
    }
    let previous = PHASE_DELAY.with(|slot| slot.replace(Some((phase, delay))));
    let _reset = Restore(previous);
    run()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhaseTiming {
    pub phase: Phase,
    /// Offset in the enclosing iteration, when there is one.
    #[serde(default)]
    pub start_secs: Option<f64>,
    pub secs: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IterationTiming {
    /// Zero-based planned iteration. An interrupted attempt can share it with a retry.
    #[serde(default)]
    pub iteration: usize,
    pub secs: f64,
    pub complete: bool,
    pub steps: usize,
    pub accepted: usize,
    pub evaluations: usize,
    pub phases: Vec<PhaseTiming>,
}

impl IterationTiming {
    #[must_use]
    pub fn rate(&self, count: usize) -> Option<f32> {
        let complete = self.complete && self.secs.is_finite() && self.secs > 0.0;
        complete.then_some(pleochroma::cast::f64_to_f32(count as f64 / self.secs))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunTelemetry {
    pub revision: u32,
    pub run_id: String,
    #[serde(default)]
    pub adam_generation: u64,
    pub updates: Vec<UpdateEvent>,
    pub validation: Option<EvaluationIdentity>,
    pub exploration: Option<Exploration>,
    #[serde(default)]
    pub generalization: Option<super::matched::MatchedDiagnostic>,
    pub partial_iterations: Vec<IterationTiming>,
    /// Measured wall time of active training and required reporting/finalization phases.
    /// Older recovery intervals contribute no observations here.
    #[serde(default)]
    pub training_wall_secs: f64,
    #[serde(default)]
    pub external_phases: Vec<PhaseTiming>,
    #[serde(skip)]
    pub current_timing: Option<IterationTiming>,
    #[serde(skip)]
    iteration_started: Option<Instant>,
    #[serde(skip)]
    pub last_iteration: Option<IterationTiming>,
}

impl RunTelemetry {
    pub(crate) fn new() -> Self {
        static NEXT_RUN: AtomicU64 = AtomicU64::new(0);
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let process = std::process::id();
        let serial = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
        Self {
            revision: 1,
            run_id: format!("{:x}-{process:x}-{serial:x}", epoch.as_nanos()),
            ..Self::default()
        }
    }

    #[cfg(any(feature = "gui", test))]
    pub(crate) fn next_adam_generation(&self) -> Result<u64, crate::runner::RunnerError> {
        self.adam_generation
            .checked_add(1)
            .ok_or_else(|| crate::runner::RunnerError::Data("optimizer generation overflow".into()))
    }

    pub(crate) fn start_if_legacy(&mut self) {
        if self.revision == 0 {
            *self = Self::new();
        }
    }

    pub(crate) fn valid(&self, algorithm: &str, iteration: usize) -> bool {
        if self.revision == 0 {
            return self.run_id.is_empty() && self.updates.is_empty() && self.validation.is_none();
        }
        self.revision == 1
            && !self.run_id.is_empty()
            && self.training_wall_secs.is_finite()
            && self.training_wall_secs >= 0.0
            && self.updates.windows(2).all(|pair| {
                let (earlier, later) = (&pair[0], &pair[1]);
                let same_rollout_retry = earlier.rollout == later.rollout
                    && earlier.adam_generation < later.adam_generation
                    && self
                        .partial_iterations
                        .iter()
                        .any(|attempt| !attempt.complete && attempt.iteration == earlier.rollout);
                let generation_order = earlier.adam_generation.cmp(&later.adam_generation);
                let continues_same_generation =
                    generation_order.is_eq() && earlier.adam_after == later.adam_before;
                (earlier.rollout < later.rollout || same_rollout_retry)
                    && (generation_order.is_lt() || continues_same_generation)
            })
            && self.updates.iter().all(|event| {
                event.adam_generation <= self.adam_generation && event.valid(algorithm, iteration)
            })
    }

    pub(crate) fn begin_iteration(&mut self, iteration: usize, started: Instant) {
        self.start_if_legacy();
        self.iteration_started = Some(started);
        self.current_timing = Some(IterationTiming {
            iteration,
            ..IterationTiming::default()
        });
    }

    pub(crate) fn phase(&mut self, phase: Phase, start: Instant) {
        let timing = PhaseTiming {
            phase,
            start_secs: self.iteration_started.and_then(|anchor| {
                start
                    .checked_duration_since(anchor)
                    .map(|elapsed| elapsed.as_secs_f64())
            }),
            secs: start.elapsed().as_secs_f64(),
        };
        if let Some(active) = &mut self.current_timing {
            active.phases.push(timing);
        } else {
            self.external_phases.push(timing);
        }
    }

    pub(crate) const fn work(&mut self, steps: usize, accepted: usize, evaluations: usize) {
        if let Some(active) = &mut self.current_timing {
            active.steps = steps;
            active.accepted = accepted;
            active.evaluations = evaluations;
        }
    }

    pub(crate) fn finish_iteration(&mut self, start: Instant, complete: bool) {
        let Some(mut timing) = self.current_timing.take() else {
            return;
        };
        self.iteration_started = None;
        timing.secs = start.elapsed().as_secs_f64();
        timing.complete = complete;
        self.training_wall_secs += timing.secs;
        if complete {
            self.last_iteration = Some(timing);
        } else {
            self.partial_iterations.push(timing);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ppo_event(adam_before: u64, adam_after: u64, metrics: TrainingMetrics) -> UpdateEvent {
        UpdateEvent {
            rollout: 0,
            boundary: UpdateBoundary::Iteration,
            received_after_iteration: 0,
            adam_before,
            adam_generation: 0,
            adam_after,
            host_secs: 1.0,
            weight_export_secs: 0.0,
            ppo: Some(metrics),
            imitation: None,
        }
    }

    fn imitation_event(
        adam_before: u64,
        adam_after: u64,
        metrics: &ImitationMetrics,
    ) -> UpdateEvent {
        UpdateEvent {
            rollout: 0,
            boundary: UpdateBoundary::Iteration,
            received_after_iteration: 0,
            adam_before,
            adam_generation: 0,
            adam_after,
            host_secs: 1.0,
            weight_export_secs: 0.0,
            ppo: None,
            imitation: Some(*metrics),
        }
    }

    fn unmeasured_loss_availability_has_no_value() {
        assert_eq!(LossAvailability::Measured(f32::NAN).value(), None);
        assert_eq!(LossAvailability::Measured(f32::INFINITY).value(), None);
        assert_eq!(LossAvailability::NoUpdate.value(), None);
        assert_eq!(LossAvailability::NoSupervision.value(), None);
        assert_eq!(LossAvailability::NonFinite.value(), None);
        assert_eq!(LossAvailability::Ppo.value(), None);
    }

    /// MET-01: loss availability follows the applied supervision and a finite result, never the
    /// magnitude of the scalar loss, so a measured zero stays measured.
    #[test]
    fn imitation_loss_availability_follows_applied_supervision_and_finite_results() {
        let cases: [(&str, UpdateEvent, LossAvailability, Option<f32>); 6] = [
            (
                "PPO refusal only",
                ppo_event(
                    0,
                    0,
                    TrainingMetrics {
                        attempted_minibatches: 1,
                        refused_minibatches: 1,
                        refused_kl: Some(1.0),
                        early_stopped: true,
                        ..TrainingMetrics::default()
                    },
                ),
                LossAvailability::Ppo,
                None,
            ),
            (
                "imitation round without support",
                imitation_event(
                    0,
                    0,
                    &ImitationMetrics {
                        updates: 0,
                        attempted_minibatches: 1,
                        unsupported_minibatches: 1,
                        ..ImitationMetrics::default()
                    },
                ),
                LossAvailability::NoSupervision,
                None,
            ),
            (
                "non-finite imitation loss",
                imitation_event(
                    0,
                    1,
                    &ImitationMetrics {
                        updates: 1,
                        attempted_minibatches: 1,
                        loss: f32::NAN,
                        ..ImitationMetrics::default()
                    },
                ),
                LossAvailability::NonFinite,
                None,
            ),
            (
                "imitation mini-batch skipped for a non-finite loss",
                imitation_event(
                    0,
                    0,
                    &ImitationMetrics {
                        updates: 0,
                        attempted_minibatches: 1,
                        skipped_minibatches: 1,
                        ..ImitationMetrics::default()
                    },
                ),
                LossAvailability::NonFinite,
                None,
            ),
            (
                "measured zero",
                imitation_event(
                    0,
                    1,
                    &ImitationMetrics {
                        updates: 1,
                        attempted_minibatches: 1,
                        loss: 0.0,
                        ..ImitationMetrics::default()
                    },
                ),
                LossAvailability::Measured(0.0),
                Some(0.0),
            ),
            (
                "measured non-zero",
                imitation_event(
                    0,
                    1,
                    &ImitationMetrics {
                        updates: 1,
                        attempted_minibatches: 1,
                        loss: 0.75,
                        ..ImitationMetrics::default()
                    },
                ),
                LossAvailability::Measured(0.75),
                Some(0.75),
            ),
        ];
        for (name, event, expected, value) in cases {
            assert_eq!(event.imitation_loss(), expected, "{name}");
            assert_eq!(event.imitation_loss().value(), value, "{name}");
        }
        unmeasured_loss_availability_has_no_value();
    }
}
