//! The Burn trainer: PPO policy optimization with autograd over the Geometric Set Attention model.
//!
//! The model and its conventions shared with the pure-Rust twin live in `burn_model`
//! ([`BurnSetAttention`]). PPO is kept as the secondary algorithm; imitation (`imitation`) is the
//! primary one and shares [`BurnTrainer`], its optimizer and the global gradient clipping.
//!
//! # Conventions of the objective
//!
//! - The policy mean is a composed sensitivity direction plus a learned pre-squash residual.
//!   The final mean is unbounded; `log_std` is state-independent (three learnable raw values, one
//!   per block). The standard deviation is `exp(log_std)` everywhere (rollout sampler,
//!   log-probability, entropy).
//! - The entropy is the **mean** over a sample's free tiers (as `GaussianPolicy::entropy_masked`),
//!   not the sum.
//! - The action is the raw (pre-squash) Gaussian sample; the environment applies `tanh` and
//!   the step limit afterwards.
//!
//! # Loss
//!
//! `total = policy_loss + value_loss_coeff * value_loss - entropy_coeff * entropy`. There is no
//! penalty on the pre-`tanh` output and no teacher regression term. The action stays bounded by the
//! environment's `tanh`; per-tier supervision is the job of imitation.
//! The gain head has no PPO loss, while sensitivity and residual action heads receive policy
//! gradients through the combined mean.
//!
//! # Conditioning of the composed mean under PPO
//!
//! The sensitivity direction divides each mobile tier's composed score slope by
//! `max(max_mobile_abs_slope, SLOPE_NORM_FLOOR)`. The floor is 0.05 score points per degree:
//! below it, the sensitivity-to-mean amplification is bounded by `MEAN_BOUND / floor`; above it,
//! the scale-free direction is unchanged. A separately learned residual is added after this
//! normalization. The floor is a stabilisation hyperparameter, not a tuned optimum. The shared
//! trunk still couples value and policy gradients, so PPO remains the secondary algorithm while
//! imitation directly regresses the component sensitivities.
//!
//! # Gradient clipping
//!
//! The global L2 norm over **all** parameters is clipped to `max_grad_norm` (see
//! `clip_global_grad_norm`). Burn's built-in `GradientClippingConfig::Norm` clips each
//! parameter tensor on its own, which rescales the large critic gradients tensor by tensor while
//! the small policy
//! gradients pass untouched; it is not used.
//!
//! # Batch layout
//!
//! A state row is `[global (d_global) | tier 0 (d_tier) | ... | tier max_tiers-1]`, as produced by
//! `GemstoneObservation::flatten(max_tiers)`. Each mini-batch is packed to the tier bucket that
//! covers its longest real row, bounded by `max_tiers`. Within that bucket, padding is masked out
//! of attention (keys), pooled value input, log-probability and entropy.
//!
//! # Free-tier mask (action objective)
//!
//! Tiers whose sampled action the environment will not use (pinned, flat, or outside their angle
//! envelope so the projection overrides them; see `GemstoneObservation::free_tier_mask`) are real
//! tiers and stay visible to attention and the value head. Their action dimension is excluded from
//! the log-probability, the entropy and the action sample. `TrainBatch::free_tiers` carries one
//! `bool` per real tier of each sample, and the action mask is `real AND free`, so the objective
//! only fits and rewards dimensions that reach the environment.

use burn::{
    module::{ModuleVisitor, Param},
    optim::{GradientsParams, ModuleOptimizer},
    prelude::*,
    tensor::TensorData,
};
use std::time::Instant;

pub(crate) use super::burn_model::{host_scalar, host_vec};
use super::{
    PpoConfig, TrainError, TrainingMetrics,
    burn_model::{BurnSetAttention, COUNT_CLAMP_MAX},
    burn_model_host::{PackDims, pack_states, tier_bucket},
    burn_recovery_optimizer::adam_config,
    effective_learning_rate,
    ppo::exceeds_kl_target,
};
#[path = "burn_ppo_metrics.rs"]
mod metrics;
use metrics::{Attempt, BatchRecord, RolloutMetrics};

