//! The labelled states of the imitation rounds (`DAgger`) and the noise that visits them.
//!
//! Every round rolls the current policy out with a little noise, asks the simulator for the
//! finite-difference labels of a share of the visited states
//! ([`pleochroma_ai::env::TeacherLabel`]) and adds them to one growing aggregate,
//! [`LabelledStates`]. The next update trains on the whole aggregate, so the model keeps
//! learning from the states of its earlier, worse selves. The aggregate retains a mixture of
//! recent and older states under row and byte limits.

use std::{mem::size_of, sync::Arc};

use pleochroma_ai::{
    env::{N_COMPONENTS, TeacherLabel, flat_len},
    model::Prng,
    training::{ImitationBatch, ImitationReplay, ImitationRowData},
};

use super::RunnerError;

/// One labelled state: the flat observation, the free-tier mask and the label rows the
/// imitation loss reads (see [`pleochroma_ai::training::ImitationBatch`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LabelledSample {
    /// The flat observation, `[global | padded tier tokens]`.
    state: Vec<f32>,
    /// Which real tiers the environment moves; its length is the tier count.
    free: Vec<bool>,
    /// Per real tier, the seven component slopes; all NaN for a tier without a label.
    sensitivities: Vec<[f32; N_COMPONENTS]>,
    /// Per real tier, the score slope; NaN for a tier without a label.
    score_slopes: Vec<f32>,
    /// Raw proposal paired with its outcome, or an all-NaN row when no action was recorded.
    action_targets: Vec<f32>,
    /// The oracle step's score drop; NaN when the label has none.
    oracle_gain: f32,
    rejected_action: bool,
}

impl LabelledSample {
    const fn retained_bytes(&self) -> usize {
        self.payload_bytes() + size_of::<Self>()
    }

    pub(super) const fn payload_bytes(&self) -> usize {
        self.state.capacity() * std::mem::size_of::<f32>()
            + self.free.capacity() * std::mem::size_of::<bool>()
            + self.sensitivities.capacity() * std::mem::size_of::<[f32; N_COMPONENTS]>()
            + (self.score_slopes.capacity() + self.action_targets.capacity())
                * std::mem::size_of::<f32>()
    }
    /// The sample of `state` (flat observation) with free-tier mask `free` and `label`.
    ///
    /// The tier count is `free.len()`. A tier the label has no entry for (`None`, or beyond the
    /// label's length) gets NaN rows, and so does a missing oracle gain: NaN means "no label"
    /// for the loss.
    #[must_use]
    pub fn new(state: Vec<f32>, free: Vec<bool>, label: &TeacherLabel) -> Self {
        let tier = |k: usize| label.tiers.get(k).copied().flatten();
        let sensitivities = (0..free.len())
            .map(|k| tier(k).map_or([f32::NAN; N_COMPONENTS], |t| t.components))
            .collect();
        let score_slopes = (0..free.len())
            .map(|k| tier(k).map_or(f32::NAN, |t| t.score))
            .collect();
        let action_targets = label
            .action_target
            .as_ref()
            .filter(|row| row.len() == free.len() && row.iter().all(|value| value.is_finite()))
            .cloned()
            .unwrap_or_else(|| vec![f32::NAN; free.len()]);
        let mut state = state;
        let compact_len = pleochroma_ai::env::flat_len(free.len());
        if state.len() >= compact_len && state[compact_len..].iter().all(|v| v.to_bits() == 0) {
            state.truncate(compact_len);
            state.shrink_to_fit();
        }
        Self {
            state,
            free,
            sensitivities,
            score_slopes,
            action_targets,
            oracle_gain: label.oracle_gain.unwrap_or(f32::NAN),
            rejected_action: false,
        }
    }

    /// Whether this sample has any supervision that could be used under a supported configuration.
    pub(super) fn has_reusable_supervision(&self) -> bool {
        use std::slice::from_ref;
        let batch = ImitationBatch {
            states: from_ref(&self.state),
            n_tiers: &[self.free.len()],
            free_tiers: from_ref(&self.free),
            sensitivities: from_ref(&self.sensitivities),
            score_slopes: from_ref(&self.score_slopes),
            action_targets: from_ref(&self.action_targets),
            rejected_actions: &[self.rejected_action],
            oracle_gain: &[self.oracle_gain],
        };
        batch.row_has_reusable_supervision(0)
    }

    /// When the bounded teacher found no winner, retain the independent rollout experiment.
    /// A successful raw proposal is executable by the same projection and line search. A failed
    /// proposal supplies directional negative evidence only. Never invent a zero target.
    pub(super) fn with_rollout_evidence(mut self, raw: &[f32], accepted: bool) -> Self {
        if self.oracle_gain == 0.0
            && self.action_targets.iter().all(|v| v.is_nan())
            && raw.len() == self.free.len()
            && raw.iter().all(|v| v.is_finite())
            && raw
                .iter()
                .zip(&self.free)
                .any(|(&v, &free)| free && v != 0.0)
        {
            self.action_targets.copy_from_slice(raw);
            self.rejected_action = !accepted;
        }
        self
    }
}

