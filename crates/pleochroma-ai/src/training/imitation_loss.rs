use super::{
    BurnForward, COSINE_EPS, COUNT_CLAMP_MAX, HUBER_DELTA, ImitationConfig, LabelTensors,
    LossSupport, NORM_SQ_EPS, Tensor,
};

fn mean(sum: Tensor<1>, global: Option<usize>, local: impl FnOnce() -> Tensor<1>) -> Tensor<1> {
    match global {
        Some(count) => sum.div_scalar((count as f32).clamp(1.0, COUNT_CLAMP_MAX)),
        None => sum / local().clamp(1.0, COUNT_CLAMP_MAX),
    }
}

fn norm_sq(action: &Tensor<2>) -> Tensor<2> {
    (action.clone() * action.clone()).sum_dim(1)
}

/// Raw targets and the exact device masks shared by the objective and its support pass.
pub(super) struct ActionLabels {
    pub(super) target: Tensor<2>,
    pub(super) positive_mask: Tensor<2>,
    pub(super) failed: Tensor<2>,
}

impl ActionLabels {
    pub(super) fn new(target: Tensor<2>, mask: Tensor<2>, rejected: Tensor<2>) -> Self {
        let positive_mask = mask.clone() * rejected.clone().mul_scalar(-1.0).add_scalar(1.0);
        let failed = target.clone() * mask * rejected;
        Self {
            target,
            positive_mask,
            failed,
        }
    }

    pub(super) fn support(&self) -> [Tensor<1>; 4] {
        let positive_rows = self.positive_mask.clone().sum_dim(1).clamp(0.0, 1.0);
        let positive = self.target.clone() * self.positive_mask.clone();
        let positive_norm = norm_sq(&positive);
        [
            positive_rows.clone().sum(),
            (positive_rows * positive_norm.clone().greater_elem(NORM_SQ_EPS).float()).sum(),
            positive_norm.greater_elem(0.0).float().sum(),
            norm_sq(&self.failed)
                .greater_elem(NORM_SQ_EPS)
                .float()
                .sum(),
        ]
    }
}

/// Masked mean squared error of the sensitivities,
/// `sum(mask * (hat - target)^2) / max(sum mask, 1)`, shape `[1]`; exactly `0` when the mask is
/// empty.
#[cfg(test)]
pub(super) fn masked_sens_mse(hat: Tensor<3>, target: Tensor<3>, mask: Tensor<3>) -> Tensor<1> {
    masked_sens_mse_normalized(hat, target, mask, None)
}

fn masked_sens_mse_normalized(
    hat: Tensor<3>,
    target: Tensor<3>,
    mask: Tensor<3>,
    global: Option<usize>,
) -> Tensor<1> {
    let diff = hat - target;
    let sum = (diff.clone() * diff * mask.clone()).sum();
    mean(sum, global, || mask.sum())
}

/// Robust masked Huber regression for noisy finite-difference component labels, averaged
/// **per sample**.
///
/// A design with many labelled tiers (or many supported components) must not dominate the
/// gradient over a small design: each sample contributes one term, and samples without any
/// label are excluded from the divisor, so a batch without labels gives exactly zero. This is
/// the same weighting as balanced action Huber and bounded direction discrepancy.
/// The raw masked MSE remains a separately
/// reported per-entry diagnostic and is not optimized.
#[cfg(test)]
pub(super) fn masked_sens_huber(hat: Tensor<3>, target: Tensor<3>, mask: Tensor<3>) -> Tensor<1> {
    masked_sens_huber_normalized(hat, target, mask, None)
}

fn masked_sens_huber_normalized(
    hat: Tensor<3>,
    target: Tensor<3>,
    mask: Tensor<3>,
    global: Option<usize>,
) -> Tensor<1> {
    // `[batch, tiers, components]`: sum tiers first, then components, leaving one total per
    // sample as `[batch, 1, 1]`.
    let n_per_sample = mask.clone().sum_dim(1).sum_dim(2);
    let abs_error = ((hat - target) * mask).abs();
    let quadratic = abs_error.clone().clamp(0.0, HUBER_DELTA);
    let linear = abs_error - quadratic.clone();
    let error = (quadratic.clone() * quadratic).mul_scalar(0.5) + linear.mul_scalar(HUBER_DELTA);
    let per_sample = error.sum_dim(1).sum_dim(2) / n_per_sample.clone().clamp(1.0, COUNT_CLAMP_MAX);
    let labelled = n_per_sample.clamp(0.0, 1.0);
    mean((per_sample * labelled.clone()).sum(), global, || {
        labelled.sum()
    })
}