use crate::model::{
    GemstoneSetAttentionNetwork, Prng,
    policy::{HALF_LN_2PI, HALF_LN_2PI_E},
};

/// Largest `max_tiers` accepted by the trainer; bounds the attention sequence length and memory.
pub const MAX_TIERS_LIMIT: usize = 128;

/// Added to the gradient norm in the clipping scale `max_norm / (norm + EPS)`.
const CLIP_NORM_EPS: f32 = 1.0e-6;
/// Largest standard deviation accepted for the critic targets. Larger targets mean the rewards were
/// not normalised, and the value loss would drown the policy gradient.
const MAX_RETURNS_STD: f64 = 100.0;

/// Per-sample masked log-probability and entropy of a diagonal Gaussian over the tier dimensions.
///
/// `actions`, `mean`, `log_std` and `mask` are `[batch, max_tiers]`. Masked dimensions
/// (`mask == 0`: padding, and real tiers the environment will not move) contribute nothing.
///
/// Returns `(log_prob, entropy)`, both `[batch, 1]`. The log-probability is the **sum** over the
/// unmasked dimensions; the entropy is their **mean**
/// (`Σ(mask·(log_std + ½ln2πe)) / clamp(Σmask, 1, ∞)`, so `0.0` for a row with nothing free).
/// The standard deviation is `exp(log_std)` with no second clamp, as the forward pass already
/// bounds `log_std`.
pub(crate) fn masked_log_prob_and_entropy(
    actions: Tensor<2>,
    mean: Tensor<2>,
    log_std: Tensor<2>,
    mask: Tensor<2>,
) -> (Tensor<2>, Tensor<2>) {
    let std = log_std.clone().exp();
    let diff = (actions - mean) / std;
    let per_dim = -(diff.clone() * diff).mul_scalar(0.5) - log_std.clone() - HALF_LN_2PI;
    let n_free = mask.clone().sum_dim(1).clamp(1.0, COUNT_CLAMP_MAX);
    let log_prob = (per_dim * mask.clone()).sum_dim(1);
    let entropy = (log_std.add_scalar(HALF_LN_2PI_E) * mask).sum_dim(1) / n_free;
    (log_prob, entropy)
}

fn clipped_surrogate(log_ratio: Tensor<2>, advantages: Tensor<2>, eps: f32) -> Tensor<2> {
    let ratio = log_ratio.clamp(-10.0, 10.0).exp();
    let surr1 = ratio.clone() * advantages.clone();
    let surr2 = ratio.clamp(1.0 - eps, 1.0 + eps) * advantages;
    let diff_surr = (surr1.clone() - surr2.clone()).abs();
    (surr1 + surr2 - diff_surr).mul_scalar(0.5)
}

/// Sums the squared entries of every parameter gradient into one device scalar.
struct GradSquareSum<'a> {
    grads: &'a GradientsParams,
    total: Option<Tensor<1>>,
}

impl ModuleVisitor for GradSquareSum<'_> {
    fn visit_float<const D: usize>(&mut self, param: &Param<Tensor<D>>) {
        let Some(grad) = self.grads.get::<D>(param.id) else {
            return;
        };
        // `g * g` rather than `powf_scalar(2.0)`: a power of a negative base is undefined on a GPU.
        let square_sum = (grad.clone() * grad).sum();
        self.total = Some(match self.total.take() {
            Some(total) => total + square_sum,
            None => square_sum,
        });
    }
}

/// Multiplies every parameter gradient by `scale`.
struct GradScale<'a> {
    grads: &'a mut GradientsParams,
    scale: f32,
}

impl ModuleVisitor for GradScale<'_> {
    fn visit_float<const D: usize>(&mut self, param: &Param<Tensor<D>>) {
        if let Some(grad) = self.grads.remove::<D>(param.id) {
            self.grads
                .register::<D>(param.id, grad.mul_scalar(self.scale));
        }
    }
}

