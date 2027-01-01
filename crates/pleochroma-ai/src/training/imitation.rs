//! Bounded supervised imitation of the seven-component finite-difference teacher.
//!
//! Component sensitivities use a masked Huber regression. Raw masked MSE and per-component
//! support remain telemetry. Verified actions use balanced Huber and bounded vector losses; oracle
//! gain uses a separate Huber term. Immobile and padded tiers cannot receive action or label
//! weight. Each logical mini-batch streams bounded direct uploads and commits one Adam step.
//! Unavailable metrics are masked out.

use burn::{
    optim::{GradientsAccumulator, GradientsParams},
    prelude::*,
    tensor::TensorData,
};
use serde::{Deserialize, Serialize};
use std::time::Instant;

use super::{
    LrSchedule, TrainError,
    burn_model::{BurnForward, COUNT_CLAMP_MAX, host_vec},
    burn_ppo::{BurnTrainer, clip_global_grad_norm},
    effective_learning_rate,
};
use crate::{
    env::{GLOBAL_DIM, MOBILITY_INDEX, N_COMPONENTS, TIER_DIM},
    model::Prng,
};

/// Added to the product of the two norms in the cosine denominator.
const COSINE_EPS: f32 = 1.0e-8;
/// Added under the square root of the predicted direction's squared norm. The gradient of a norm
/// is infinite at zero; with this term a sample without direction labels (prediction masked to
/// zero) yields a gradient of exactly zero instead of NaN.
const NORM_SQ_EPS: f32 = 1.0e-12;
/// Knee of the Huber loss on the gain, in points.
const HUBER_DELTA: f32 = 1.0;
/// Maximum observation and label tensor payload resident for one physical upload; a logical batch is
/// streamed through as many slices as required.
const PREPARED_ROUND_BUDGET_BYTES: usize = 32 * 1024 * 1024;
/// Default of [`ImitationConfig::updates_per_round`]: 64 mini-batches of 256 samples per round.
const DEFAULT_UPDATES_PER_ROUND: usize = 64;

/// Revision of the imitation objective: robust component regression, balanced verified actions,
/// bounded direction discrepancy and gain regression, all averaged per sample.
///
/// - revision 3: the sensitivity Huber term became per-sample, like the action terms.
/// - revision 4: failed proposals train only the abstention direction term.
/// - revision 5: measured-flat component slopes and bounded-search-miss gains are masked out of
///   the supervision instead of being supervised as zeros, so the loss no longer rewards
///   zero-collapse; every optimized term now carries its zero-prediction baseline in the metrics
///   (the diagnostic cosine has none, being a direction quality figure).
///
/// - revision 6: only mini-batches with support for an enabled term can advance Adam.
///
/// Reported in [`ImitationMetrics::objective_revision`]. Bump it whenever the loss changes, so
/// losses of different objectives are not compared as if they were one.
pub const IMITATION_OBJECTIVE_REVISION: u32 = 6;

/// Hyperparameters of the imitation trainer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImitationConfig {
    /// Adam learning rate (peak value when a decaying schedule is used).
    pub learning_rate: f32,
    /// Floor of the learning-rate decay, as a fraction of the base rate: a linear schedule
    /// decays to `learning_rate * lr_floor` instead of zero, so the final updates of a run can
    /// still move. Default `0.0` (decay to zero, the historical behavior). A value of `1.0`
    /// keeps the base rate over the whole run. The trainer records it in the run-config
    /// recovery identity; this crate does not persist `ImitationConfig`, so a caller resuming
    /// at the [`BurnTrainer`] level must pass the same value itself.
    pub lr_floor: f32,
    /// Learning-rate schedule over optimizer updates (the trainer's own update counter).
    pub lr_schedule: LrSchedule,
    /// Samples per mini-batch (one optimizer update each); capped at the batch size.
    pub mini_batch_size: usize,
    /// Passes over the batch per call, reshuffled every pass. Used only when
    /// [`Self::updates_per_round`] is `0`.
    pub epochs_per_round: usize,
    /// Optimizer updates per call. `0` runs `epochs_per_round` full passes over the batch (cost
    /// grows with the batch). `n > 0` takes exactly `n` mini-batches of `mini_batch_size`
    /// samples, each drawn uniformly without replacement, so the cost does not depend on the
    /// batch size. A batch smaller than one mini-batch is used whole.
    pub updates_per_round: usize,
    /// Maximum **global** gradient L2 norm; a larger gradient is rescaled to it before the step.
    pub max_grad_norm: f32,
    /// Weight of the bounded direction discrepancy. The field name is kept for saved configs;
    /// cosine is only a diagnostic and is not optimized.
    pub cosine_coeff: f32,
    /// Weight of the per-sample Huber regression on verified, squashed action fractions, balanced
    /// between moving and stationary coordinates.
    pub action_coeff: f32,
    /// Weight of the gain-regression term.
    pub gain_coeff: f32,
}

