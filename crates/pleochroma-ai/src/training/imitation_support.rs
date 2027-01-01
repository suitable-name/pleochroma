//! Divisors for every independently masked term of a logical mini-batch.

use super::{
    ActionLabels, Device, ImitationConfig, ImitationRows, SliceShape, Tensor, TensorData,
    TrainError, action_fraction, flag, host_vec, is_actionable_tier,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LossSupport {
    pub(super) sens_mse: usize,
    pub(super) sens_huber: usize,
    pub(super) positive_action: usize,
    pub(super) cosine: usize,
    pub(super) direction: usize,
    pub(super) rejected_direction: usize,
    pub(super) gain: usize,
}

impl LossSupport {
    pub(super) fn active(self, config: &ImitationConfig) -> bool {
        self.sens_huber > 0
            || (config.action_coeff > 0.0
                && (self.positive_action > 0 || self.rejected_direction > 0))
            || (config.cosine_coeff > 0.0 && self.direction > 0)
            || (config.gain_coeff > 0.0 && self.gain > 0)
    }

    pub(super) fn count_host(batch: &dyn ImitationRows, idx: &[usize]) -> (Self, bool) {
        let mut support = Self::default();
        let mut has_actions = false;
        for &row in idx {
            let row = batch.support(row);
            support.sens_mse += row.component_entries;
            support.sens_huber += usize::from(row.component_entries > 0);
            support.gain += usize::from(row.gain);
            has_actions |= row.action_present;
        }
        (support, has_actions)
    }

    pub(super) fn include_device_actions(
        &mut self,
        action: &ActionLabels,
        rows: usize,
    ) -> Result<(), TrainError> {
        let counts = host_vec(Tensor::cat(action.support().into(), 0))?;
        let [positive, cosine, direction, rejected] =
            <[f32; 4]>::try_from(counts).map_err(|got| {
                TrainError::Tensor(format!("expected four action counts, got {}", got.len()))
            })?;
        for count in [positive, cosine, direction, rejected] {
            if !(count >= 0.0 && count <= rows as f32 && count.fract() == 0.0) {
                return Err(TrainError::Tensor(format!(
                    "invalid imitation action support count {count}"
                )));
            }
        }
        self.positive_action += positive as usize;
        self.cosine += cosine as usize;
        self.direction += direction as usize;
        self.rejected_direction += rejected as usize;
        Ok(())
    }
}

/// Just the action-label columns for the divisor pass. Computing the thresholds on the training
/// device uses the same inputs and tier reduction as the numerator, including near zero norms.
pub(super) fn pack_action_support(
    batch: &dyn ImitationRows,
    indices: &[usize],
    shape: SliceShape,
    device: &Device,
) -> ActionLabels {
    let SliceShape { rows, tiers, .. } = shape;
    let mut target = vec![0.0; rows * tiers];
    let mut mask = vec![0.0; rows * tiers];
    let mut rejected = vec![0.0; rows];
    for (local, &sample) in indices.iter().enumerate() {
        let row = batch.row(sample);
        rejected[local] = flag(row.rejected);
        for tier in 0..row.tiers {
            let usable = is_actionable_tier(row, tier);
            let action = action_fraction(row, tier, usable);
            let offset = local * tiers + tier;
            target[offset] = action.unwrap_or(0.0);
            mask[offset] = flag(action.is_some());
        }
    }
    let device = device.clone().without_autodiff();
    ActionLabels::new(
        Tensor::from_data(TensorData::new(target, [rows, tiers]), &device),
        Tensor::from_data(TensorData::new(mask, [rows, tiers]), &device),
        Tensor::from_data(TensorData::new(rejected, [rows, 1]), &device),
    )
}
