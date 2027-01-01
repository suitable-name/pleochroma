//! Pack only verified policy actions; component derivatives remain independent targets.
//!
//! Measured-flat component slopes are masked, not supervised: a flat finite difference carries
//! no direction information (a symmetric improving valley reads as exactly zero, and the
//! quantized scorer's ray-count plateaus read zero far more often than the true derivative is
//! zero), so supervising "predict zero" there only rewards zero-collapse and dilutes the gradient
//! of the informative entries. The residual action head exists precisely for those states.
//! Oracle gains of a bounded-search miss (`Some(0.0)`) are masked for the same reason: a miss
//! teaches nothing.

use super::{
    GLOBAL_DIM, ImitationBatch, ImitationConfig, ImitationRows, N_COMPONENTS, NORM_SQ_EPS, RowRef,
    TIER_DIM, component_labels, flag, is_actionable_tier,
};

/// Component slopes at or below this magnitude (points per degree) are masked out of the
/// sensitivity supervision and of every support count.
pub(super) const FLAT_SENS_EPS: f32 = 1e-4;
/// Oracle gains at or below this magnitude (points) are masked out of the gain supervision:
/// `Some(0.0)` means the bounded search found no improving move.
const GAIN_EPS: f32 = 1e-3;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RowSupport {
    pub(super) component_entries: usize,
    pub(super) positive_action: bool,
    pub(super) action_present: bool,
    action_norm_sq: f32,
    pub(super) rejected_direction: bool,
    pub(super) gain: bool,
}

impl RowSupport {
    fn include_action(&mut self, positive: bool, action: Option<f32>, norm: &mut f32) {
        if let Some(action) = action {
            self.action_present = true;
            self.positive_action |= positive;
            let square = action * action;
            *norm += square;
        }
    }

    fn finish_action(&mut self, positive: bool, norm: f32) {
        self.action_norm_sq = norm;
        self.rejected_direction = !positive && norm > NORM_SQ_EPS;
    }

    pub(super) fn unambiguous_active(self, config: &ImitationConfig) -> bool {
        self.component_entries > 0
            || (config.action_coeff > 0.0 && self.positive_action)
            || (config.gain_coeff > 0.0 && self.gain)
    }

    pub(super) fn has_host_supervision(self, config: &ImitationConfig) -> bool {
        self.unambiguous_active(config)
            || (config.cosine_coeff > 0.0 && self.positive_action && self.action_norm_sq > 0.0)
            || (config.action_coeff > 0.0 && self.rejected_direction)
    }

    pub(super) fn host_flags(self) -> [bool; 5] {
        [
            self.component_entries > 0,
            self.positive_action,
            self.positive_action && self.action_norm_sq > 0.0,
            self.rejected_direction,
            self.gain,
        ]
    }

    const fn reusable(self) -> bool {
        self.component_entries > 0 || self.positive_action || self.rejected_direction || self.gain
    }
}

pub(super) fn action_fraction(row: RowRef<'_>, tier: usize, usable: bool) -> Option<f32> {
    row.actions
        .get(tier)
        .copied()
        .filter(|value| usable && value.is_finite())
        .map(f32::tanh)
}

fn gain_target(value: f32) -> Option<f32> {
    Some(value).filter(|gain| gain.is_finite() && gain.abs() > GAIN_EPS)
}

impl ImitationBatch<'_> {
    /// Whether a row has reusable supervision for any supported loss setting.
    ///
    /// This uses the optimizer's free/mobile masks and target rules. Replay can keep a useful
    /// row even when the current configuration disables the coefficient for its term. Missing
    /// columns, an invalid row index or an invalid real-tier width return false.
    #[must_use]
    pub fn row_has_reusable_supervision(&self, row: usize) -> bool {
        let Some(&n_tiers) = self.n_tiers.get(row) else {
            return false;
        };
        let Some(real_width) = n_tiers
            .checked_mul(TIER_DIM)
            .and_then(|width| width.checked_add(GLOBAL_DIM))
        else {
            return false;
        };
        if n_tiers == 0
            || self
                .states
                .get(row)
                .is_none_or(|state| state.len() < real_width)
            || self
                .free_tiers
                .get(row)
                .is_none_or(|free| free.len() != n_tiers)
            || self
                .sensitivities
                .get(row)
                .is_none_or(|values| values.len() != n_tiers)
            || self
                .score_slopes
                .get(row)
                .is_none_or(|values| values.len() != n_tiers)
            || self
                .action_targets
                .get(row)
                .is_none_or(|values| values.len() != n_tiers)
            || self.oracle_gain.get(row).is_none()
            || (!self.rejected_actions.is_empty() && self.rejected_actions.get(row).is_none())
        {
            return false;
        }
        let row = RowRef {
            state: &self.states[row],
            tiers: n_tiers,
            free: &self.free_tiers[row],
            sensitivities: &self.sensitivities[row],
            score_slopes: &self.score_slopes[row],
            actions: &self.action_targets[row],
            gain: self.oracle_gain[row],
            rejected: self.is_rejected_action(row),
        };
        support_of(row).reusable()
    }
}