impl Default for ImitationConfig {
    fn default() -> Self {
        Self {
            learning_rate: 3e-4,
            lr_floor: 0.0,
            lr_schedule: LrSchedule::Constant,
            mini_batch_size: 256,
            epochs_per_round: 2,
            updates_per_round: DEFAULT_UPDATES_PER_ROUND,
            max_grad_norm: 1.0,
            cosine_coeff: 0.5,
            action_coeff: 1.0,
            gain_coeff: 0.1,
        }
    }
}

impl ImitationConfig {
    /// Reject out-of-range hyperparameters instead of silently clamping them.
    ///
    /// # Errors
    ///
    /// [`TrainError::InvalidConfig`] naming the first offending field: a zero mini-batch size or
    /// epoch count, a learning rate or gradient-norm cap that is not finite and positive, a
    /// coefficient that is not finite and non-negative, or a linear schedule over zero updates.
    pub fn validate(&self) -> Result<(), TrainError> {
        if self.mini_batch_size == 0 {
            return Err(TrainError::InvalidConfig(
                "mini_batch_size must be >= 1".into(),
            ));
        }
        if self.epochs_per_round == 0 {
            return Err(TrainError::InvalidConfig(
                "epochs_per_round must be >= 1".into(),
            ));
        }
        for (name, value) in [
            ("learning_rate", self.learning_rate),
            ("max_grad_norm", self.max_grad_norm),
        ] {
            if !(value.is_finite() && value > 0.0) {
                return Err(TrainError::InvalidConfig(format!(
                    "{name} must be finite and > 0 (got {value})"
                )));
            }
        }
        if !(self.lr_floor.is_finite() && (0.0..=1.0).contains(&self.lr_floor)) {
            return Err(TrainError::InvalidConfig(
                "lr_floor must lie in [0, 1]".into(),
            ));
        }
        for (name, value) in [
            ("cosine_coeff", self.cosine_coeff),
            ("action_coeff", self.action_coeff),
            ("gain_coeff", self.gain_coeff),
        ] {
            if !(value.is_finite() && value >= 0.0) {
                return Err(TrainError::InvalidConfig(format!(
                    "{name} must be finite and >= 0 (got {value})"
                )));
            }
        }
        if let LrSchedule::Linear { total_updates } = self.lr_schedule
            && total_updates == 0
        {
            return Err(TrainError::InvalidConfig(
                "lr_schedule total_updates must be >= 1".into(),
            ));
        }
        Ok(())
    }
}

/// Borrowed labelled states for one imitation call. All slices are parallel, one entry per sample.
#[derive(Debug, Clone, Copy)]
pub struct ImitationBatch<'a> {
    /// Flat observations, `[global | tier tokens]`, either compact at `n_tiers[i]` or padded to
    /// the model's maximum tier count. Physical uploads pad only within their planned slice.
    pub states: &'a [Vec<f32>],
    /// Number of real (unpadded) tiers of each sample, at least 1 and at most `max_tiers`.
    pub n_tiers: &'a [usize],
    /// Free-tier mask of each sample, one flag per real tier. Labels of a tier that is not free
    /// are ignored.
    pub free_tiers: &'a [Vec<bool>],
    /// Per sample, per real tier: the seven component slopes (points per degree), NaN = no label
    /// for that entry; a tier without a label is all NaN. Length `n_tiers[i]`.
    pub sensitivities: &'a [Vec<[f32; N_COMPONENTS]>],
    /// Per sample, per real tier: the score slope (points per degree, NaN = none), retained
    /// for diagnostics. Unverified slopes never become policy-action labels.
    pub score_slopes: &'a [Vec<f32>],
    /// Verified pre-squash actions, one complete row of `n_tiers[i]` finite values per sample.
    /// An entirely NaN row means no action label. Inactive tiers are masked, including padding;
    /// verified zeros on mobile tiers are supervised so unrelated coordinates do not drift.
    pub action_targets: &'a [Vec<f32>],
    /// A true row records a rejected rollout proposal in `action_targets`. Empty means all
    /// finite actions are positive demonstrations (including replay from earlier trainers).
    pub rejected_actions: &'a [bool],
    /// Per sample: the score drop of the oracle step (points), NaN = none.
    pub oracle_gain: &'a [f32],
}