/// Global L2 norm of the gradients of every parameter of `model` (one `host_scalar` read).
fn global_grad_norm(grads: &GradientsParams, model: &BurnSetAttention) -> Result<f32, TrainError> {
    let mut visitor = GradSquareSum { grads, total: None };
    model.visit(&mut visitor);
    visitor
        .total
        .map_or(Ok(0.0), |total| host_scalar(total.sqrt()))
}

/// Scales every gradient so the global L2 norm is at most `max_norm`.
///
/// Returns the norm before clipping. Burn's `GradientClippingConfig::Norm` clips each parameter
/// tensor on its own, which distorts the update direction when one tensor (the critic's trunk)
/// has a far larger gradient than the rest.
///
/// # Errors
///
/// [`TrainError::NonFinite`] when the norm is NaN or infinite (the caller then skips the step),
/// [`TrainError::Tensor`] when the norm cannot be read back.
pub(crate) fn clip_global_grad_norm(
    mut grads: GradientsParams,
    model: &BurnSetAttention,
    max_norm: f32,
) -> Result<(GradientsParams, f32), TrainError> {
    let norm = global_grad_norm(&grads, model)?;
    if !norm.is_finite() {
        return Err(TrainError::NonFinite(format!(
            "gradient norm {norm}; optimizer step skipped"
        )));
    }
    if norm > max_norm {
        let mut scaler = GradScale {
            grads: &mut grads,
            scale: max_norm / (norm + CLIP_NORM_EPS),
        };
        model.visit(&mut scaler);
    }
    Ok((grads, norm))
}

/// Borrowed training data for one PPO update; all slices are parallel (one entry per sample).
#[derive(Debug, Clone, Copy)]
pub struct TrainBatch<'a> {
    /// Flattened observations, `[global | padded tier tokens]`, see the module docs.
    pub states: &'a [Vec<f32>],
    /// Raw (pre-squash) Gaussian samples per tier; length between `n_tiers[i]` and `max_tiers`.
    pub actions: &'a [Vec<f32>],
    /// Log-probability of each action under the sampling policy.
    pub old_log_probs: &'a [f32],
    /// Standardised advantages.
    pub advantages: &'a [f32],
    /// Critic regression targets. They must stay on an O(1) scale, as the buffer normalises the
    /// rewards; a batch whose standard deviation exceeds 100 is rejected.
    pub returns: &'a [f32],
    /// Number of real (unpadded) tiers of each sample, at least 1 and at most `max_tiers`.
    pub n_tiers: &'a [usize],
    /// Free-tier mask of each sample: `free_tiers[i][k]` is `true` when the sampled action of real
    /// tier `k` reaches the environment (`GemstoneObservation::free_tier_mask`). Its length is
    /// exactly `n_tiers[i]`; the trainer pads it with `false` to the mini-batch width. Non-free tiers are
    /// excluded from log-prob, entropy and sampling.
    pub free_tiers: &'a [Vec<bool>],
}