/// Per-sample masked cosine between the predicted and the target direction.
///
/// Inputs are `[batch, max_tiers]`. Returns `(cosine, cos_loss)`, both `[1]`: the mean cosine
/// and `1 - cosine` over the samples with at least one masked tier. Other samples are left out
/// of the divisor, so a batch without any direction label gives exactly `(0, 0)`.
#[cfg(test)]
pub(super) fn masked_cosine(
    hat: Tensor<2>,
    target: Tensor<2>,
    mask: Tensor<2>,
) -> (Tensor<1>, Tensor<1>) {
    masked_cosine_normalized(hat, target, mask, None)
}

fn masked_cosine_normalized(
    hat: Tensor<2>,
    target: Tensor<2>,
    mask: Tensor<2>,
    global: Option<usize>,
) -> (Tensor<1>, Tensor<1>) {
    let hat = hat * mask.clone();
    let target = target * mask.clone();
    let dot = (hat.clone() * target.clone()).sum_dim(1);
    let target_norm_sq = norm_sq(&target);
    let has_direction =
        mask.sum_dim(1).clamp(0.0, 1.0) * target_norm_sq.clone().greater_elem(NORM_SQ_EPS).float();
    let norm_hat = (hat.clone() * hat)
        .sum_dim(1)
        .add_scalar(NORM_SQ_EPS)
        .sqrt();
    let norm_target = target_norm_sq.sqrt();
    let cosine = dot / (norm_hat * norm_target).add_scalar(COSINE_EPS);
    let cosine_sum = (cosine * has_direction.clone()).sum();
    let loss = mean(
        has_direction.clone().sum() - cosine_sum.clone(),
        global,
        || has_direction.clone().sum(),
    );
    (mean(cosine_sum, global, || has_direction.sum()), loss)
}

/// Masked Huber regression averaged over labelled entries.
///
/// Predictions have shape `[batch, values]`; the `[1]` loss is exactly zero for an empty mask.
#[cfg(test)]
pub(super) fn masked_huber(hat: Tensor<2>, target: Tensor<2>, mask: Tensor<2>) -> Tensor<1> {
    masked_huber_normalized(hat, target, mask, None)
}

fn masked_huber_normalized(
    hat: Tensor<2>,
    target: Tensor<2>,
    mask: Tensor<2>,
    global: Option<usize>,
) -> Tensor<1> {
    let abs_error = ((hat - target) * mask.clone()).abs();
    // Quadratic up to the knee, linear beyond it: `0.5 q^2 + delta (a - q)`, `q = min(a, delta)`.
    let quadratic = abs_error.clone().clamp(0.0, HUBER_DELTA);
    let linear = abs_error - quadratic.clone();
    let sum =
        ((quadratic.clone() * quadratic).mul_scalar(0.5) + linear.mul_scalar(HUBER_DELTA)).sum();
    mean(sum, global, || mask.sum())
}

/// Give each verified move equal weight, and split its weight equally between moving and
/// stationary coordinates when both exist.
///
/// Pooling all coordinates would dilute a sparse move
/// by the number of stationary tiers and give larger designs more weight. Tiny nonzero targets
/// retain their physical amplitude: neither this loss nor its gradient normalizes them to one.
#[cfg(test)]
pub(super) fn balanced_action_huber(
    hat: Tensor<2>,
    target: Tensor<2>,
    mask: Tensor<2>,
) -> Tensor<1> {
    balanced_action_huber_normalized(hat, target, mask, None)
}