impl ImitationBatch<'_> {
    /// Number of samples.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether the raw proposal in this row was tried and rejected.
    #[must_use]
    pub fn is_rejected_action(&self, row: usize) -> bool {
        self.rejected_actions.get(row).copied().unwrap_or(false)
    }

    /// Whether the batch holds no samples.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Check that the slices agree and that every sample has the layout the trainer expects.
    ///
    /// Missing derivative labels are NaN. An action row is either wholly finite or wholly NaN;
    /// mixing partial actions could supervise a different move from the one the teacher verified.
    ///
    /// # Errors
    ///
    /// [`TrainError::ShapeMismatch`] naming the sample index and the field when the slices differ
    /// in length, a state is neither compact nor padded to `max_tiers`, `n_tiers[i]` is
    /// outside `1..=max_tiers`, or a per-tier slice does not have `n_tiers[i]` entries;
    /// [`TrainError::NonFinite`] for a non-finite state or an action row that is neither entirely
    /// finite nor entirely NaN.
    pub fn validate(
        &self,
        d_global: usize,
        d_tier: usize,
        max_tiers: usize,
    ) -> Result<(), TrainError> {
        if d_global != GLOBAL_DIM || d_tier != TIER_DIM {
            return Err(TrainError::ShapeMismatch(format!(
                "imitation data uses observation layout {GLOBAL_DIM}x{TIER_DIM}, trainer model {d_global}x{d_tier}"
            )));
        }
        self.validate_lengths()?;
        for i in 0..self.len() {
            self.row(i).validate(max_tiers, i)?;
        }
        Ok(())
    }

    /// Every parallel slice holds one entry per state.
    fn validate_lengths(&self) -> Result<(), TrainError> {
        let n = self.states.len();
        if !self.rejected_actions.is_empty() && self.rejected_actions.len() != n {
            return Err(TrainError::ShapeMismatch(
                "rejected action flags disagree with replay rows".into(),
            ));
        }
        let fields = [
            ("n_tiers", self.n_tiers.len()),
            ("free_tiers", self.free_tiers.len()),
            ("sensitivities", self.sensitivities.len()),
            ("score_slopes", self.score_slopes.len()),
            ("action_targets", self.action_targets.len()),
            ("oracle_gain", self.oracle_gain.len()),
        ];
        fields
            .iter()
            .find(|&&(_, len)| len != n)
            .map_or(Ok(()), |&(name, len)| {
                Err(TrainError::ShapeMismatch(format!(
                    "batch slices disagree: {n} states but {len} entries of `{name}`"
                )))
            })
    }
}

