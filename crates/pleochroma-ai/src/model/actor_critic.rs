//! Set-attention actor-critic network for continuous angle control and value estimation.
//!
//! # Heads and the composed policy mean
//!
//! After the transformer stack and a final `LayerNorm`, the network reads physical sensitivities
//! and a separate residual action, alongside its value and gain estimates:
//!
//! - **Sensitivities** (`sens_head`, `d_model -> N_COMPONENTS`, one prediction per tier): how much
//!   each objective component changes per degree of that tier, in the order windowing, extinction,
//!   brilliance loss, yield loss, lighter-tone loss, deeper-tone loss, and unweighted shape
//!   distance times 100. The values are raw head outputs (no activation).
//! - **Action residual** (`action_head`, `d_model -> 1`, per tier): a learned pre-squash correction
//!   to the sensitivity direction, initially zero. It can express useful coordinated moves even
//!   when every local derivative is zero, without falsifying the physical sensitivity targets.
//! - **Value and gain** (`critic_head` and `gain_head`, both `d_model -> 1`) on the same pooled
//!   vector: the context token plus the mean of the tier tokens. The value is the baseline `V(s)`;
//!   the gain is the predicted score drop (points) of the oracle step at this state.
//! - **Log-std**: three raw values (crown, pavilion, girdle or other), state-independent.
//!
//! The sensitivity part of the policy mean is composed: the global token carries the objective's
//! weight fractions at [`WEIGHT_FRACTION_INDEX`], and [`compose_mean`] weights each tier's
//! sensitivities with them (`g_k = sum_c frac[c] * sens[k][c]`) and normalizes by the steepest
//! mobile tier. A score-slope floor keeps nearly flat predictions producing proportionally small
//! actions rather than an unstable full-scale direction. Above the floor the steepest tier sits at
//! `-MEAN_BOUND` or `+MEAN_BOUND` in pre-squash units. The action residual is then added on mobile
//! tiers only; the final mean is unbounded, while the environment's `tanh` still bounds the step.
//! One optimizer network serves every objective preset and any custom weighting. Retarget and
//! optimizer artifacts remain distinct capabilities. The Burn twin (`training::burn_model`)
//! composes the same way with the same operation order.
//!
//! Conventions shared with the environments and the trainer: angles are in degrees and **signed**
//! (crown tiers positive, pavilion tiers negative); the sampler draws a raw value around the mean
//! and [`GaussianPolicy::squash`] maps it through `tanh` into a degree step. A final `LayerNorm`
//! normalises every token after the last transformer block; the value and gain heads pool, and the
//! sensitivity head reads, the normalised tokens.

use super::{
    network::{
        InferenceScratch, LayerNorm, Linear, MlpBlock, ModelError, MultiHeadAttention, gelu,
    },
    weights::WeightError,
};
use crate::env::{
    ContinuousTierAction, GLOBAL_DIM, GemstoneObservation, GlobalFeature, MOBILITY_INDEX,
    N_COMPONENTS, TIER_DIM, TierFeature, WEIGHT_FRACTION_INDEX,
};
use serde::{Deserialize, Serialize};

fn with_observation_rows<T>(
    observation: &GemstoneObservation,
    scratch: &mut InferenceScratch,
    forward: impl FnOnce(
        std::slice::Iter<'_, [f32; TIER_DIM]>,
        &[f32],
        &mut InferenceScratch,
    ) -> Result<T, ModelError>,
) -> Result<T, ModelError> {
    let mut packed = std::mem::take(&mut scratch.observation);
    observation.flatten_into(observation.tiers.len(), &mut packed);
    let (global, tiers) = packed.split_at(GLOBAL_DIM);
    let result = forward(tiers.as_chunks::<TIER_DIM>().0.iter(), global, scratch);
    scratch.observation = packed;
    result
}

// The policy distribution lives in `policy`; these re-exports keep its items reachable here.
pub use super::policy::{
    BLOCK_TYPE_INDEX, GaussianPolicy, HALF_LN_2PI, HALF_LN_2PI_E, LOG_STD_INIT, LOG_STD_MAX,
    LOG_STD_MIN, LOG_STD_SLOTS, block_slot, bounded_log_std, compose_mean_masked, log_std_raw_init,
};