pub(super) fn support_of(row: RowRef<'_>) -> RowSupport {
    let mut support = RowSupport::default();
    let positive = !row.rejected;
    let mut norm = 0.0;
    for tier in 0..row.tiers {
        let usable = is_actionable_tier(row, tier);
        support.component_entries += component_labels(row.sensitivities, tier, usable)
            .into_iter()
            .flatten()
            .count();
        support.include_action(positive, action_fraction(row, tier, usable), &mut norm);
    }
    support.finish_action(positive, norm);
    support.gain = gain_target(row.gain).is_some();
    support
}

/// Host-side label rows padded to the prepared window's real maximum tier count.
#[derive(Debug)]
pub(super) struct LabelRows {
    /// Flattened `[sample][tier][component]` targets and masks.
    pub(super) sens_target: Vec<f32>,
    pub(super) sens_mask: Vec<f32>,
    /// Flattened `[sample][tier]` squashed, verified action fractions and masks.
    pub(super) action_target: Vec<f32>,
    pub(super) action_mask: Vec<f32>,
    /// One entry per sample.
    pub(super) gain_target: Vec<f32>,
    pub(super) gain_mask: Vec<f32>,
    pub(super) rejected: Vec<f32>,
    #[cfg(test)]
    pub(super) sample_has_labels: Vec<bool>,
}

/// Pack component slopes independently of verified policy actions.
///
/// A missing action row never falls back to score slopes: the local gradient can point into an
/// infeasible region or cancel on a symmetric improving valley. Verified zero coordinates are
/// supervised along with the moving coordinates. Cosine's zero-norm guard lives in the loss.
#[cfg(test)]
pub(super) fn label_rows(batch: &ImitationBatch<'_>, idx: &[usize], max_tiers: usize) -> LabelRows {
    label_rows_with_capacity(batch, idx, max_tiers, idx.len())
}

pub(super) fn label_rows_with_capacity(
    batch: &dyn ImitationRows,
    idx: &[usize],
    max_tiers: usize,
    row_capacity: usize,
) -> LabelRows {
    let tiers = row_capacity * max_tiers;
    let mut rows = LabelRows {
        sens_target: Vec::with_capacity(tiers * N_COMPONENTS),
        sens_mask: Vec::with_capacity(tiers * N_COMPONENTS),
        action_target: Vec::with_capacity(tiers),
        action_mask: Vec::with_capacity(tiers),
        gain_target: Vec::with_capacity(row_capacity),
        gain_mask: Vec::with_capacity(row_capacity),
        rejected: Vec::with_capacity(row_capacity),
        #[cfg(test)]
        sample_has_labels: Vec::with_capacity(row_capacity),
    };
    for &i in idx {
        let row = batch.row(i);
        let positive = !row.rejected;
        #[cfg(test)]
        let mut action_norm = 0.0;
        #[cfg(test)]
        let mut support = RowSupport::default();
        for k in 0..max_tiers {
            let usable = is_actionable_tier(row, k);
            for label in component_labels(row.sensitivities, k, usable) {
                rows.sens_target.push(label.unwrap_or(0.0));
                rows.sens_mask.push(flag(label.is_some()));
                #[cfg(test)]
                {
                    support.component_entries += usize::from(label.is_some());
                }
            }
            let action = action_fraction(row, k, usable);
            rows.action_target.push(action.unwrap_or(0.0));
            rows.action_mask.push(flag(action.is_some()));
            #[cfg(test)]
            support.include_action(positive, action, &mut action_norm);
        }
        let gain = gain_target(row.gain);
        #[cfg(test)]
        {
            support.finish_action(positive, action_norm);
            support.gain = gain.is_some();
        }
        rows.rejected.push(flag(!positive));
        rows.gain_target.push(gain.unwrap_or(0.0));
        rows.gain_mask.push(flag(gain.is_some()));
        #[cfg(test)]
        rows.sample_has_labels.push(support.reusable());
    }
    rows
}