/// Means over the optimizer updates of one [`BurnTrainer::train_imitation_epochs`] call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ImitationMetrics {
    /// Mean total loss (the loss each update saw before its step).
    pub loss: f32,
    /// Mean squared error of the predicted sensitivities over the labelled entries.
    pub sens_mse: f32,
    /// Mean cosine between the squashed policy mean and the verified teacher action, over
    /// nonzero action targets (`1` is perfect, no usable direction counts as `0`).
    pub cosine: f32,
    /// Mean per-sample Huber error of verified, squashed policy actions, balanced between moving
    /// and stationary coordinates.
    #[serde(default)]
    pub action_loss: f32,
    /// Selected unique samples with a verified action on at least one free, mobile tier.
    /// Counted once per call, including verified zero coordinates, independently of loss weight.
    #[serde(default)]
    pub action_samples: usize,
    /// Positive action regression rows in committed batches, including repeated draws.
    #[serde(default)]
    pub applied_action_samples: usize,
    /// Distinct selected rows with a measured rejection on a moving, actionable coordinate.
    #[serde(default)]
    pub rejected_action_samples: usize,
    /// Mean Huber loss of the predicted gain.
    pub gain_loss: f32,
    /// Mean total loss the all-zero prediction would report on the same labels (pure label
    /// statistics through the same loss functions and masks): the floor the loss cannot beat
    /// without learning. A run whose reported terms sit at these baselines has collapsed to the
    /// zero prediction instead of learning.
    #[serde(default)]
    pub zero_loss: f32,
    /// Zero-prediction baseline of the sensitivity supervision, in `sens_mse`'s own units (the
    /// raw per-entry MSE over the labelled entries): the remaining target scale. `loss`'s
    /// optimized sensitivity term is the per-sample Huber, which carries the same information
    /// but is not reported separately.
    #[serde(default)]
    pub zero_sens: f32,
    /// Zero-prediction baseline of `action_loss` (the cost of abstaining on the verified moves).
    #[serde(default)]
    pub zero_action: f32,
    /// Zero-prediction baseline of `gain_loss`.
    #[serde(default)]
    pub zero_gain: f32,
    /// Mean pre-clip global gradient L2 norm.
    pub grad_norm: f32,
    /// Real, free tiers of the batch that carry at least one above-flat (`> FLAT_SENS_EPS`)
    /// component label; counted once over the whole batch, not once per epoch.
    pub labelled_tiers: usize,
    /// Number of above-flat (`> FLAT_SENS_EPS`), mobile-tier labels for each objective
    /// component, in env component order. This reports target support independently of raw
    /// MSE, so an unavailable metric is visible.
    #[serde(default)]
    pub component_support: [usize; N_COMPONENTS],
    /// Optimizer steps applied by Adam.
    pub updates: usize,
    /// Logical mini-batches considered for an optimizer step.
    #[serde(default)]
    pub attempted_minibatches: usize,
    /// Attempted mini-batches with no support for any enabled objective term.
    #[serde(default)]
    pub unsupported_minibatches: usize,
    /// Labelled mini-batches whose loss or gradient norm was not finite. Each was skipped
    /// without an optimizer step: weights, Adam moments and the update counter are untouched.
    #[serde(default)]
    pub skipped_minibatches: usize,
    /// Cumulative host time spent packing and submitting bounded uploads. Pending device work
    /// is synchronized before another slice starts and can spill into later phases.
    #[serde(default)]
    pub packing_ms: f32,
    /// Cumulative host time in logical mini-batches outside source packing, including support
    /// scans, device waits, loss readback, backward and optimizer execution.
    #[serde(default)]
    pub update_ms: f32,
    /// Host wall stage durations. Lazy device execution and kernel compilation may spill into
    /// readback or synchronization. Only opt-in memory sampling adds measurement barriers.
    #[serde(default)]
    pub stages: ImitationStageDiagnostics,
    /// Objective revision the figures were computed under ([`IMITATION_OBJECTIVE_REVISION`]);
    /// `0` when no update ran.
    #[serde(default)]
    pub objective_revision: u32,
}

/// Observable imitation stages and largest tensor shapes used by one update round.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ImitationStageDiagnostics {
    /// Host configuration, shape and finite-input validation for the round.
    pub validation_ms: f32,
    /// Device index and gather submission time. Direct uploads report zero.
    pub gather_ms: f32,
    /// Model forward and masked loss submission before the scalar readback.
    pub forward_loss_submit_ms: f32,
    /// Existing scalar loss readback, including pending device work it waits for.
    pub loss_readback_ms: f32,
    /// Includes the gradient-norm readback needed by the existing finite-gradient guard.
    pub backward_optimizer_ms: f32,
    /// Number of bounded windows uploaded, including windows whose targets are all absent.
    pub prepared_windows: usize,
    /// Largest device row count of a prepared upload, including masked padding rows.
    pub max_prepared_rows: usize,
    /// Largest logical mini-batch considered for an optimizer step, counting real rows.
    pub max_minibatch_rows: usize,
    /// Largest tier width uploaded, including masked tier padding.
    pub max_padded_tiers: usize,
    /// Host wall time of the batch-wide masked support pass.
    #[serde(default)]
    pub support_ms: f32,
    /// Completed logical batches' rows per second, including validation and packing.
    #[serde(default)]
    pub applied_rows_per_second: f32,
    /// Completed optimizer updates per second, including validation and packing.
    #[serde(default)]
    pub applied_updates_per_second: f32,
    /// Evaluated attention score entries per head, including the global token and padding.
    #[serde(default)]
    pub attention_pairs_per_head: u64,
    /// Legacy gather-side savings. Direct slices report zero.
    #[serde(default)]
    pub avoided_attention_pairs_per_head: u64,
    /// Maximum live observation and label source tensor payload, computed from typed shapes.
    #[serde(default)]
    pub max_source_tensor_bytes: usize,
    /// Rows contributing to completed logical batches, including unsupported rows within them.
    #[serde(default)]
    pub applied_rows: usize,
    /// Opt-in samples of host and device memory, grouped by the phase in which they were taken.
    #[serde(default)]
    pub memory: ImitationMemoryDiagnostics,
}