/// Everything one forward pass of the network produces.
#[derive(Debug, Clone, PartialEq)]
pub struct ForwardOutput {
    /// The per-tier Gaussian: sensitivity direction plus action residual (pre-squash)
    /// and the block's bounded log-std. Immobile means are zero.
    pub policy: GaussianPolicy,
    /// The value baseline `V(s)`.
    pub value: f32,
    /// Per tier, the predicted component slopes (points per degree), `[n_tiers][N_COMPONENTS]`,
    /// the raw head outputs.
    pub sensitivities: Vec<[f32; N_COMPONENTS]>,
    /// Predicted score drop of the oracle step at this state, in points.
    pub gain: f32,
}

/// Permutation-invariant Geometric Set Attention network for arbitrary gemstone tier counts.
///
/// Models inter-tier reflection and refraction coupling via Multi-Head Self-Attention,
/// supports variable-tier stones dynamically, and provides physical kinematic safety projections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GemstoneSetAttentionNetwork {
    /// Projection layer from per-tier features into hidden dimension.
    pub tier_proj: Linear,
    /// Projection layer from global features into hidden dimension.
    pub global_proj: Linear,
    /// Multi-head self-attention layers across tier tokens and context token.
    pub attn_layers: Vec<MultiHeadAttention>,
    /// Pre-attention `LayerNorm` layers.
    pub pre_attn_norms: Vec<LayerNorm>,
    /// Post-attention `LayerNorm` layers.
    pub post_attn_norms: Vec<LayerNorm>,
    /// MLP feedforward blocks.
    pub mlp_blocks: Vec<MlpBlock>,
    /// `LayerNorm` applied to every token (context token included) after the last block.
    ///
    /// A pre-LN stack leaves the residual stream un-normalised; without this norm the heads
    /// would read a scale that grows with depth and training.
    pub final_norm: LayerNorm,
    /// Value function head predicting scalar state baseline V(s) from the pooled vector.
    pub critic_head: Linear,
    /// Sensitivity head (`d_model -> N_COMPONENTS`): per tier, the predicted slope of each
    /// objective component per degree of that tier. These define the sensitivity part of the
    /// policy mean; the residual action head supplies its separate correction.
    pub sens_head: Linear,
    /// Per-tier pre-squash action residual, initialized to zero and masked on immobile tiers.
    pub action_head: Linear,
    /// Gain head (`d_model -> 1`) on the same pooled vector as the critic: the predicted score
    /// drop of the oracle step at this state, in points.
    pub gain_head: Linear,
    /// Raw state-independent log standard deviation per block: crown, pavilion, girdle or other
    /// (see [`block_slot`]). The policy uses [`bounded_log_std`] of each value.
    pub log_std_raw: [f32; LOG_STD_SLOTS],
    /// Model hidden dimension.
    pub d_model: usize,
    /// Number of attention heads.
    pub num_heads: usize,
    /// Tier feature input dimension.
    pub d_tier: usize,
    /// Global feature input dimension.
    pub d_global: usize,
}

/// Residual add `a += b`, refusing mismatched widths instead of silently truncating.
fn add_in_place(a: &mut [f32], b: &[f32]) -> Result<(), ModelError> {
    if a.len() != b.len() {
        return Err(ModelError::Dimension {
            what: "residual branch",
            expected: a.len(),
            got: b.len(),
        });
    }
    for (x, y) in a.iter_mut().zip(b) {
        *x += y;
    }
    Ok(())
}

/// First (and only) output of a one-wide head.
fn head_scalar(out: &[f32], what: &'static str) -> Result<f32, ModelError> {
    out.first().copied().ok_or(ModelError::Dimension {
        what,
        expected: 1,
        got: 0,
    })
}

/// The `N_COMPONENTS` outputs of the sensitivity head for one tier.
fn sensitivity_row(out: &[f32]) -> Result<[f32; N_COMPONENTS], ModelError> {
    <[f32; N_COMPONENTS]>::try_from(out).map_err(|_| ModelError::Dimension {
        what: "sensitivity head output",
        expected: N_COMPONENTS,
        got: out.len(),
    })
}