/// Whether the teacher measured any finite component slope, gain or verified action.
/// Replay readiness is assessed separately after the rollout outcome and mobility are known.
#[must_use]
pub fn label_is_informative(label: &TeacherLabel) -> bool {
    label.oracle_gain.is_some_and(f32::is_finite)
        || label.action_target.as_ref().is_some_and(|row| {
            row.len() == label.tiers.len() && !row.is_empty() && row.iter().all(|v| v.is_finite())
        })
        || label
            .tiers
            .iter()
            .flatten()
            .any(|tier| tier.components.iter().any(|c| c.is_finite()))
}

/// The replay's sole row allocation is shared with one read-only learner snapshot.
#[derive(Debug)]
pub struct LabelledStates {
    cap: usize,
    eviction_counter: u64,
    byte_limit: usize,
    /// Historical eviction charge. Persisted to preserve membership after recovery.
    bytes: usize,
    rows: Arc<ImitationReplay>,
    widths: SnapshotWidths,
    admission_high_water: usize,
    rollout_staging_high_water: usize,
}

#[derive(Debug)]
struct SnapshotWidths {
    counts: Box<[[usize; 2]]>,
    maxima: [usize; 2],
}

impl SnapshotWidths {
    fn new(max_tiers: usize) -> Self {
        Self {
            counts: vec![[0, 0]; max_tiers + 1].into_boxed_slice(),
            maxima: [0; 2],
        }
    }

    fn max_tiers(&self) -> usize {
        self.counts.len() - 1
    }

    fn key(row: &ImitationRowData) -> (usize, usize) {
        let tiers = row.free.len();
        (tiers, usize::from(row.state.len() != flat_len(tiers)))
    }

    fn add(&mut self, tiers: usize, layout: usize) {
        self.counts[tiers][layout] += 1;
        self.maxima[layout] = self.maxima[layout].max(tiers);
    }

    fn remove(&mut self, row: &ImitationRowData) {
        let (tiers, layout) = Self::key(row);
        self.counts[tiers][layout] -= 1;
        while self.maxima[layout] > 0 && self.counts[self.maxima[layout]][layout] == 0 {
            self.maxima[layout] -= 1;
        }
    }

    /// The original copied snapshot used the largest source row to derive its row cap.
    fn legacy_snapshot_bytes(&self) -> usize {
        let [compact, padded] = self.maxima;
        let size = |tiers, state_tiers| {
            flat_len(state_tiers) * size_of::<f32>()
                + tiers
                    * (size_of::<bool>() + size_of::<[f32; N_COMPONENTS]>() + 2 * size_of::<f32>())
                + 6 * size_of::<Vec<u8>>()
                + 2 * size_of::<usize>()
                + size_of::<f32>()
                + size_of::<bool>()
        };
        let compact_bytes = if compact == 0 {
            0
        } else {
            size(compact, compact)
        };
        let padded_bytes = if padded == 0 {
            0
        } else {
            size(padded, self.max_tiers())
        };
        compact_bytes.max(padded_bytes)
    }
}

impl LabelledStates {
    #[cfg(test)]
    pub(super) fn new(cap: usize) -> Self {
        Self::with_budget(cap, super::config::MAX_LABEL_BYTES, 4).unwrap()
    }

    pub(super) fn with_budget(
        cap: usize,
        byte_limit: usize,
        max_tiers: usize,
    ) -> Result<Self, RunnerError> {
        Ok(Self {
            cap: cap.max(1),
            eviction_counter: 0,
            byte_limit,
            bytes: 0,
            rows: Arc::new(ImitationReplay::new(max_tiers)?),
            widths: SnapshotWidths::new(max_tiers),
            admission_high_water: 0,
            rollout_staging_high_water: 0,
        })
    }

    /// Finite-difference measurements are independent of the execution scale used for search.
    pub(super) fn discard_behavior_targets(&mut self) {
        Arc::get_mut(&mut self.rows)
            .expect("recovery owns its replay")
            .discard_behavior_targets();
    }

    pub(super) fn snapshot_width_bytes(&self) -> usize {
        self.widths.legacy_snapshot_bytes()
    }

    pub(super) fn pin(&self) -> Arc<ImitationReplay> {
        Arc::clone(&self.rows)
    }

    pub(super) fn is_pinned(&self) -> bool {
        Arc::strong_count(&self.rows) > 1
    }

    pub(super) const fn budget(&self) -> usize {
        self.byte_limit
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Actual row payload, queue capacity, row summaries and the replay allocation header.
    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        self.rows.allocation_bytes() + self.fixed_bytes()
    }