/// Loss and pre-clip gradient statistics from one logical mini-batch.
#[derive(Debug, Clone, Copy, Default)]
struct UpdateStats {
    loss: f64,
    sens_mse: f64,
    cosine: f64,
    action_loss: f64,
    gain_loss: f64,
    zero_loss: f64,
    zero_sens: f64,
    zero_action: f64,
    zero_gain: f64,
    grad_norm: f64,
}

impl UpdateStats {
    fn reportable(&self) -> bool {
        [
            self.loss,
            self.sens_mse,
            self.cosine,
            self.action_loss,
            self.gain_loss,
            self.zero_loss,
            self.zero_sens,
            self.zero_action,
            self.zero_gain,
        ]
        .iter()
        .all(|&value| (value as f32).is_finite())
    }

    fn add(&mut self, other: Self) {
        self.loss += other.loss;
        self.sens_mse += other.sens_mse;
        self.cosine += other.cosine;
        self.action_loss += other.action_loss;
        self.gain_loss += other.gain_loss;
        self.zero_loss += other.zero_loss;
        self.zero_sens += other.zero_sens;
        self.zero_action += other.zero_action;
        self.zero_gain += other.zero_gain;
        self.grad_norm += other.grad_norm;
    }
}

#[derive(Default)]
struct RoundStats {
    totals: UpdateStats,
    packing_ms: f32,
    update_ms: f32,
    stages: ImitationStageDiagnostics,
    attempted_minibatches: usize,
    unsupported_minibatches: usize,
    skipped_minibatches: usize,
    updates: usize,
    applied_action_samples: usize,
}

/// What one logical mini-batch did to the trainer.
enum MinibatchOutcome {
    Stepped(UpdateStats),
    Unlabelled,
    NonFinite,
}

#[cfg(test)]
impl MinibatchOutcome {
    const fn stepped(self) -> Option<UpdateStats> {
        match self {
            Self::Stepped(stats) => Some(stats),
            Self::Unlabelled | Self::NonFinite => None,
        }
    }
}

/// Move `count` uniformly drawn entries of `order` to its front (a partial Fisher-Yates step), so
/// that `order[..count]` is a uniform sample without replacement. `order` must stay a permutation
/// of the sample indices between calls; whatever permutation it holds, the draw is uniform.
#[cfg(test)]
fn draw_minibatch(rng: &mut Prng, order: &mut [usize], count: usize) {
    let total = order.len();
    for at in 0..count.min(total) {
        let pick = at + rng.next_index(total - at);
        order.swap(at, pick);
    }
}

/// `1.0` for `true`, `0.0` for `false`: the value of a mask entry.
const fn flag(on: bool) -> f32 {
    if on { 1.0 } else { 0.0 }
}

/// Whether tier `k` is real, free, and mobile in this observation.
fn is_actionable_tier(row: RowRef<'_>, k: usize) -> bool {
    if k >= row.tiers || !row.free.get(k).copied().unwrap_or(false) {
        return false;
    }
    let offset = GLOBAL_DIM + k * TIER_DIM + MOBILITY_INDEX;
    row.state.get(offset).is_some_and(|&mobile| mobile > 0.5)
}