impl TrainBatch<'_> {
    /// Number of samples.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether the batch holds no samples.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    fn validate(&self, d_global: usize, d_tier: usize, max_tiers: usize) -> Result<(), TrainError> {
        let n = self.states.len();
        if self.actions.len() != n
            || self.old_log_probs.len() != n
            || self.advantages.len() != n
            || self.returns.len() != n
            || self.n_tiers.len() != n
            || self.free_tiers.len() != n
        {
            return Err(TrainError::ShapeMismatch(format!(
                "batch slices disagree: {n} states / {} actions / {} old_log_probs / {} advantages / {} returns / {} n_tiers / {} free_tiers",
                self.actions.len(),
                self.old_log_probs.len(),
                self.advantages.len(),
                self.returns.len(),
                self.n_tiers.len(),
                self.free_tiers.len()
            )));
        }
        let row_len = d_global + max_tiers * d_tier;
        for i in 0..n {
            if self.states[i].len() != row_len {
                return Err(TrainError::ShapeMismatch(format!(
                    "state {i} has {} values, expected {row_len} (= {d_global} global + {max_tiers} tiers x {d_tier})",
                    self.states[i].len()
                )));
            }
            let nt = self.n_tiers[i];
            if nt == 0 || nt > max_tiers {
                return Err(TrainError::ShapeMismatch(format!(
                    "sample {i} has {nt} tiers, expected 1..={max_tiers}"
                )));
            }
            if self.free_tiers[i].len() != nt {
                return Err(TrainError::ShapeMismatch(format!(
                    "sample {i} has {} free-tier flags, expected {nt} (one per real tier)",
                    self.free_tiers[i].len()
                )));
            }
            let al = self.actions[i].len();
            if al < nt || al > max_tiers {
                return Err(TrainError::ShapeMismatch(format!(
                    "action {i} has {al} entries, expected {nt}..={max_tiers}"
                )));
            }
            if !self.old_log_probs[i].is_finite()
                || !self.advantages[i].is_finite()
                || !self.returns[i].is_finite()
                || self.states[i].iter().any(|v| !v.is_finite())
                || self.actions[i].iter().any(|v| !v.is_finite())
            {
                return Err(TrainError::NonFinite(format!(
                    "sample {i} holds a NaN or infinite value"
                )));
            }
        }
        let std = returns_std(self.returns);
        if std > MAX_RETURNS_STD {
            return Err(TrainError::InvalidConfig(format!(
                "returns are not normalised (std {std:.1}); see TQ-15"
            )));
        }
        Ok(())
    }
}

/// Population standard deviation of the critic targets (`0.0` for an empty slice).
fn returns_std(returns: &[f32]) -> f64 {
    if returns.is_empty() {
        return 0.0;
    }
    let n = returns.len() as f64;
    let mean = returns.iter().map(|&r| f64::from(r)).sum::<f64>() / n;
    let variance = returns
        .iter()
        .map(|&r| (f64::from(r) - mean).powi(2))
        .sum::<f64>()
        / n;
    variance.sqrt()
}

/// Dimensions of the model and of the padded tier axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModelShape {
    /// Per-tier feature dimension (`TierFeature::FEATURE_DIM`).
    pub d_tier: usize,
    /// Global feature dimension (`GlobalFeature::FEATURE_DIM`).
    pub d_global: usize,
    /// Hidden dimension.
    pub d_model: usize,
    /// Attention heads.
    pub num_heads: usize,
    /// Transformer layers.
    pub num_layers: usize,
    /// Architectural tier limit and input layout width, at most [`MAX_TIERS_LIMIT`].
    /// A PPO mini-batch can use a narrower device width.
    pub max_tiers: usize,
}

impl ModelShape {
    pub(super) fn validate(self, config: &PpoConfig) -> Result<(), TrainError> {
        config.validate()?;
        if self.max_tiers == 0 || self.max_tiers > MAX_TIERS_LIMIT {
            return Err(TrainError::InvalidConfig(format!(
                "max_tiers must be 1..={MAX_TIERS_LIMIT} (got {})",
                self.max_tiers
            )));
        }
        GemstoneSetAttentionNetwork::validate_architecture(
            self.d_tier,
            self.d_global,
            self.d_model,
            self.num_heads,
            self.num_layers,
        )
        .map_err(|error| TrainError::InvalidConfig(error.to_string()))
    }
}

/// Mini-batch tensors on the training device.
struct PackedBatch {
    tiers: Tensor<3>,
    globals: Tensor<2>,
    actions: Tensor<2>,
    /// Real-tier mask (attention keys, value pooling), `[batch, width]`.
    mask: Tensor<2>,
    /// Action mask = real AND free (log-prob, entropy), `[batch, width]`.
    action_mask: Tensor<2>,
    returns: Tensor<2>,
    advantages: Tensor<2>,
    old_log_probs: Tensor<2>,
}

struct PpoObjective {
    policy_surrogate: Tensor<2>,
    squared_error: Tensor<2>,
    entropy: Tensor<2>,
    log_ratio: Tensor<2>,
    total_loss: Tensor<1>,
}

/// Whether tier `k` of a sample with `n` real tiers is real and free (its action reaches the
/// environment and enters the loss).
fn is_action_tier(k: usize, n: usize, free: &[bool]) -> bool {
    k < n && free.get(k).copied().unwrap_or(false)
}

