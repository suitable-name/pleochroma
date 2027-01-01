//! Immutable replay rows and the indexed input shared with public batches.

use std::{collections::VecDeque, mem::size_of};

use super::{
    BurnTrainer, GLOBAL_DIM, IMITATION_OBJECTIVE_REVISION, ImitationBatch, ImitationConfig,
    N_COMPONENTS, RowSupport, TIER_DIM, TrainError, support_of,
};

pub(super) trait ImitationRows {
    fn len(&self) -> usize;
    fn row(&self, index: usize) -> RowRef<'_>;

    fn support(&self, index: usize) -> RowSupport {
        support_of(self.row(index))
    }
}

#[derive(Clone, Copy)]
pub(super) struct RowRef<'a> {
    pub(super) state: &'a [f32],
    pub(super) tiers: usize,
    pub(super) free: &'a [bool],
    pub(super) sensitivities: &'a [[f32; N_COMPONENTS]],
    pub(super) score_slopes: &'a [f32],
    pub(super) actions: &'a [f32],
    pub(super) gain: f32,
    pub(super) rejected: bool,
}

impl ImitationRows for ImitationBatch<'_> {
    fn len(&self) -> usize {
        self.len()
    }

    fn row(&self, index: usize) -> RowRef<'_> {
        RowRef {
            state: &self.states[index],
            tiers: self.n_tiers[index],
            free: &self.free_tiers[index],
            sensitivities: &self.sensitivities[index],
            score_slopes: &self.score_slopes[index],
            actions: &self.action_targets[index],
            gain: self.oracle_gain[index],
            rejected: self.is_rejected_action(index),
        }
    }
}

impl RowRef<'_> {
    pub(super) fn validate(self, max_tiers: usize, i: usize) -> Result<(), TrainError> {
        let mismatch = |detail: String| TrainError::ShapeMismatch(format!("sample {i}: {detail}"));
        let n = self.tiers;
        let width = max_tiers
            .checked_mul(TIER_DIM)
            .and_then(|n| n.checked_add(GLOBAL_DIM))
            .ok_or_else(|| mismatch("observation width overflow".into()))?;
        if n == 0 || n > max_tiers {
            return Err(mismatch(format!(
                "`n_tiers` is {n}, expected 1..={max_tiers}"
            )));
        }
        let compact = GLOBAL_DIM + n * TIER_DIM;
        if self.state.len() != width && self.state.len() != compact {
            return Err(mismatch(format!(
                "`states` row has {} values, expected compact {compact} or padded {width}",
                self.state.len()
            )));
        }
        for (field, len) in [
            ("free_tiers", self.free.len()),
            ("sensitivities", self.sensitivities.len()),
            ("score_slopes", self.score_slopes.len()),
            ("action_targets", self.actions.len()),
        ] {
            if len != n {
                return Err(mismatch(format!(
                    "`{field}` has {len} entries, expected {n} (one per real tier)"
                )));
            }
        }
        if self.state.iter().any(|v| !v.is_finite()) {
            return Err(TrainError::NonFinite(format!(
                "sample {i}: the state holds a NaN or infinite value"
            )));
        }
        let finite_actions = self.actions.iter().all(|v| v.is_finite());
        if self.rejected && (self.gain != 0.0 || !finite_actions) {
            return Err(mismatch(
                "rejected action requires a measured proposal and a bounded teacher miss".into(),
            ));
        }
        if !finite_actions && !self.actions.iter().all(|v| v.is_nan()) {
            return Err(TrainError::NonFinite(format!(
                "sample {i}: `action_targets` must be entirely finite or entirely NaN"
            )));
        }
        Ok(())
    }
}

/// Owned source data for one replay row. Admission checks the row before taking ownership.
#[derive(Debug)]
pub struct ImitationRowData {
    /// Flat observation `[global | tier tokens]`, compact at `free.len()` tiers or padded to the
    /// model's maximum tier count.
    pub state: Vec<f32>,
    /// Free-tier mask, one flag per real tier. Labels of a tier that is not free are ignored.
    pub free: Vec<bool>,
    /// Per real tier: the seven component slopes (points per degree), NaN = no label for that
    /// entry; a tier without a label is all NaN.
    pub sensitivities: Vec<[f32; N_COMPONENTS]>,
    /// Per real tier: the score slope (points per degree, NaN = none), retained for
    /// diagnostics. Unverified slopes never become policy-action labels.
    pub score_slopes: Vec<f32>,
    /// Verified pre-squash actions, one complete row of `free.len()` finite values, or an
    /// entirely NaN row when the sample has no action label.
    pub actions: Vec<f32>,
    /// Score drop of the oracle step (points), NaN = none.
    pub gain: f32,
    /// Whether `actions` records a tried and rejected rollout proposal rather than a positive
    /// demonstration.
    pub rejected: bool,
}