/// The objective's six normalized optical, yield and selected-tone coefficients followed by
/// the raw shape coefficient, read from the global token at [`WEIGHT_FRACTION_INDEX`].
fn weight_fractions(global_token: &[f32]) -> Result<[f32; N_COMPONENTS], ModelError> {
    let end = WEIGHT_FRACTION_INDEX + N_COMPONENTS;
    global_token
        .get(WEIGHT_FRACTION_INDEX..end)
        .and_then(|slice| <[f32; N_COMPONENTS]>::try_from(slice).ok())
        .ok_or(ModelError::Dimension {
            what: "global token weight fractions",
            expected: end,
            got: global_token.len(),
        })
}

/// The vector the critic and gain heads read: the context token plus the mean of the tier tokens
/// (`tokens[0]` is the context token; the tier tokens follow).
fn pool(tokens: &[Vec<f32>]) -> Vec<f32> {
    let n_tiers = (tokens.len() - 1) as f32;
    let mut pooled = tokens[0].clone();
    for tok in &tokens[1..] {
        for (p, &v) in pooled.iter_mut().zip(tok) {
            *p += v / n_tiers;
        }
    }
    pooled
}

impl GemstoneSetAttentionNetwork {
    /// Construct a Xavier-initialized network with a zero-initialized action residual head.
    ///
    /// # Errors
    /// [`WeightError::Invalid`] for token widths missing required features, zero hidden width or
    /// head count, head divisibility errors or parameter shapes exceeding representable sizes.
    pub fn new(
        d_tier: usize,
        d_global: usize,
        d_model: usize,
        num_heads: usize,
        num_layers: usize,
        seed: u64,
    ) -> Result<Self, WeightError> {
        Self::validate_architecture(d_tier, d_global, d_model, num_heads, num_layers)?;
        Ok(Self::build(
            d_tier, d_global, d_model, num_heads, num_layers, seed,
        ))
    }

    /// Construct using validated dimensions or a fixed supported model tier.
    fn build(
        d_tier: usize,
        d_global: usize,
        d_model: usize,
        num_heads: usize,
        num_layers: usize,
        seed: u64,
    ) -> Self {
        let tier_proj = Linear::init_xavier(d_tier, d_model, seed ^ 0x1111_1111);
        let global_proj = Linear::init_xavier(d_global, d_model, seed ^ 0x2222_2222);

        let mut attn_layers = Vec::with_capacity(num_layers);
        let mut pre_attn_norms = Vec::with_capacity(num_layers);
        let mut post_attn_norms = Vec::with_capacity(num_layers);
        let mut mlp_blocks = Vec::with_capacity(num_layers);

        for i in 0..num_layers {
            let layer_seed = seed ^ ((i as u64 + 1) * 0x9E37_79B9);
            attn_layers.push(MultiHeadAttention::build(d_model, num_heads, layer_seed));
            pre_attn_norms.push(LayerNorm::new(d_model));
            post_attn_norms.push(LayerNorm::new(d_model));
            mlp_blocks.push(MlpBlock::new(
                d_model,
                d_model * 2,
                layer_seed ^ 0x5555_AAAA,
            ));
        }

        Self {
            tier_proj,
            global_proj,
            attn_layers,
            pre_attn_norms,
            post_attn_norms,
            mlp_blocks,
            final_norm: LayerNorm::new(d_model),
            critic_head: Linear::init_xavier(d_model, 1, seed ^ 0xCCCC_DDDD),
            sens_head: Linear::init_xavier(d_model, N_COMPONENTS, seed ^ 0xAAAA_BBBB),
            action_head: Linear {
                weights: vec![0.0; d_model],
                biases: vec![0.0],
                in_features: d_model,
                out_features: 1,
            },
            gain_head: Linear::init_xavier(d_model, 1, seed ^ 0x6A1A_6A1A),
            log_std_raw: [log_std_raw_init(); LOG_STD_SLOTS],
            d_model,
            num_heads,
            d_tier,
            d_global,
        }
    }