/// The finite component labels of tier `k`; every entry is `None` unless the tier is `usable`
/// (real and free) and has a row. A measured-flat slope (`|v| <= FLAT_SENS_EPS`) counts as
/// missing, not as a supervised zero: it carries no direction information and only dilutes the
/// gradient of the informative entries (see `imitation_labels`).
fn component_labels(
    sens: &[[f32; N_COMPONENTS]],
    k: usize,
    usable: bool,
) -> [Option<f32>; N_COMPONENTS] {
    let row = sens.get(k).filter(|_| usable);
    std::array::from_fn(|c| {
        row.map(|r| r[c])
            .filter(|v| v.is_finite() && v.abs() > FLAT_SENS_EPS)
    })
}

/// Real, free tiers of the whole batch with at least one above-flat (`> FLAT_SENS_EPS`)
/// component label; measured-flat slopes count as missing, like everywhere else.
fn count_labelled_tiers(batch: &dyn ImitationRows, indices: &[usize]) -> usize {
    indices
        .iter()
        .map(|&i| {
            let row = batch.row(i);
            (0..row.tiers)
                .filter(|&k| {
                    component_labels(row.sensitivities, k, is_actionable_tier(row, k))
                        .iter()
                        .any(Option::is_some)
                })
                .count()
        })
        .sum()
}

/// Above-flat labels by component on real tiers the environment can move.
fn count_component_support(batch: &dyn ImitationRows, indices: &[usize]) -> [usize; N_COMPONENTS] {
    let mut support = [0; N_COMPONENTS];
    for &i in indices {
        let row = batch.row(i);
        for k in 0..row.tiers {
            if is_actionable_tier(row, k) {
                for (component, label) in row.sensitivities[k].iter().enumerate() {
                    support[component] +=
                        usize::from(label.is_finite() && label.abs() > FLAT_SENS_EPS);
                }
            }
        }
    }
    support
}

/// Count verified action support among the selected unique rows.
fn count_action_samples(batch: &dyn ImitationRows, indices: &[usize]) -> usize {
    indices
        .iter()
        .filter(|&&i| batch.support(i).positive_action)
        .count()
}

#[path = "imitation_replay.rs"]
mod replay;
pub use replay::{ImitationReplay, ImitationRowData};
use replay::{ImitationRows, ReplaySummary, RowRef};

#[path = "imitation_labels.rs"]
mod labels;
#[cfg(test)]
use labels::label_rows;
use labels::{FLAT_SENS_EPS, RowSupport, action_fraction, label_rows_with_capacity, support_of};

/// Label tensors of one mini-batch on the training device.
#[derive(Clone)]
struct LabelTensors {
    /// `[batch, max_tiers, N_COMPONENTS]`
    sens_target: Tensor<3>,
    sens_mask: Tensor<3>,
    /// `[batch, max_tiers]`
    action_target: Tensor<2>,
    action_mask: Tensor<2>,
    /// `[batch, 1]`
    gain_target: Tensor<2>,
    gain_mask: Tensor<2>,
    rejected: Tensor<2>,
}

/// One mini-batch on the training device.
struct PackedImitation {
    /// `[batch, max_tiers, d_tier]`
    tiers: Tensor<3>,
    /// `[batch, d_global]`
    globals: Tensor<2>,
    /// Real-tier mask (attention keys, value pooling), `[batch, max_tiers]`.
    mask: Tensor<2>,
    labels: LabelTensors,
    #[cfg(test)]
    row_has_labels: Vec<bool>,
}

#[path = "imitation_pack.rs"]
mod pack;
use pack::{SlicePlan, SliceShape};

#[path = "imitation_memory.rs"]
mod memory;
use memory::sync_slice;
pub use memory::{ImitationMemoryDiagnostics, ImitationMemorySample};

#[path = "imitation_support.rs"]
mod support;
use support::{LossSupport, pack_action_support};

#[path = "imitation_loss.rs"]
mod loss;
use loss::{ActionLabels, LossTerms, imitation_terms, zero_baseline_terms};
#[cfg(test)]
use loss::{
    balanced_action_huber, bounded_direction_loss, masked_cosine, masked_huber, masked_sens_huber,
    masked_sens_mse, rejected_direction_loss,
};

#[path = "imitation_train.rs"]
mod train;

#[cfg(test)]
#[path = "imitation_rework_tests.rs"]
mod rework_tests;
#[cfg(test)]
#[path = "imitation_tests.rs"]
mod tests;