impl ImitationRowData {
    fn as_row(&self) -> RowRef<'_> {
        RowRef {
            state: &self.state,
            tiers: self.free.len(),
            free: &self.free,
            sensitivities: &self.sensitivities,
            score_slopes: &self.score_slopes,
            actions: &self.actions,
            gain: self.gain,
            rejected: self.rejected,
        }
    }

    /// Retained backing allocations only. The queue accounts for the row header.
    #[must_use]
    pub const fn payload_bytes(&self) -> usize {
        self.state.capacity() * size_of::<f32>()
            + self.free.capacity() * size_of::<bool>()
            + self.sensitivities.capacity() * size_of::<[f32; N_COMPONENTS]>()
            + (self.score_slopes.capacity() + self.actions.capacity()) * size_of::<f32>()
    }
}

#[derive(Debug)]
struct ReplayEntry {
    data: ImitationRowData,
    support: RowSupport,
    historical_bytes: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ReplaySummary {
    pub(super) max_tiers: usize,
    counts: [usize; 5],
}

impl ReplaySummary {
    fn include(&mut self, tiers: usize, support: RowSupport) {
        self.max_tiers = self.max_tiers.max(tiers);
        for (count, present) in self.counts.iter_mut().zip(support.host_flags()) {
            *count += usize::from(present);
        }
    }

    fn remove(&mut self, support: RowSupport) {
        for (count, present) in self.counts.iter_mut().zip(support.host_flags()) {
            *count -= usize::from(present);
        }
    }

    pub(super) fn active(self, config: &ImitationConfig) -> bool {
        let [components, positive, cosine, rejected, gain] = self.counts;
        components != 0
            || (config.action_coeff > 0.0 && (positive != 0 || rejected != 0))
            || (config.cosine_coeff > 0.0 && cosine != 0)
            || (config.gain_coeff > 0.0 && gain != 0)
    }
}

/// Ordered, validated replay with one observation layout and objective per queue.
#[derive(Debug)]
pub struct ImitationReplay {
    rows: VecDeque<ReplayEntry>,
    tiers: Vec<usize>,
    layout: (u32, usize, usize, usize),
    objective: u32,
    summary: ReplaySummary,
    payload_bytes: usize,
}

impl ImitationReplay {
    /// Creates an empty queue using the current observation layout and imitation objective.
    ///
    /// # Errors
    ///
    /// Rejects a model width outside the supported range.
    pub fn new(max_tiers: usize) -> Result<Self, TrainError> {
        if !(1..=crate::training::MAX_TIERS_LIMIT).contains(&max_tiers) {
            return Err(TrainError::ShapeMismatch(format!(
                "invalid replay layout width {max_tiers}"
            )));
        }
        Ok(Self {
            rows: VecDeque::new(),
            tiers: vec![0; max_tiers + 1],
            layout: (
                crate::env::OBS_LAYOUT_VERSION,
                GLOBAL_DIM,
                TIER_DIM,
                max_tiers,
            ),
            objective: IMITATION_OBJECTIVE_REVISION,
            summary: ReplaySummary::default(),
            payload_bytes: 0,
        })
    }

    /// Checks the layout, labels and sentinels before mutating replay.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed rows or if the queue cannot reserve a slot.
    pub fn push(
        &mut self,
        data: ImitationRowData,
        historical_bytes: usize,
    ) -> Result<usize, TrainError> {
        let row = data.as_row();
        let index = self.len();
        row.validate(self.layout.3, index)?;
        if data.gain.is_infinite()
            || data
                .score_slopes
                .iter()
                .chain(data.sensitivities.iter().flatten())
                .any(|v| v.is_infinite())
        {
            return Err(TrainError::NonFinite(format!(
                "sample {index}: infinite replay label"
            )));
        }
        let payload = data.payload_bytes();
        let before = self.allocation_bytes();
        let old_capacity = self.rows.capacity();
        if old_capacity == self.rows.len() {
            // A smaller geometric step bounds the simultaneous old/new header allocations.
            self.rows
                .try_reserve_exact(self.rows.len() / 4 + 1)
                .map_err(|error| {
                    TrainError::InvalidConfig(format!("cannot reserve replay row: {error}"))
                })?;
        }
        let growth = if old_capacity == self.rows.capacity() {
            0
        } else {
            self.rows.capacity() * size_of::<ReplayEntry>()
        };
        let support = support_of(row);
        self.summary.include(row.tiers, support);
        self.tiers[row.tiers] += 1;
        self.payload_bytes += payload;
        self.rows.push_back(ReplayEntry {
            data,
            support,
            historical_bytes,
        });
        Ok(before + growth + payload)
    }

