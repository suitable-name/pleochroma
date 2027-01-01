//! Replay recovery retains the parallel `MessagePack` interchange while owning rows only once.

use std::{collections::VecDeque, mem::size_of};

use serde::{
    Deserialize, Serialize, Serializer,
    ser::{SerializeSeq, SerializeStruct},
};

use super::{
    ImitationReplay, ImitationRowData, LabelledSample, LabelledStates, N_COMPONENTS, RunnerError,
    legacy_queue_bytes,
};

struct Column<'a, T> {
    rows: &'a ImitationReplay,
    value: fn(&'a ImitationRowData, usize) -> T,
}

impl<T: Serialize> Serialize for Column<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.rows.len()))?;
        for (row, charged) in self.rows.iter() {
            sequence.serialize_element(&(self.value)(row, charged))?;
        }
        sequence.end()
    }
}

impl Serialize for LabelledStates {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let rows = &self.rows;
        let mut record = serializer.serialize_struct("LabelledStates", 13)?;
        record.serialize_field("cap", &self.cap)?;
        record.serialize_field("eviction_counter", &self.eviction_counter)?;
        record.serialize_field("byte_limit", &self.byte_limit)?;
        record.serialize_field("bytes", &self.bytes)?;
        record.serialize_field(
            "row_bytes",
            &Column {
                rows,
                value: |_, charged| charged,
            },
        )?;
        record.serialize_field(
            "states",
            &Column {
                rows,
                value: |row, _| &row.state,
            },
        )?;
        record.serialize_field(
            "n_tiers",
            &Column {
                rows,
                value: |row, _| row.free.len(),
            },
        )?;
        record.serialize_field(
            "free_tiers",
            &Column {
                rows,
                value: |row, _| &row.free,
            },
        )?;
        record.serialize_field(
            "sensitivities",
            &Column {
                rows,
                value: |row, _| &row.sensitivities,
            },
        )?;
        record.serialize_field(
            "score_slopes",
            &Column {
                rows,
                value: |row, _| &row.score_slopes,
            },
        )?;
        record.serialize_field(
            "action_targets",
            &Column {
                rows,
                value: |row, _| &row.actions,
            },
        )?;
        record.serialize_field(
            "oracle_gain",
            &Column {
                rows,
                value: |row, _| row.gain,
            },
        )?;
        record.serialize_field(
            "rejected_actions",
            &Column {
                rows,
                value: |row, _| row.rejected,
            },
        )?;
        record.end()
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Serialize))]
pub(in crate::runner) struct SavedReplay {
    cap: usize,
    #[serde(default)]
    eviction_counter: u64,
    byte_limit: usize,
    bytes: usize,
    row_bytes: VecDeque<usize>,
    states: VecDeque<Vec<f32>>,
    n_tiers: VecDeque<usize>,
    free_tiers: VecDeque<Vec<bool>>,
    sensitivities: VecDeque<Vec<[f32; N_COMPONENTS]>>,
    score_slopes: VecDeque<Vec<f32>>,
    action_targets: VecDeque<Vec<f32>>,
    oracle_gain: VecDeque<f32>,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    rejected_actions: VecDeque<bool>,
}

impl SavedReplay {
    pub(in crate::runner) fn into_replay(
        mut self,
        cap: usize,
        max_tiers: usize,
        byte_limit: usize,
    ) -> Result<LabelledStates, RunnerError> {
        self.validate_queues(cap, byte_limit)?;
        let mut replay = LabelledStates::with_budget(cap, byte_limit, max_tiers)?;
        replay.eviction_counter = self.eviction_counter;
        for index in 0..self.states.len() {
            let (row, charged) = self.next_row(index)?;
            replay
                .admit(row, charged)
                .map_err(|error| invalid_row(index, &error.to_string()))?;
        }
        replay.normalize_queue_capacity();
        if replay.legacy_budget_bytes() > byte_limit
            || replay.rows.reserve_bytes_for_full_epoch() > byte_limit
        {
            return Err(RunnerError::Data(
                "saved replay exceeds its committed byte budget".into(),
            ));
        }
        Ok(replay)
    }

    fn validate_queues(&self, cap: usize, byte_limit: usize) -> Result<(), RunnerError> {
        let rows = self.states.len();
        let lengths = [
            self.row_bytes.len(),
            self.n_tiers.len(),
            self.free_tiers.len(),
            self.sensitivities.len(),
            self.score_slopes.len(),
            self.action_targets.len(),
            self.oracle_gain.len(),
        ];
        if self.cap != cap
            || self.byte_limit != byte_limit
            || rows > cap
            || self.bytes.saturating_add(legacy_queue_bytes(rows)) > byte_limit
            || (!self.rejected_actions.is_empty() && self.rejected_actions.len() != rows)
            || lengths.iter().any(|&length| length != rows)
            || self
                .row_bytes
                .iter()
                .try_fold(0usize, |sum, n| sum.checked_add(*n))
                != Some(self.bytes)
        {
            return Err(RunnerError::Data(
                "invalid saved replay queue lengths or limits".into(),
            ));
        }
        Ok(())
    }