fn balanced_action_huber_normalized(
    hat: Tensor<2>,
    target: Tensor<2>,
    mask: Tensor<2>,
    global: Option<usize>,
) -> Tensor<1> {
    let moving = target.clone().abs().greater_elem(0.0).float() * mask.clone();
    let stationary = mask.clone() - moving.clone();
    let abs_error = ((hat - target) * mask.clone()).abs();
    let quadratic = abs_error.clone().clamp(0.0, HUBER_DELTA);
    let linear = abs_error - quadratic.clone();
    let error = (quadratic.clone() * quadratic).mul_scalar(0.5) + linear.mul_scalar(HUBER_DELTA);
    let moving_count = moving.clone().sum_dim(1);
    let stationary_count = stationary.clone().sum_dim(1);
    let moving_loss =
        (error.clone() * moving).sum_dim(1) / moving_count.clone().clamp(1.0, COUNT_CLAMP_MAX);
    let stationary_loss =
        (error * stationary).sum_dim(1) / stationary_count.clone().clamp(1.0, COUNT_CLAMP_MAX);
    let groups = moving_count.clamp(0.0, 1.0) + stationary_count.clamp(0.0, 1.0);
    let per_sample = (moving_loss + stationary_loss) / groups.clamp(1.0, 2.0);
    mean(per_sample.sum(), global, || {
        mask.sum_dim(1).clamp(0.0, 1.0).sum()
    })
}

/// Bounded vector discrepancy for direction supervision, averaged over nonzero verified moves.
///
/// `||a-y||^2 / max(1, ||a||^2 + ||y||^2)` lies in `[0, 2]`, is zero at the verified move,
/// and has a finite gradient at a zero prediction. The denominator is differentiated as well;
/// for a positive rescaling `a = k*y`, the unique minimum remains `k = 1` (no scale ambiguity).
/// The floor of 1 is in action-fraction units, so a tiny teacher move gives a tiny squared error
/// rather than a unit-direction error with a large cosine gradient. Raw cosine is a diagnostic
/// only.
#[cfg(test)]
pub(super) fn bounded_direction_loss(
    hat: Tensor<2>,
    target: Tensor<2>,
    mask: Tensor<2>,
) -> Tensor<1> {
    bounded_direction_loss_normalized(hat, target, mask, None)
}

fn bounded_direction_loss_normalized(
    hat: Tensor<2>,
    target: Tensor<2>,
    mask: Tensor<2>,
    global: Option<usize>,
) -> Tensor<1> {
    let hat = hat * mask.clone();
    let target = target * mask;
    let target_norm_sq = norm_sq(&target);
    let labelled = target_norm_sq.clone().greater_elem(0.0).float();
    let norm_sum = (hat.clone() * hat.clone()).sum_dim(1) + target_norm_sq;
    let error = hat - target;
    let per_sample = (error.clone() * error).sum_dim(1) / norm_sum.clamp(1.0, COUNT_CLAMP_MAX);
    mean((per_sample * labelled.clone()).sum(), global, || {
        labelled.sum()
    })
}

/// Prefer abstention to repeating a measured failed proposal. Only its direction contributes
/// a gradient. The bisector between zero and the failed proposal leaves smaller moves and
/// orthogonal directions unpenalized. Averaging over supported coordinates bounds the loss.
#[cfg(test)]
pub(super) fn rejected_direction_loss(action: Tensor<2>, failed: Tensor<2>) -> Tensor<1> {
    rejected_direction_loss_normalized(action, failed, None)
}

fn rejected_direction_loss_normalized(
    action: Tensor<2>,
    failed: Tensor<2>,
    global: Option<usize>,
) -> Tensor<1> {
    let length_sq = norm_sq(&failed);
    let count = failed.clone().abs().greater_elem(0.0).float().sum_dim(1);
    let supported = length_sq.clone().greater_elem(NORM_SQ_EPS).float();
    // A prediction is closer to v than to zero iff a·v > |v|²/2.
    let along = burn::tensor::activation::relu(
        (action * failed).sum_dim(1) - length_sq.clone().mul_scalar(0.5),
    );
    let loss = along.clone() * along
        / (length_sq.clamp(NORM_SQ_EPS, COUNT_CLAMP_MAX) * count.clamp(1.0, COUNT_CLAMP_MAX));
    mean((loss * supported.clone()).sum(), global, || supported.sum())
}

/// The device-side loss terms of one mini-batch, each of shape `[1]`.
pub(super) struct LossTerms {
    #[cfg(test)]
    pub(super) sens_huber: Tensor<1>,
    #[cfg(test)]
    pub(super) direction: Tensor<1>,
    #[cfg(test)]
    pub(super) positive_action: Tensor<1>,
    #[cfg(test)]
    pub(super) rejected_direction: Tensor<1>,
    pub(super) total: Tensor<1>,
    pub(super) sens_mse: Tensor<1>,
    pub(super) cosine: Tensor<1>,
    pub(super) action_loss: Tensor<1>,
    pub(super) gain_loss: Tensor<1>,
}