    /// Swaps the selected older row to the front, then removes it.
    ///
    /// # Panics
    ///
    /// Panics if the queue is empty or the index is outside the queue.
    pub fn evict(&mut self, index: usize) -> (ImitationRowData, usize) {
        self.rows.swap(0, index);
        let ReplayEntry {
            data,
            support,
            historical_bytes,
        } = self
            .rows
            .pop_front()
            .expect("swapping with the front requires a replay row");
        self.payload_bytes -= data.payload_bytes();
        self.summary.remove(support);
        self.tiers[data.free.len()] -= 1;
        while self.summary.max_tiers > 0 && self.tiers[self.summary.max_tiers] == 0 {
            self.summary.max_tiers -= 1;
        }
        (data, historical_bytes)
    }

    /// Releases the replay rows and resets the current summary.
    pub fn clear(&mut self) {
        self.rows = VecDeque::new();
        self.tiers.fill(0);
        self.summary = ReplaySummary::default();
        self.payload_bytes = 0;
    }

    /// Clears labels dependent on the execution scale after an explicitly permitted migration.
    pub fn discard_behavior_targets(&mut self) {
        self.summary = ReplaySummary::default();
        for row in &mut self.rows {
            row.data.actions.fill(f32::NAN);
            row.data.gain = f32::NAN;
            row.data.rejected = false;
            row.support = support_of(row.data.as_row());
            self.summary.include(row.data.free.len(), row.support);
        }
    }

    /// Count of validated rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether this queue is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Retained backing allocations including spare queue slots.
    #[must_use]
    pub fn allocation_bytes(&self) -> usize {
        self.payload_bytes + self.rows.capacity() * size_of::<ReplayEntry>()
    }

    /// The fixed histogram is allocated once for the model layout.
    #[must_use]
    pub const fn fixed_bytes(&self) -> usize {
        self.tiers.capacity() * size_of::<usize>()
    }

    /// Variable bytes for a full read lease and its shuffled order.
    #[must_use]
    pub fn reserve_bytes_for_full_epoch(&self) -> usize {
        self.allocation_bytes() + self.len() * size_of::<usize>()
    }

    /// Spare queue backing is unnecessary after substantial eviction.
    pub fn normalize_capacity(&mut self) -> usize {
        let before = self.allocation_bytes();
        if self.rows.capacity() > self.len().saturating_mul(2) {
            self.rows.shrink_to_fit();
            before + self.rows.capacity() * size_of::<ReplayEntry>()
        } else {
            before
        }
    }

    /// Iterate in the original replay order over the validated data and legacy byte counts.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&ImitationRowData, usize)> + '_ {
        self.rows
            .iter()
            .map(|row| (&row.data, row.historical_bytes))
    }

    /// Returns an immutable row in replay order.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&ImitationRowData> {
        self.rows.get(index).map(|row| &row.data)
    }

    pub(super) fn check_model(&self, trainer: &BurnTrainer) -> Result<(), TrainError> {
        if self.layout
            == (
                crate::env::OBS_LAYOUT_VERSION,
                trainer.model.d_global,
                trainer.model.d_tier,
                trainer.max_tiers,
            )
            && self.objective == IMITATION_OBJECTIVE_REVISION
        {
            Ok(())
        } else {
            Err(TrainError::ShapeMismatch(
                "replay layout or imitation objective differs from the trainer".into(),
            ))
        }
    }

    pub(super) fn view<'a>(
        &'a self,
        selection: Option<&'a [usize]>,
    ) -> Result<(ReplayView<'a>, ReplaySummary), TrainError> {
        let view = ReplayView {
            replay: self,
            selection,
        };
        let Some(selection) = selection else {
            return Ok((view, self.summary));
        };
        let mut summary = ReplaySummary::default();
        for &index in selection {
            let row = self.rows.get(index).ok_or_else(|| {
                TrainError::ShapeMismatch(format!(
                    "replay selection contains invalid index {index}"
                ))
            })?;
            summary.include(row.data.free.len(), row.support);
        }
        Ok((view, summary))
    }
}

pub(super) struct ReplayView<'a> {
    replay: &'a ImitationReplay,
    selection: Option<&'a [usize]>,
}

impl ReplayView<'_> {
    fn entry(&self, index: usize) -> &ReplayEntry {
        &self.replay.rows[self.selection.map_or(index, |indices| indices[index])]
    }
}

impl ImitationRows for ReplayView<'_> {
    fn len(&self) -> usize {
        self.selection.map_or(self.replay.len(), <[usize]>::len)
    }

    fn row(&self, index: usize) -> RowRef<'_> {
        self.entry(index).data.as_row()
    }

    fn support(&self, index: usize) -> RowSupport {
        self.entry(index).support
    }
}
