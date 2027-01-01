//! Scoped measurements of PPO attempts and committed steps.

use std::time::Instant;

use super::super::{
    TrainError, TrainingMetrics,
    ppo::{PpoSampleMetrics, ratio_sums},
};

#[derive(Default)]
pub(super) struct Attempt {
    rows: usize,
    policy: f64,
    value: f64,
    entropy: f64,
    clipped: usize,
    pub(super) kl: f64,
}

impl Attempt {
    pub(super) fn from_readback(rows: usize, stats: &[f32], eps: f32) -> Result<Self, TrainError> {
        if stats.len() != 4 * rows + 1 {
            return Err(TrainError::Tensor(
                "incomplete PPO statistics readback".into(),
            ));
        }
        let (policy, rest) = stats.split_at(rows);
        let (squared_error, rest) = rest.split_at(rows);
        let (entropy, rest) = rest.split_at(rows);
        let (ratios, total) = rest.split_at(rows);
        let (clipped, kl) = ratio_sums(ratios, eps)?;
        if !stats[..3 * rows]
            .iter()
            .chain(total)
            .all(|value| value.is_finite())
        {
            return Err(TrainError::NonFinite(
                "PPO loss or entropy; optimizer step skipped".into(),
            ));
        }
        Ok(Self {
            rows,
            policy: -sum(policy),
            value: 0.5 * sum(squared_error),
            entropy: sum(entropy),
            clipped,
            kl,
        })
    }

    fn mean(&self) -> PpoSampleMetrics {
        let denom = self.rows.max(1) as f64;
        PpoSampleMetrics {
            samples: self.rows,
            policy_loss: (self.policy / denom) as f32,
            value_loss: (self.value / denom) as f32,
            entropy: (self.entropy / denom) as f32,
            clip_fraction: (self.clipped as f64 / denom) as f32,
            mean_kl: self.kl / denom,
        }
    }

    fn add(&mut self, other: &Self) {
        self.rows += other.rows;
        self.policy += other.policy;
        self.value += other.value;
        self.entropy += other.entropy;
        self.clipped += other.clipped;
        self.kl += other.kl;
    }
}

fn sum(values: &[f32]) -> f64 {
    values.iter().map(|&value| f64::from(value)).sum()
}

pub(super) struct BatchRecord {
    attempt: Attempt,
    grad_norm: Option<f32>,
    packing_ms: f32,
    update_ms: f32,
}

impl BatchRecord {
    pub(super) fn applied(
        attempt: Attempt,
        grad_norm: f32,
        packing_ms: f32,
        started: Instant,
    ) -> Self {
        Self {
            attempt,
            grad_norm: Some(grad_norm),
            packing_ms,
            update_ms: elapsed_ms(started),
        }
    }

    pub(super) fn refused(attempt: Attempt, packing_ms: f32, started: Instant) -> Self {
        Self {
            attempt,
            grad_norm: None,
            packing_ms,
            update_ms: elapsed_ms(started),
        }
    }

    pub(super) fn into_metrics(self) -> TrainingMetrics {
        let mut reduction = RolloutMetrics::default();
        reduction.record(&self);
        reduction.finish()
    }
}

fn elapsed_ms(started: Instant) -> f32 {
    started.elapsed().as_secs_f32() * 1_000.0
}

#[derive(Default)]
pub(super) struct RolloutMetrics {
    attempted: Attempt,
    applied: Attempt,
    counts: TrainingMetrics,
    gradient_sum: f64,
}

impl RolloutMetrics {
    pub(super) fn record(&mut self, record: &BatchRecord) -> bool {
        self.attempted.add(&record.attempt);
        self.counts.attempted_minibatches += 1;
        self.counts.packing_ms += record.packing_ms;
        self.counts.update_ms += record.update_ms;
        if let Some(grad_norm) = record.grad_norm {
            self.applied.add(&record.attempt);
            self.counts.applied_minibatches += 1;
            self.gradient_sum += f64::from(grad_norm);
            false
        } else {
            self.counts.refused_minibatches += 1;
            self.counts.refused_kl = Some(record.attempt.kl / record.attempt.rows as f64);
            self.counts.early_stopped = true;
            true
        }
    }

    pub(super) fn finish(self) -> TrainingMetrics {
        let mean = self.attempted.mean();
        TrainingMetrics {
            policy_loss: mean.policy_loss,
            value_loss: mean.value_loss,
            entropy: mean.entropy,
            clip_fraction: mean.clip_fraction,
            approx_kl: self.counts.refused_kl.unwrap_or(mean.mean_kl) as f32,
            mean_attempted_kl: mean.mean_kl,
            measured_samples: mean.samples,
            applied_samples: (self.applied.rows > 0).then(|| self.applied.mean()),
            grad_norm: (self.gradient_sum / self.counts.applied_minibatches.max(1) as f64) as f32,
            ..self.counts
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(policies: &[f32], ratio: f32, grad: Option<f32>) -> BatchRecord {
        let rows = policies.len();
        let stats = [
            policies,
            &vec![2.0; rows],
            &vec![3.0; rows],
            &vec![ratio; rows],
            &[0.0],
        ]
        .concat();
        BatchRecord {
            attempt: Attempt::from_readback(rows, &stats, 0.2).unwrap(),
            grad_norm: grad,
            packing_ms: 1.0,
            update_ms: 2.0,
        }
    }

    #[test]
    fn short_tail_has_only_one_votes_worth_of_rows() {
        let policies: Vec<_> = (0..256).map(|row| row as f32 - 200.0).collect();
        let mut reduction = RolloutMetrics::default();
        assert!(!reduction.record(&record(&policies, 0.0, Some(1.0))));
        assert!(!reduction.record(&record(&[10_000.0], 0.25, Some(5.0))));
        let actual = reduction.finish();
        let direct = policies
            .into_iter()
            .chain([10_000.0])
            .map(f64::from)
            .sum::<f64>();
        assert_eq!(actual.measured_samples, 257);
        assert_eq!(actual.applied_minibatches, 2);
        assert_eq!(actual.applied_samples.unwrap().samples, 257);
        assert!((actual.policy_loss - (-direct / 257.0) as f32).abs() < 1e-6);
        assert!((actual.clip_fraction - 1.0 / 257.0).abs() < 1e-8);
        assert!((actual.grad_norm - 3.0).abs() < 1e-6);
    }

    #[test]
    fn refused_batches_do_not_enter_applied_population() {
        let mut reduction = RolloutMetrics::default();
        assert!(!reduction.record(&record(&[-5.0, -6.0], 0.0, Some(2.0))));
        assert!(reduction.record(&record(&[-9.0], 1.0, None)));
        let actual = reduction.finish();
        assert_eq!(actual.measured_samples, 3);
        assert_eq!(actual.attempted_minibatches, 2);
        assert_eq!(actual.applied_minibatches, 1);
        assert_eq!(actual.refused_minibatches, 1);
        assert_eq!(actual.skipped_minibatches, 0);
        assert!((actual.policy_loss - 20.0 / 3.0).abs() < 1e-6);
        assert!((actual.applied_samples.unwrap().policy_loss - 5.5).abs() < 1e-6);
        assert!(actual.refused_kl.unwrap() > actual.mean_attempted_kl);
        let actual = record(&[-9.0], 1.0, None).into_metrics();
        assert_eq!(actual.applied_minibatches, 0);
        assert_eq!(actual.applied_samples, None);
        assert_eq!(actual.measured_samples, 1);
    }
}