/// Combine component regression with verified-action, direction and gain supervision.
///
/// Policy targets live after `tanh`, where the environment interprets their relative magnitude.
/// This avoids fitting arbitrarily large raw means near an action bound. Every supervised term
/// is averaged **per sample** (sensitivity Huber, balanced action Huber, bounded direction and
/// gain), so the loss does not weight large designs more heavily than small ones.
pub(super) fn imitation_terms(
    out: BurnForward,
    labels: LabelTensors,
    config: &ImitationConfig,
    support: Option<LossSupport>,
) -> LossTerms {
    let count = |term: fn(LossSupport) -> usize| support.map(term);
    let sens_huber = masked_sens_huber_normalized(
        out.sensitivities.clone(),
        labels.sens_target.clone(),
        labels.sens_mask.clone(),
        count(|s| s.sens_huber),
    );
    let sens_mse = masked_sens_mse_normalized(
        out.sensitivities,
        labels.sens_target,
        labels.sens_mask,
        count(|s| s.sens_mse),
    );
    let action = out.mean.tanh();
    let masks = ActionLabels::new(labels.action_target, labels.action_mask, labels.rejected);
    let negative_loss = rejected_direction_loss_normalized(
        action.clone(),
        masks.failed,
        count(|s| s.rejected_direction),
    );
    let (cosine, _) = masked_cosine_normalized(
        action.clone(),
        masks.target.clone(),
        masks.positive_mask.clone(),
        count(|s| s.cosine),
    );
    let direction_loss = bounded_direction_loss_normalized(
        action.clone(),
        masks.target.clone(),
        masks.positive_mask.clone(),
        count(|s| s.direction),
    );
    let positive_loss = balanced_action_huber_normalized(
        action,
        masks.target,
        masks.positive_mask,
        count(|s| s.positive_action),
    );
    #[cfg(test)]
    let sens_huber_term = sens_huber.clone();
    #[cfg(test)]
    let direction_term = direction_loss.clone();
    #[cfg(test)]
    let positive_action = positive_loss.clone();
    #[cfg(test)]
    let rejected_direction = negative_loss.clone();
    let action_loss = positive_loss + negative_loss;
    let gain_loss = masked_huber_normalized(
        out.gain,
        labels.gain_target,
        labels.gain_mask,
        count(|s| s.gain),
    );
    let total = sens_huber
        + direction_loss.mul_scalar(config.cosine_coeff)
        + action_loss.clone().mul_scalar(config.action_coeff)
        + gain_loss.clone().mul_scalar(config.gain_coeff);
    LossTerms {
        #[cfg(test)]
        sens_huber: sens_huber_term,
        #[cfg(test)]
        direction: direction_term,
        #[cfg(test)]
        positive_action,
        #[cfg(test)]
        rejected_direction,
        total,
        sens_mse,
        cosine,
        action_loss,
        gain_loss,
    }
}

/// The terms the all-zero prediction would report on the same labels, computed through the
/// SAME loss functions (device arithmetic, masks and coefficients included), so the numbers are
/// directly comparable with the trained-model terms of one mini-batch.
///
/// `sens` and `gain` measure the scale of the remaining targets, `action` and the direction
/// discrepancy the cost of abstaining on the verified moves. A run whose reported terms sit at
/// these baselines has collapsed to the zero prediction instead of learning — the diagnosis the
/// baseline exists for.
pub(super) fn zero_baseline_terms(
    labels: &LabelTensors,
    config: &ImitationConfig,
    support: Option<LossSupport>,
) -> LossTerms {
    let device = labels.sens_target.device();
    let zero = BurnForward {
        mean: Tensor::<2>::zeros(labels.action_target.dims(), &device),
        log_std: Tensor::<2>::zeros(labels.action_target.dims(), &device),
        value: Tensor::<2>::zeros(labels.gain_target.dims(), &device),
        sensitivities: Tensor::<3>::zeros(labels.sens_target.dims(), &device),
        gain: Tensor::<2>::zeros(labels.gain_target.dims(), &device),
    };
    imitation_terms(zero, labels.clone(), config, support)
}