/// Burn trainer managing automatic differentiation updates for Geometric Set Attention models:
/// PPO here, the imitation loss in `imitation`.
pub struct BurnTrainer {
    /// Geometric Set Attention model instance.
    pub model: BurnSetAttention,
    /// Module optimizer with autograd.
    pub(super) optimizer: ModuleOptimizer,
    /// PPO hyperparameter configuration.
    pub(super) config: PpoConfig,
    /// Target device.
    pub device: Device,
    /// Architectural tier limit and flat input layout width.
    pub max_tiers: usize,
    /// Optimizer steps taken so far (drives the learning-rate schedule).
    pub(crate) updates: u64,
    /// Mini-batch shuffling generator.
    pub(crate) shuffle: Prng,
    pub(super) shuffle_seed: u64,
    pub(super) schedule_offset: u64,
    pub(super) schedule_source_iteration: Option<u64>,
    pub(super) ambiguous_decay_history: bool,
    pub(super) inherited_adam_state: bool,
}

impl BurnTrainer {
    /// Initialize trainer targeting `device`.
    ///
    /// # Errors
    ///
    /// [`TrainError::InvalidConfig`] for an invalid [`PpoConfig`], a zero or oversized `max_tiers`
    /// (limit [`MAX_TIERS_LIMIT`]) or invalid model dimensions.
    pub fn new(shape: ModelShape, config: PpoConfig, device: Device) -> Result<Self, TrainError> {
        shape.validate(&config)?;
        let autodiff_device = device.autodiff();
        let model = BurnSetAttention::new(
            shape.d_tier,
            shape.d_global,
            shape.d_model,
            shape.num_heads,
            shape.num_layers,
            &autodiff_device,
        )?;
        let optimizer = adam_config(config.weight_decay).init();
        Ok(Self {
            model,
            optimizer,
            config,
            device: autodiff_device,
            max_tiers: shape.max_tiers,
            updates: 0,
            shuffle: Prng::new(0),
            shuffle_seed: 0,
            schedule_offset: 0,
            schedule_source_iteration: None,
            ambiguous_decay_history: false,
            inherited_adam_state: false,
        })
    }