    /// Total number of trainable parameters: weights, biases, layer-norm scales and shifts
    /// (the final norm included), and the three raw log-std values.
    ///
    /// Closed form for `d = d_model`, `L` layers: `(d_tier + 1) d + (d_global + 1) d +
    /// L (8 d^2 + 11 d) + (d + 1)` critic `+ (d + 1) N_COMPONENTS` sensitivity head
    /// `+ (d + 1)` gain head `+ (d + 1)` action residual `+ 2 d` final norm `+ 3` raw log-std.
    #[must_use]
    pub fn param_count(&self) -> usize {
        self.tier_proj.param_count()
            + self.global_proj.param_count()
            + self.critic_head.param_count()
            + self.sens_head.param_count()
            + self.action_head.param_count()
            + self.gain_head.param_count()
            + self.final_norm.param_count()
            + self.log_std_raw.len()
            + self
                .attn_layers
                .iter()
                .map(MultiHeadAttention::param_count)
                .sum::<usize>()
            + self
                .pre_attn_norms
                .iter()
                .map(LayerNorm::param_count)
                .sum::<usize>()
            + self
                .post_attn_norms
                .iter()
                .map(LayerNorm::param_count)
                .sum::<usize>()
            + self
                .mlp_blocks
                .iter()
                .map(MlpBlock::param_count)
                .sum::<usize>()
    }

    /// Forward pass for any number of tiers. Zero tiers is valid: the policy is then empty and
    /// the value comes from the context token alone.
    ///
    /// - `tier_tokens`: per-tier feature vectors, shape `[N, d_tier]`.
    /// - `global_token`: global context feature vector, shape `[d_global]`; its entries from
    ///   [`WEIGHT_FRACTION_INDEX`] on are the objective's coefficients: six normalized optical,
    ///   yield and selected-tone weights followed by the raw shape weight.
    ///
    /// Returns the [`GaussianPolicy`] (sensitivity direction plus learned pre-squash residual
    /// for every mobile tier, and the block's [`bounded_log_std`], read from entry
    /// [`BLOCK_TYPE_INDEX`] of the input token) and the value baseline `V(s)`. Use
    /// [`Self::forward_full`] for the sensitivities and the gain as well.
    ///
    /// # Errors
    /// [`ModelError::Dimension`] when a token's length is not `d_tier` or `d_global`, the global
    /// token is too short to carry the weight fractions, or the layer widths disagree.
    pub fn forward(
        &self,
        tier_tokens: &[Vec<f32>],
        global_token: &[f32],
    ) -> Result<(GaussianPolicy, f32), ModelError> {
        self.forward_with_scratch(tier_tokens, global_token, &mut InferenceScratch::default())
    }

    /// [`Self::forward`] with caller-owned softmax buffers, for rollout loops that run the
    /// network thousands of times per iteration.
    ///
    /// # Errors
    /// Same as [`Self::forward`].
    pub fn forward_with_scratch(
        &self,
        tier_tokens: &[Vec<f32>],
        global_token: &[f32],
        scratch: &mut InferenceScratch,
    ) -> Result<(GaussianPolicy, f32), ModelError> {
        let out = self.forward_full_with_scratch(tier_tokens, global_token, scratch)?;
        Ok((out.policy, out.value))
    }

    /// [`Self::forward`] returning the per-tier sensitivities and the gain prediction as well.
    ///
    /// # Errors
    /// Same as [`Self::forward`].
    pub fn forward_full(
        &self,
        tier_tokens: &[Vec<f32>],
        global_token: &[f32],
    ) -> Result<ForwardOutput, ModelError> {
        self.forward_full_with_scratch(tier_tokens, global_token, &mut InferenceScratch::default())
    }

    /// [`Self::forward_full`] with caller-owned softmax buffers (see
    /// [`Self::forward_with_scratch`]).
    ///
    /// # Errors
    /// Same as [`Self::forward`].
    pub fn forward_full_with_scratch(
        &self,
        tier_tokens: &[Vec<f32>],
        global_token: &[f32],
        scratch: &mut InferenceScratch,
    ) -> Result<ForwardOutput, ModelError> {
        self.forward_rows(tier_tokens.iter().map(Vec::as_slice), global_token, scratch)
    }

    /// Policy and value from an observation, reusing contiguous token and attention storage.
    ///
    /// # Errors
    /// Same as [`Self::forward`].
    pub fn forward_observation_with_scratch(
        &self,
        observation: &GemstoneObservation,
        scratch: &mut InferenceScratch,
    ) -> Result<(GaussianPolicy, f32), ModelError> {
        with_observation_rows(observation, scratch, |tiers, global, scratch| {
            let out = self.forward_rows(tiers.map(|row| &row[..]), global, scratch)?;
            Ok((out.policy, out.value))
        })
    }

