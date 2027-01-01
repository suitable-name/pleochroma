//! Checked plans and direct tensor uploads for physical slices of a logical batch.

#[cfg(test)]
use super::ImitationBatch;
use super::{
    BurnTrainer, ImitationRows, LabelTensors, N_COMPONENTS, PackedImitation, Tensor, TensorData,
    TrainError, flag, label_rows_with_capacity,
};
use crate::training::burn_model_host::tier_bucket;

#[derive(Clone, Copy, Debug)]
pub(super) struct SliceShape {
    pub(super) rows: usize,
    pub(super) tiers: usize,
    pub(super) source_bytes: usize,
    pub(super) source_element_bytes: usize,
}

impl SliceShape {
    /// The source layout includes the tier, target and metadata masks.
    fn bytes_per_row(
        globals: usize,
        tier_features: usize,
        tiers: usize,
        element_bytes: usize,
    ) -> Option<usize> {
        tier_features
            .checked_add(2 * N_COMPONENTS + 3)?
            .checked_mul(tiers)?
            .checked_add(globals)?
            .checked_add(3)?
            .checked_mul(element_bytes)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SlicePlan {
    tiers: usize,
    bytes_per_row: usize,
    element_bytes: usize,
    capacity: usize,
}

impl SlicePlan {
    pub(super) fn new(
        globals: usize,
        tier_features: usize,
        tiers: usize,
        budget: usize,
        element_bytes: usize,
    ) -> Result<Self, TrainError> {
        let bytes_per_row = SliceShape::bytes_per_row(globals, tier_features, tiers, element_bytes)
            .ok_or_else(|| {
                TrainError::ShapeMismatch("imitation source row byte count overflow".into())
            })?;
        let capacity = budget / bytes_per_row;
        if capacity == 0 {
            return Err(TrainError::ShapeMismatch(format!(
                "one imitation source row at {tiers} padded tiers needs {bytes_per_row} bytes, budget is {budget}"
            )));
        }
        // Keep the full exact capacity. Round a tail up only when that padded shape fits.
        Ok(Self {
            tiers,
            bytes_per_row,
            element_bytes,
            capacity,
        })
    }

    pub(super) fn slices(self, order: &[usize]) -> impl Iterator<Item = (&[usize], SliceShape)> {
        order.chunks(self.capacity).map(move |rows| {
            let padded_rows = rows
                .len()
                .checked_next_power_of_two()
                .filter(|&padded| padded <= self.capacity)
                .unwrap_or(rows.len());
            (
                rows,
                SliceShape {
                    rows: padded_rows,
                    tiers: self.tiers,
                    source_bytes: padded_rows * self.bytes_per_row,
                    source_element_bytes: self.element_bytes,
                },
            )
        })
    }

    pub(super) const fn is_split(self, rows: usize) -> bool {
        rows > self.capacity
    }
}

impl BurnTrainer {
    pub(super) fn imitation_plan(
        &self,
        batch: &dyn ImitationRows,
        idx: &[usize],
        budget: usize,
    ) -> Result<SlicePlan, TrainError> {
        let max = idx
            .iter()
            .map(|&row| batch.row(row).tiers)
            .max()
            .unwrap_or(1);
        let width = tier_bucket(max, self.max_tiers);
        self.imitation_plan_at_width(width, budget)
    }

    pub(super) fn imitation_plan_at_width(
        &self,
        width: usize,
        budget: usize,
    ) -> Result<SlicePlan, TrainError> {
        // Host rows are f32. Burn may use a different floating dtype for the device tensor.
        let element_bytes = burn::tensor::DType::from(self.device.settings().float_dtype)
            .size()
            .max(size_of::<f32>());
        SlicePlan::new(
            self.model.d_global,
            self.model.d_tier,
            width,
            budget,
            element_bytes,
        )
    }

    #[cfg(test)]
    pub(super) fn pack_imitation(
        &self,
        batch: &ImitationBatch<'_>,
        idx: &[usize],
    ) -> PackedImitation {
        self.pack_imitation_padded(batch, idx, idx.len())
    }

    #[cfg(test)]
    pub(super) fn pack_imitation_padded(
        &self,
        batch: &ImitationBatch<'_>,
        idx: &[usize],
        rows: usize,
    ) -> PackedImitation {
        let max = idx
            .iter()
            .map(|&row| batch.row(row).tiers)
            .max()
            .unwrap_or(1);
        let tiers = tier_bucket(max, self.max_tiers);
        self.pack_imitation_slice(
            batch,
            idx,
            SliceShape {
                rows,
                tiers,
                source_bytes: 0,
                source_element_bytes: size_of::<f32>(),
            },
        )
    }

    /// Upload a stable row bucket; every added row has zero features and zero target masks.
    pub(super) fn pack_imitation_slice(
        &self,
        batch: &dyn ImitationRows,
        idx: &[usize],
        shape: SliceShape,
    ) -> PackedImitation {
        let (dt, dg) = (self.model.d_tier, self.model.d_global);
        let SliceShape {
            rows: b, tiers: mt, ..
        } = shape;
        let mut globals = Vec::with_capacity(b * dg);
        let mut tiers = Vec::with_capacity(b * mt * dt);
        let mut mask = Vec::with_capacity(b * mt);
        for &i in idx {
            let row = batch.row(i);
            let state = row.state;
            globals.extend_from_slice(&state[..dg]);
            let n = row.tiers;
            tiers.extend_from_slice(&state[dg..dg + n * dt]);
            tiers.resize(tiers.len() + (mt - n) * dt, 0.0);
            mask.extend((0..mt).map(|k| flag(k < n)));
        }
        globals.resize(b * dg, 0.0);
        tiers.resize(b * mt * dt, 0.0);
        mask.resize(b * mt, 0.0);
        let mut rows = label_rows_with_capacity(batch, idx, mt, b);
        rows.sens_target.resize(b * mt * N_COMPONENTS, 0.0);
        rows.sens_mask.resize(b * mt * N_COMPONENTS, 0.0);
        rows.action_target.resize(b * mt, 0.0);
        rows.action_mask.resize(b * mt, 0.0);
        rows.gain_target.resize(b, 0.0);
        rows.gain_mask.resize(b, 0.0);
        rows.rejected.resize(b, 0.0);
        #[cfg(test)]
        rows.sample_has_labels.resize(b, false);
        let dev = &self.device;
        PackedImitation {
            tiers: Tensor::<3>::from_data(TensorData::new(tiers, [b, mt, dt]), dev),
            globals: Tensor::<2>::from_data(TensorData::new(globals, [b, dg]), dev),
            mask: Tensor::<2>::from_data(TensorData::new(mask, [b, mt]), dev),
            labels: LabelTensors {
                sens_target: Tensor::<3>::from_data(
                    TensorData::new(rows.sens_target, [b, mt, N_COMPONENTS]),
                    dev,
                ),
                sens_mask: Tensor::<3>::from_data(
                    TensorData::new(rows.sens_mask, [b, mt, N_COMPONENTS]),
                    dev,
                ),
                action_target: Tensor::<2>::from_data(
                    TensorData::new(rows.action_target, [b, mt]),
                    dev,
                ),
                action_mask: Tensor::<2>::from_data(
                    TensorData::new(rows.action_mask, [b, mt]),
                    dev,
                ),
                gain_target: Tensor::<2>::from_data(TensorData::new(rows.gain_target, [b, 1]), dev),
                gain_mask: Tensor::<2>::from_data(TensorData::new(rows.gain_mask, [b, 1]), dev),
                rejected: Tensor::<2>::from_data(TensorData::new(rows.rejected, [b, 1]), dev),
            },
            #[cfg(test)]
            row_has_labels: rows.sample_has_labels,
        }
    }
}