    /// Seed the mini-batch shuffling generator (default seed 0); same seed, same update sequence.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.shuffle_seed = seed;
        self.shuffle = Prng::new(seed);
        self
    }

    /// An inference copy of the trainer's current model, for batched rollouts
    /// ([`BurnSetAttention::forward_host`]).
    ///
    /// The copy holds the same weights on the same device without the autodiff association
    /// (`Module::valid()`), so its forward passes track no gradient. It shares the parameter data
    /// with the trainer's model instead of duplicating it.
    ///
    /// It is a snapshot: an optimizer step builds new parameter tensors for the trainer and leaves
    /// the copy at the weights it had when taken. Call this again after every update that the next
    /// rollout should see. Taking the copy is cheap (a re-wrap of each parameter handle).
    #[must_use]
    pub fn rollout_model(&self) -> BurnSetAttention {
        self.model.valid()
    }

    /// Copy the samples `idx` of `batch` into device tensors, padding actions and tiers with zeros.
    ///
    /// The states (global tokens, tier tokens, real-tier mask) are packed by the helper the
    /// batched rollout forward shares (`pack_states`); the PPO-only columns (actions, action
    /// mask, returns, advantages, old log-probabilities) are packed here.
    fn pack(&self, batch: &TrainBatch<'_>, idx: &[usize]) -> PackedBatch {
        let real_tiers = idx.iter().map(|&i| batch.n_tiers[i]).max().unwrap_or(1);
        // Batches are validated against the architectural limit before selecting a width.
        // The forward and loss use no tensor RNG. The shuffled row order and supplied action
        // coordinates therefore retain their original association at every width.
        let width = tier_bucket(real_tiers, self.max_tiers);
        self.pack_at_width(batch, idx, width)
    }

    fn pack_at_width(&self, batch: &TrainBatch<'_>, idx: &[usize], mt: usize) -> PackedBatch {
        let b = idx.len();
        let mut actions = Vec::with_capacity(b * mt);
        let mut action_mask = Vec::with_capacity(b * mt);
        let mut returns = Vec::with_capacity(b);
        let mut advantages = Vec::with_capacity(b);
        let mut old_lp = Vec::with_capacity(b);

        for &i in idx {
            let n = batch.n_tiers[i];
            let free = &batch.free_tiers[i];
            for (k, &action) in batch.actions[i][..mt].iter().enumerate() {
                if is_action_tier(k, n, free) {
                    actions.push(action);
                    action_mask.push(1.0f32);
                } else {
                    // Masked coordinates must be finite even after squaring in the Gaussian.
                    actions.push(0.0);
                    action_mask.push(0.0);
                }
            }
            returns.push(batch.returns[i]);
            advantages.push(batch.advantages[i]);
            old_lp.push(batch.old_log_probs[i]);
        }

        let dev = &self.device;
        let states = pack_states(
            idx.iter()
                .map(|&i| (batch.states[i].as_slice(), batch.n_tiers[i])),
            PackDims {
                d_global: self.model.d_global,
                d_tier: self.model.d_tier,
                max_tiers: mt,
            },
            dev,
        );
        PackedBatch {
            tiers: states.tiers,
            globals: states.globals,
            actions: Tensor::<2>::from_data(TensorData::new(actions, [b, mt]), dev),
            mask: states.mask,
            action_mask: Tensor::<2>::from_data(TensorData::new(action_mask, [b, mt]), dev),
            returns: Tensor::<2>::from_data(TensorData::new(returns, [b, 1]), dev),
            advantages: Tensor::<2>::from_data(TensorData::new(advantages, [b, 1]), dev),
            old_log_probs: Tensor::<2>::from_data(TensorData::new(old_lp, [b, 1]), dev),
        }
    }

    /// One PPO step over the samples `idx` of an already validated batch.
    ///
    /// Loss: `policy_loss + value_loss_coeff * value_loss - entropy_coeff * entropy`, see the
    /// module docs. The gradient is clipped to the global `max_grad_norm` before the Adam step. A
    /// non-finite loss or gradient norm skips the step with [`TrainError::NonFinite`].
    fn train_indices(
        &mut self,
        batch: &TrainBatch<'_>,
        idx: &[usize],
    ) -> Result<BatchRecord, TrainError> {
        let packing_started = Instant::now();
        let packed = self.pack(batch, idx);
        let packing_ms = packing_started.elapsed().as_secs_f64() as f32 * 1000.0;
        self.train_packed(packed, packing_ms)
    }

    fn train_packed(
        &mut self,
        packed: PackedBatch,
        packing_ms: f32,
    ) -> Result<BatchRecord, TrainError> {
        let update_started = Instant::now();
        let [rows, _] = packed.actions.dims();
        let PpoObjective {
            policy_surrogate,
            squared_error,
            entropy,
            log_ratio,
            total_loss,
        } = self.ppo_objective(packed);
        let stats = host_vec(Tensor::cat(
            vec![
                policy_surrogate.reshape([rows]),
                squared_error.reshape([rows]),
                entropy.reshape([rows]),
                log_ratio.reshape([rows]),
                total_loss.clone(),
            ],
            0,
        ))?;
        let attempt = Attempt::from_readback(rows, &stats, self.config.clip_epsilon)?;
        let approx_kl = attempt.kl / rows as f64;

        // This divergence belongs to the model that produced the forward above.
        // Refuse the step before mutating weights, Adam moments, or the LR cursor.
        if exceeds_kl_target(approx_kl, self.config.target_kl) {
            return Ok(BatchRecord::refused(attempt, packing_ms, update_started));
        }
        let next_update = self.next_update_count()?;
        let grads = GradientsParams::from_grads(total_loss.backward(), &self.model);
        let (grads, grad_norm) =
            clip_global_grad_norm(grads, &self.model, self.config.max_grad_norm)?;
        let lr = effective_learning_rate(
            self.config.learning_rate,
            self.config.lr_schedule,
            self.config.lr_floor,
            self.schedule_position(),
        );
        self.model = self
            .optimizer
            .step(f64::from(lr), self.model.clone(), grads);
        self.updates = next_update;

        Ok(BatchRecord::applied(
            attempt,
            grad_norm,
            packing_ms,
            update_started,
        ))
    }

    fn ppo_objective(&self, p: PackedBatch) -> PpoObjective {
        let out = self.model.forward(p.tiers, p.globals, p.mask);
        let (new_log_prob, entropy_per_sample) =
            masked_log_prob_and_entropy(p.actions, out.mean, out.log_std, p.action_mask);
        let log_ratio = new_log_prob - p.old_log_probs;
        let policy_surrogate =
            clipped_surrogate(log_ratio.clone(), p.advantages, self.config.clip_epsilon);
        let val_diff = out.value - p.returns;
        let squared_error = val_diff.clone() * val_diff;
        let value_loss = squared_error.clone().mean().mul_scalar(0.5);
        let total_loss = -policy_surrogate.clone().mean()
            + value_loss.mul_scalar(self.config.value_loss_coeff)
            - entropy_per_sample
                .clone()
                .mean()
                .mul_scalar(self.config.entropy_coeff);
        PpoObjective {
            policy_surrogate,
            squared_error,
            entropy: entropy_per_sample,
            log_ratio,
            total_loss,
        }
    }

    /// Perform a single PPO clipped surrogate optimization step over the whole batch.
    ///
    /// # Errors
    ///
    /// [`TrainError::ShapeMismatch`] / [`TrainError::NonFinite`] for malformed input (nothing is
    /// padded or guessed), [`TrainError::NonFinite`] for a diverged loss (the step is skipped).
    pub fn train_batch(&mut self, batch: &TrainBatch<'_>) -> Result<TrainingMetrics, TrainError> {
        if batch.is_empty() {
            return Ok(TrainingMetrics::default());
        }
        batch.validate(self.model.d_global, self.model.d_tier, self.max_tiers)?;
        let idx: Vec<usize> = (0..batch.len()).collect();
        self.train_indices(batch, &idx)
            .map(BatchRecord::into_metrics)
    }

    /// Multi-epoch mini-batch PPO training over a rollout buffer.
    ///
    /// Uses `config.epochs_per_batch` and `config.mini_batch_size`. The sample order is reshuffled
    /// every epoch (Fisher-Yates via [`Prng::shuffle`], seeded by [`Self::with_seed`]).
    ///
    /// An excessive pre-update KL ends the call before Adam takes that step. Loss statistics
    /// include each evaluated batch. An early stop reports its triggering KL; the gradient
    /// norm averages only batches on which Adam stepped.
    ///
    /// # Errors
    ///
    /// As [`Self::train_batch`]. Updates already applied before an error stay applied.
    pub fn train_rollout_epochs(
        &mut self,
        batch: &TrainBatch<'_>,
    ) -> Result<TrainingMetrics, TrainError> {
        if batch.is_empty() {
            return Ok(TrainingMetrics::default());
        }
        batch.validate(self.model.d_global, self.model.d_tier, self.max_tiers)?;
        let total = batch.len();
        let mb_size = self.config.mini_batch_size.min(total);

        let before = self.updates;
        let mut sum = RolloutMetrics::default();
        let mut order: Vec<usize> = (0..total).collect();

        'epochs: for _ in 0..self.config.epochs_per_batch {
            self.shuffle.shuffle(&mut order);
            for chunk in order.chunks(mb_size) {
                let record = self.train_indices(batch, chunk)?;
                if sum.record(&record) {
                    break 'epochs;
                }
            }
        }

        let metrics = sum.finish();
        if self.updates - before != metrics.applied_minibatches as u64 {
            return Err(TrainError::InvalidConfig(
                "PPO Adam step count mismatch".into(),
            ));
        }
        Ok(metrics)
    }
}

#[cfg(test)]
#[path = "burn_ppo_tests.rs"]
mod burn_ppo_tests;