    /// Deterministic policy means from an observation, reusing contiguous token and attention
    /// storage.
    ///
    /// # Errors
    /// Same as [`Self::forward_mean_with_scratch`].
    pub fn forward_observation_mean_with_scratch(
        &self,
        observation: &GemstoneObservation,
        scratch: &mut InferenceScratch,
    ) -> Result<Vec<f32>, ModelError> {
        with_observation_rows(observation, scratch, |tiers, global, scratch| {
            self.forward_mean_rows(tiers.map(|row| &row[..]), global, scratch)
        })
    }

    fn forward_rows<'a>(
        &self,
        tier_tokens: impl ExactSizeIterator<Item = &'a [f32]> + Clone,
        global_token: &[f32],
        scratch: &mut InferenceScratch,
    ) -> Result<ForwardOutput, ModelError> {
        let tokens = self.encode(tier_tokens.clone(), global_token, scratch)?;
        let fractions = weight_fractions(global_token)?;
        let pooled = pool(&tokens);
        let value = head_scalar(&self.critic_head.forward(&pooled)?, "critic head output")?;
        let gain = head_scalar(&self.gain_head.forward(&pooled)?, "gain head output")?;

        let bounded = self.log_std_raw.map(bounded_log_std);
        let log_std = tier_tokens
            .clone()
            .map(|input| {
                let block = input.get(BLOCK_TYPE_INDEX).copied().unwrap_or(0.0);
                bounded[block_slot(block)]
            })
            .collect();
        let (mean, sensitivities) = self.action_heads(&tokens[1..], tier_tokens, &fractions)?;
        Ok(ForwardOutput {
            policy: GaussianPolicy { mean, log_std },
            value,
            sensitivities,
            gain,
        })
    }

    /// Policy means for deterministic actions and externally scaled exploration.
    ///
    /// # Errors
    /// Returns the actor input and layer dimension errors described by [`Self::forward`].
    pub fn forward_mean_with_scratch(
        &self,
        tier_tokens: &[Vec<f32>],
        global_token: &[f32],
        scratch: &mut InferenceScratch,
    ) -> Result<Vec<f32>, ModelError> {
        self.forward_mean_rows(tier_tokens.iter().map(Vec::as_slice), global_token, scratch)
    }

    fn forward_mean_rows<'a>(
        &self,
        tier_tokens: impl ExactSizeIterator<Item = &'a [f32]> + Clone,
        global_token: &[f32],
        scratch: &mut InferenceScratch,
    ) -> Result<Vec<f32>, ModelError> {
        let tokens = self.encode(tier_tokens.clone(), global_token, scratch)?;
        let fractions = weight_fractions(global_token)?;
        Ok(self.action_heads(&tokens[1..], tier_tokens, &fractions)?.0)
    }

    fn encode<'a>(
        &self,
        tier_tokens: impl ExactSizeIterator<Item = &'a [f32]>,
        global_token: &[f32],
        scratch: &mut InferenceScratch,
    ) -> Result<Vec<Vec<f32>>, ModelError> {
        let mut tokens = self.embed(tier_tokens, global_token)?;
        self.run_blocks(&mut tokens, scratch)?;
        for tok in &mut tokens {
            *tok = self.final_norm.forward(tok)?;
        }
        Ok(tokens)
    }

    fn action_heads<'a>(
        &self,
        encoded: &[Vec<f32>],
        tier_tokens: impl Iterator<Item = &'a [f32]>,
        fractions: &[f32; N_COMPONENTS],
    ) -> Result<(Vec<f32>, Vec<[f32; N_COMPONENTS]>), ModelError> {
        let sensitivities = encoded
            .iter()
            .map(|tok| sensitivity_row(&self.sens_head.forward(tok)?))
            .collect::<Result<Vec<_>, _>>()?;
        let mobile: Vec<bool> = tier_tokens
            .map(|token| token.get(MOBILITY_INDEX).copied().unwrap_or(0.0) > 0.5)
            .collect();
        let mut mean = compose_mean_masked(&sensitivities, fractions, &mobile);
        for ((value, tok), movable) in mean.iter_mut().zip(encoded).zip(mobile) {
            if movable {
                *value += head_scalar(&self.action_head.forward(tok)?, "action head output")?;
            }
        }
        Ok((mean, sensitivities))
    }

    /// The context token followed by one fused token per tier: `[1 + N][d_model]`.
    fn embed<'a>(
        &self,
        tier_tokens: impl ExactSizeIterator<Item = &'a [f32]>,
        global_token: &[f32],
    ) -> Result<Vec<Vec<f32>>, ModelError> {
        let ctx_emb: Vec<f32> = self
            .global_proj
            .forward(global_token)?
            .into_iter()
            .map(gelu)
            .collect();

        let mut tokens = Vec::with_capacity(tier_tokens.len() + 1);
        tokens.push(ctx_emb.clone()); // Token 0: Global Context / CLS token

        for t in tier_tokens {
            let t_raw = self.tier_proj.forward(t)?;
            if t_raw.len() != ctx_emb.len() {
                return Err(ModelError::Dimension {
                    what: "tier embedding width",
                    expected: ctx_emb.len(),
                    got: t_raw.len(),
                });
            }
            tokens.push(
                t_raw
                    .into_iter()
                    .zip(&ctx_emb)
                    .map(|(x, c)| gelu(x + c))
                    .collect(),
            );
        }
        Ok(tokens)
    }

    /// The pre-LN transformer stack over `tokens` (`[1 + N, d_model]`, context token first), in
    /// place.
    fn run_blocks(
        &self,
        tokens: &mut [Vec<f32>],
        scratch: &mut InferenceScratch,
    ) -> Result<(), ModelError> {
        if self.pre_attn_norms.len() != self.attn_layers.len()
            || self.post_attn_norms.len() != self.attn_layers.len()
            || self.mlp_blocks.len() != self.attn_layers.len()
        {
            return Err(ModelError::Structure(
                "layer vectors have different lengths",
            ));
        }
        for i in 0..self.attn_layers.len() {
            let normed = tokens
                .iter()
                .map(|tok| self.pre_attn_norms[i].forward(tok))
                .collect::<Result<Vec<_>, _>>()?;
            let attn_out = self.attn_layers[i].forward_with_scratch(&normed, scratch)?;
            for (tok, att) in tokens.iter_mut().zip(&attn_out) {
                add_in_place(tok, att)?;
            }

            for tok in &mut *tokens {
                let normed_tok = self.post_attn_norms[i].forward(tok)?;
                let ffn_out = self.mlp_blocks[i].forward(&normed_tok)?;
                add_in_place(tok, &ffn_out)?;
            }
        }
        Ok(())
    }

    /// Clamps proposed deltas to the sign-preserving angle and step limits. Mobility comes from
    /// the observation token: pinned, flat and projected-away tiers stay visible to attention but
    /// get neither a policy mean nor an action. The target critical angle is unused and kept in
    /// the signature; the material score decides whether a safe pavilion move helps.
    pub fn project_actions(
        action: &mut ContinuousTierAction,
        tiers: &[TierFeature],
        _target_crit_deg: f32,
        max_step_deg: f64,
    ) {
        for (i, delta) in action.deltas_deg.iter_mut().enumerate() {
            let Some(t) = tiers.get(i) else {
                *delta = 0.0;
                continue;
            };
            if t.is_mobile <= 0.5 || !delta.is_finite() {
                *delta = 0.0;
                continue;
            }
            let current = f64::from(t.angle_deg);
            let min_safe = crate::env::MIN_SAFE_CANDIDATE_ANGLE_DEG;
            let max_safe = crate::env::MAX_SAFE_CANDIDATE_ANGLE_DEG;
            // Preserve the sign of each facet. Intersect the observation's explicit signed limits
            // with physical safety bounds; an empty range or an out-of-range source is not repaired
            // by replacing the sampled move with an automatic correction.
            let (safe_lo, safe_hi) = if current.is_sign_negative() {
                (-max_safe, -min_safe)
            } else {
                (min_safe, max_safe)
            };
            let has_tier_bounds = t.min_angle_deg.is_finite()
                && t.max_angle_deg.is_finite()
                && t.min_angle_deg <= t.max_angle_deg;
            let (lo, hi) = if has_tier_bounds {
                (
                    safe_lo.max(f64::from(t.min_angle_deg)),
                    safe_hi.min(f64::from(t.max_angle_deg)),
                )
            } else {
                (safe_lo, safe_hi)
            };
            if lo < hi && (lo..=hi).contains(&current) {
                let step_bound = if max_step_deg.is_finite() {
                    max_step_deg.abs()
                } else {
                    0.0
                };
                let step = delta.clamp(-step_bound, step_bound);
                let candidate = current + step;
                // Retain an already-feasible request bit for bit: adding the current angle
                // and subtracting it again can round away low bits of a verified teacher step.
                *delta = if (lo..=hi).contains(&candidate) {
                    step
                } else {
                    candidate.clamp(lo, hi) - current
                };
            } else {
                *delta = 0.0;
            }
        }
    }
}