    fn next_row(&mut self, index: usize) -> Result<(ImitationRowData, usize), RunnerError> {
        let bad_length = || invalid_row(index, "parallel columns disagree");
        let row = ImitationRowData {
            state: self.states.pop_front().ok_or_else(bad_length)?,
            free: self.free_tiers.pop_front().ok_or_else(bad_length)?,
            sensitivities: self.sensitivities.pop_front().ok_or_else(bad_length)?,
            score_slopes: self.score_slopes.pop_front().ok_or_else(bad_length)?,
            actions: self.action_targets.pop_front().ok_or_else(bad_length)?,
            gain: self.oracle_gain.pop_front().ok_or_else(bad_length)?,
            rejected: self.rejected_actions.pop_front().unwrap_or(false),
        };
        let tiers = self.n_tiers.pop_front().ok_or_else(bad_length)?;
        let charged = self.row_bytes.pop_front().ok_or_else(bad_length)?;
        let minimum = size_of::<LabelledSample>()
            + (row.state.len() + row.score_slopes.len() + row.actions.len()) * size_of::<f32>()
            + row.free.len() * size_of::<bool>()
            + row.sensitivities.len() * size_of::<[f32; N_COMPONENTS]>();
        if tiers != row.free.len() || charged < minimum {
            return Err(invalid_row(
                index,
                "tier count or retained bytes are inconsistent",
            ));
        }
        Ok((row, charged))
    }
}

fn invalid_row(index: usize, detail: &str) -> RunnerError {
    RunnerError::Data(format!("invalid saved replay row {index}: {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_ai::env::{TeacherLabel, flat_len};

    fn fixture() -> LabelledStates {
        let mut replay = LabelledStates::new(4);
        let mut state = vec![0.0; flat_len(2)];
        state[0] = 0.7;
        let label = TeacherLabel {
            tiers: vec![None; 2],
            oracle_gain: Some(0.0),
            oracle_scale: None,
            action_target: None,
            evaluations: 0,
        };
        replay
            .push(
                LabelledSample::new(state, vec![true; 2], &label)
                    .with_rollout_evidence(&[0.4, -0.5], false),
            )
            .unwrap();
        replay
    }

    fn from_wire(replay: &LabelledStates) -> SavedReplay {
        rmp_serde::from_slice(&rmp_serde::to_vec_named(replay).unwrap()).unwrap()
    }

    fn decode(
        saved: SavedReplay,
        original: &LabelledStates,
    ) -> Result<LabelledStates, RunnerError> {
        saved.into_replay(original.cap, 4, original.byte_limit)
    }

    #[test]
    fn wire_columns_keep_legacy_map_bytes_and_sentinels() {
        let replay = fixture();
        let mut saved = from_wire(&replay);
        assert_eq!(
            rmp_serde::to_vec_named(&saved).unwrap(),
            rmp_serde::to_vec_named(&replay).unwrap()
        );
        assert!(saved.rejected_actions[0]);
        let bits = f32::from_bits(0x7FC0_0567);
        saved.score_slopes[0][0] = bits;
        saved.sensitivities[0][0][2] = bits;
        saved.rejected_actions.clear();
        // Historical writers omitted the rejection column. Finite proposals were positive.
        let legacy = rmp_serde::to_vec_named(&saved).unwrap();
        let restored = decode(rmp_serde::from_slice(&legacy).unwrap(), &replay).unwrap();
        let row = restored.row(0).unwrap();
        assert!(!row.rejected);
        assert_eq!(row.score_slopes[0].to_bits(), bits.to_bits());
        assert_eq!(row.sensitivities[0][2].to_bits(), bits.to_bits());
        assert_eq!(row.actions, [0.4, -0.5]);
    }

    #[test]
    fn invalid_wire_rejects_bad_totals_widths_sentinels_and_an_over_budget_queue() {
        let replay = fixture();
        let mut saved = from_wire(&replay);
        saved.bytes = 0;
        saved.row_bytes[0] = 0;
        assert!(decode(saved, &replay).is_err());
        let mut saved = from_wire(&replay);
        saved.states[0].push(0.0);
        assert!(decode(saved, &replay).is_err());
        let mut saved = from_wire(&replay);
        saved.action_targets[0][0] = f32::NAN;
        assert!(decode(saved, &replay).is_err());
        let mut saved = from_wire(&replay);
        saved.oracle_gain[0] = f32::INFINITY;
        assert!(decode(saved, &replay).is_err());
        let mut saved = from_wire(&replay);
        saved.rejected_actions.push_back(false);
        assert!(decode(saved, &replay).is_err());
        let mut saved = from_wire(&replay);
        saved.bytes = replay.byte_limit;
        saved.row_bytes[0] = replay.byte_limit;
        assert!(decode(saved, &replay).is_err());
        assert_eq!(replay.len(), 1);
    }
}