    pub(super) fn fixed_bytes(&self) -> usize {
        self.rows.fixed_bytes()
            + size_of::<ImitationReplay>()
            + 2 * size_of::<usize>()
            + std::mem::size_of_val(&*self.widths.counts)
            + size_of::<Self>()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn push(&mut self, sample: LabelledSample) -> Result<(), RunnerError> {
        let bytes = sample.retained_bytes();
        self.admit(
            ImitationRowData {
                state: sample.state,
                free: sample.free,
                sensitivities: sample.sensitivities,
                score_slopes: sample.score_slopes,
                actions: sample.action_targets,
                gain: sample.oracle_gain,
                rejected: sample.rejected_action,
            },
            bytes,
        )?;
        self.enforce_budget();
        Ok(())
    }

    fn admit(&mut self, row: ImitationRowData, historical_bytes: usize) -> Result<(), RunnerError> {
        let (tiers, layout) = SnapshotWidths::key(&row);
        let rows = Arc::get_mut(&mut self.rows).ok_or(RunnerError::UpdaterUnavailable(
            "the replay is still borrowed by the updater",
        ))?;
        let peak = rows.push(row, historical_bytes)?;
        self.admission_high_water = self.admission_high_water.max(peak + self.fixed_bytes());
        self.widths.add(tiers, layout);
        self.bytes = self.bytes.saturating_add(historical_bytes);
        Ok(())
    }

    pub(super) fn legacy_budget_bytes(&self) -> usize {
        // Keep the charged size of the original set of queues so eviction choices and
        // seed counters agree even though this representation uses a single ring buffer.
        self.bytes.saturating_add(legacy_queue_bytes(self.len()))
    }

    fn enforce_budget(&mut self) {
        self.normalize_queue_capacity();
        while !self.is_empty()
            && (self.len() > self.cap
                || self.legacy_budget_bytes() > self.byte_limit
                || self.rows.reserve_bytes_for_full_epoch() > self.byte_limit)
        {
            let eligible = (self.len() * 3 / 4).max(1);
            let mut x = self.eviction_counter.wrapping_add(0x9e37_79b9_7f4a_7c15);
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^= x >> 31;
            self.eviction_counter = self.eviction_counter.wrapping_add(1);
            let index = usize::try_from(x % eligible as u64).unwrap_or(usize::MAX);
            let (evicted, charged) = Arc::get_mut(&mut self.rows)
                .expect("replay mutations follow the updater read barrier")
                .evict(index);
            self.widths.remove(&evicted);
            self.bytes -= charged;
            self.normalize_queue_capacity();
        }
    }

    fn normalize_queue_capacity(&mut self) {
        let peak = Arc::get_mut(&mut self.rows)
            .expect("replay mutations follow the updater read barrier")
            .normalize_capacity();
        self.admission_high_water = self.admission_high_water.max(peak + self.fixed_bytes());
    }

    /// The producer holds at most one rollout's canonical records before the replay barrier.
    pub(super) fn observe_rollout_staging(&mut self, bytes: usize) {
        self.rollout_staging_high_water = self.rollout_staging_high_water.max(bytes);
    }

    #[cfg(test)]
    pub(crate) const fn staging_high_water(&self) -> usize {
        self.rollout_staging_high_water
    }

    #[cfg(test)]
    pub(crate) const fn admission_high_water(&self) -> usize {
        self.admission_high_water
    }

    pub(super) fn clear(&mut self) {
        Arc::get_mut(&mut self.rows)
            .expect("replay mutations follow the updater read barrier")
            .clear();
        self.widths.counts.fill([0; 2]);
        self.widths.maxima = [0; 2];
        self.eviction_counter = 0;
        self.bytes = 0;
        self.admission_high_water = 0;
        self.rollout_staging_high_water = 0;
    }

    #[cfg(test)]
    pub(crate) fn row(&self, index: usize) -> Option<&ImitationRowData> {
        self.rows.get(index)
    }
}

const fn legacy_queue_bytes(rows: usize) -> usize {
    let slot =
        2 * size_of::<usize>() + 6 * size_of::<Vec<u8>>() + size_of::<f32>() + size_of::<bool>();
    rows.saturating_mul(2 * slot)
}

#[path = "runner_imitation_wire.rs"]
mod wire;
pub(super) use wire::SavedReplay;

/// The raw (pre-squash) action of an exploration step: `mean + std * N(0, 1)` on the free
/// tiers, the mean itself on the others.
///
/// A tier that is not free draws no random number, and with `std <= 0` nothing is drawn at all:
/// the result is the deterministic policy. This is written out instead of going through
/// `GaussianPolicy::sample_raw_masked` because that sampler clamps its log-std into the policy's
/// own range, which would turn a requested standard deviation of 0 into 0.05.
#[must_use]
pub fn explore_raw(mean: &[f32], free: &[bool], std: f32, rng: &mut Prng) -> Vec<f32> {
    mean.iter()
        .enumerate()
        .map(|(k, &m)| {
            if std > 0.0 && free.get(k).copied().unwrap_or(false) {
                std.mul_add(rng.standard_normal(), m)
            } else {
                m
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "runner_imitation_tests.rs"]
mod tests;