/// Predefined model sizing tiers for gemstone set attention policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ModelTier {
    /// Small (S): ~239k parameters.
    Small,
    /// Medium (M): ~368k parameters, the default balanced tier.
    #[default]
    Medium,
    /// Large (L): ~1.06M parameters.
    Large,
    /// Extra Large (XL): ~4.23M parameters.
    ExtraLarge,
    /// Extra Extra Large (XXL): ~11.08M parameters.
    ExtraExtraLarge,
}

impl ModelTier {
    /// Returns (`d_model`, `num_heads`, `num_layers`) for this tier.
    #[must_use]
    pub const fn config(self) -> (usize, usize, usize) {
        match self {
            Self::Small => (48, 4, 2),
            Self::Medium => (64, 4, 3),
            Self::Large => (128, 8, 4),
            Self::ExtraLarge => (256, 8, 6),
            Self::ExtraExtraLarge => (384, 12, 8),
        }
    }

    /// Approximate parameter count for this tier, rounded to tens; a test checks it against
    /// [`GemstoneSetAttentionNetwork::param_count`] within 10 %.
    ///
    /// Computed for the current observation dimensions and the
    /// seven-component sensitivity head, for `d = d_model` and `L` layers: `(d_tier + 1) d +
    /// (d_global + 1) d + L (8 d^2 + 11 d) + (d + 1)` critic `+ (d + 1) N_COMPONENTS` sensitivity
    /// head `+ (d + 1)` gain head `+ (d + 1)` action residual `+ 2 d` final norm
    /// `+ 3` raw log-std values.
    #[must_use]
    pub const fn param_count_approx(self) -> usize {
        let (d, _, layers) = self.config();
        let exact = (TierFeature::FEATURE_DIM + GlobalFeature::FEATURE_DIM + 2) * d
            + layers * (8 * d * d + 11 * d)
            + (d + 1) * (N_COMPONENTS + 3)
            + 2 * d
            + LOG_STD_SLOTS;
        ((exact + 5) / 10) * 10
    }

    /// Short label string: "S", "M", "L", "XL", "XXL".
    #[must_use]
    pub const fn code_str(self) -> &'static str {
        match self {
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
            Self::ExtraLarge => "XL",
            Self::ExtraExtraLarge => "XXL",
        }
    }

    /// Parse loose string ("s", "small", "m", "medium", "l", "large", "xl", "xxl").
    #[must_use]
    pub fn from_str_loose(s: &str) -> Option<Self> {
        let clean = s.trim().to_ascii_uppercase();
        match clean.as_str() {
            "S" | "SMALL" => Some(Self::Small),
            "M" | "MEDIUM" => Some(Self::Medium),
            "L" | "LARGE" => Some(Self::Large),
            "XL" | "EXTRALARGE" | "EXTRA_LARGE" => Some(Self::ExtraLarge),
            "XXL" | "EXTRAEXTRALARGE" | "EXTRA_EXTRA_LARGE" => Some(Self::ExtraExtraLarge),
            _ => None,
        }
    }

    /// Instantiates a network with Xavier weights for this tier.
    ///
    /// Infallible: every tier configuration satisfies the network's structural rules.
    #[must_use]
    pub fn init_network(self, seed: u64) -> GemstoneSetAttentionNetwork {
        let (d_model, num_heads, num_layers) = self.config();
        GemstoneSetAttentionNetwork::build(
            TierFeature::FEATURE_DIM,
            GlobalFeature::FEATURE_DIM,
            d_model,
            num_heads,
            num_layers,
            seed,
        )
    }
}

#[cfg(test)]
#[path = "actor_critic_tests.rs"]
mod tests;
