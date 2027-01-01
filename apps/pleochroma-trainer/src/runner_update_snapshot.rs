//! Ownership and validation of update inputs before sending them to the learner.

use std::sync::Arc;

use pleochroma_ai::training::{ImitationReplay, TrainBatch};

use super::{
    super::imitation::LabelledStates, Reply, Request, RunnerError, TrainingRunner, UpdateDone,
    UpdateJob,
};
use pleochroma_ai::training::TrainError;

/// Row cap for a fixed-update replay snapshot.
///
/// The budget is the smaller of this, the update's possible minibatch draws, and the byte cap
/// below. Explicit full-epoch mode (`updates_per_round == 0`) retains all rows instead.
const MAX_REPLAY_SNAPSHOT_ROWS: usize = 65_536;
const MAX_REPLAY_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;

/// Single read lease over the replay at the end of one rollout.
#[derive(Debug)]
pub(in super::super) struct OwnedImitationBatch {
    pub(super) rows: Arc<ImitationReplay>,
    pub(super) selection: Option<Vec<usize>>,
}

impl OwnedImitationBatch {
    /// Reserves the bounded reservoir and its learner indices before sharing row ownership.
    pub(in super::super) fn snapshot(
        replay: &LabelledStates,
        seed: u64,
        row_budget: Option<usize>,
    ) -> Result<Self, RunnerError> {
        if replay.is_pinned() {
            return Err(RunnerError::UpdaterUnavailable(
                "an update already owns the replay snapshot",
            ));
        }
        let total = replay.len();
        let count = row_budget.map(|budget| {
            let max_row_bytes = replay.snapshot_width_bytes();
            let byte_rows = MAX_REPLAY_SNAPSHOT_BYTES
                .checked_div(max_row_bytes)
                .unwrap_or(MAX_REPLAY_SNAPSHOT_ROWS);
            budget
                .min(total)
                .min(MAX_REPLAY_SNAPSHOT_ROWS)
                .min(byte_rows)
        });
        let rows = count.unwrap_or(total);
        reserve_snapshot(replay, rows, count)?;
        let selection = count
            .map(|count| select_replay_rows(total, count, seed))
            .transpose()?;
        reserve_snapshot(replay, rows, selection.as_ref().map(Vec::capacity))?;
        Ok(Self {
            rows: replay.pin(),
            selection,
        })
    }
}

fn reserve_snapshot(
    replay: &LabelledStates,
    rows: usize,
    reservoir_capacity: Option<usize>,
) -> Result<(), RunnerError> {
    // Bounded replay contains at most as many rows as possible draws. The learner uses
    // a dense order and one byte of membership per row. Full replay needs only the order.
    let bounded = reservoir_capacity.is_some();
    let learner_indices = rows.saturating_mul(size_of::<usize>() + usize::from(bounded));
    let index_bytes = reservoir_capacity
        .unwrap_or(0)
        .saturating_mul(size_of::<usize>())
        .saturating_add(learner_indices);
    // Queue and parked result envelopes. Model export buffers and allocator/channel backing
    // are outside the replay payload accounting and contribute to measured process RSS.
    let controls = size_of::<Request>()
        + size_of::<Reply>()
        + size_of::<Result<UpdateDone, TrainError>>()
        + size_of::<Option<Result<UpdateDone, RunnerError>>>();
    let bounded_reserve = if bounded {
        MAX_REPLAY_SNAPSHOT_BYTES
    } else {
        0
    };
    let limit = replay
        .budget()
        .saturating_add(replay.fixed_bytes())
        .saturating_add(controls)
        .saturating_add(bounded_reserve);
    let needed = replay
        .retained_bytes()
        .saturating_add(index_bytes)
        .saturating_add(controls);
    if needed > limit || (bounded && index_bytes > bounded_reserve) {
        return Err(RunnerError::Data(format!(
            "replay snapshot needs {needed} accounted bytes, budget is {limit}"
        )));
    }
    Ok(())
}

/// Algorithm R with the historical seed stream, then original aggregate order.
fn select_replay_rows(total: usize, count: usize, seed: u64) -> Result<Vec<usize>, RunnerError> {
    let mut reservoir = Vec::new();
    reservoir
        .try_reserve_exact(count)
        .map_err(|error| RunnerError::Data(format!("cannot reserve replay indices: {error}")))?;
    reservoir.extend(0..count);
    let mut rng = pleochroma_ai::model::Prng::from_stream(seed, 0x534e_4150_5348_4f54);
    for index in count..total {
        let slot = rng.next_index(index + 1);
        if slot < count {
            reservoir[slot] = index;
        }
    }
    reservoir.sort_unstable();
    Ok(reservoir)
}

/// An owned PPO batch (the borrowed [`TrainBatch`] cannot cross to the update thread).
#[derive(Debug)]
pub(in super::super) struct OwnedPpoBatch {
    pub(in super::super) states: Vec<Vec<f32>>,
    pub(in super::super) actions: Vec<Vec<f32>>,
    pub(in super::super) old_log_probs: Vec<f32>,
    pub(in super::super) advantages: Vec<f32>,
    pub(in super::super) returns: Vec<f32>,
    pub(in super::super) n_tiers: Vec<usize>,
    pub(in super::super) free_tiers: Vec<Vec<bool>>,
}

impl OwnedPpoBatch {
    pub(in super::super) fn as_batch(&self) -> TrainBatch<'_> {
        TrainBatch {
            states: &self.states,
            actions: &self.actions,
            old_log_probs: &self.old_log_probs,
            advantages: &self.advantages,
            returns: &self.returns,
            n_tiers: &self.n_tiers,
            free_tiers: &self.free_tiers,
        }
    }
}

impl TrainingRunner {
    /// The PPO update's batch: GAE over the rollout buffer, then the owned samples.
    pub(in super::super) fn ppo_job(&mut self) -> Result<UpdateJob, RunnerError> {
        use crate::stats::observations::Phase;
        let bootstrap_started = Phase::Bootstrap.start();
        // Only the slots that produced a step have a rollout-tail value to bootstrap from.
        let used = self
            .buffer
            .worker_ids
            .iter()
            .copied()
            .max()
            .map_or(0, |last| last + 1);
        let mut continues = vec![false; used];
        for (&worker, end) in self.buffer.worker_ids.iter().zip(&self.buffer.ends) {
            continues[worker] = matches!(end, pleochroma_ai::training::EpisodeEnd::Continue);
        }
        let live: Vec<_> = (0..used).filter(|&worker| continues[worker]).collect();
        let observations: Vec<_> = live.iter().map(|&worker| &self.slots[worker].obs).collect();
        let mut last_values = vec![0.0; used];
        for (worker, value) in live.into_iter().zip(self.bootstrap_values(&observations)?) {
            last_values[worker] = value;
        }
        self.stats
            .telemetry
            .phase(Phase::Bootstrap, bootstrap_started);
        let gae_started = Phase::Gae.start();
        // The rewards enter GAE divided by the running std of the discounted return (the stored
        // steps keep the raw reward), so the critic regresses on O(1) targets.
        let reward_scale = self.normalizer.scale();
        self.buffer.compute_gae_per_worker(
            &last_values,
            self.cfg.ppo.gamma,
            self.cfg.ppo.gae_lambda,
            reward_scale,
        )?;
        self.stats.reward_scale = reward_scale;
        self.stats.explained_variance = self.buffer.explained_variance();
        self.stats.telemetry.phase(Phase::Gae, gae_started);

        let snapshot_started = Phase::Snapshot.start();
        let states: Vec<Vec<f32>> = self
            .buffer
            .steps
            .iter()
            .map(|s| s.observation.clone())
            .collect();
        let actions = self.buffer.steps.iter().enumerate()
            .map(|(row, step)| {
                step.action.iter().copied().enumerate().map(|(tier, action)| {
                    narrow_action(action).ok_or_else(|| RunnerError::Data(format!(
                        "PPO action {action} at rollout row {row}, tier {tier} is not a finite policy sample"
                    )))
                }).collect()
            }).collect::<Result<Vec<Vec<f32>>, RunnerError>>()?;
        let old_log_probs: Vec<f32> = self.buffer.steps.iter().map(|s| s.log_prob).collect();
        let job = UpdateJob::Ppo(OwnedPpoBatch {
            states,
            actions,
            old_log_probs,
            advantages: self.buffer.advantages.clone(),
            returns: self.buffer.returns.clone(),
            n_tiers: std::mem::take(&mut self.n_tiers),
            free_tiers: std::mem::take(&mut self.free_masks),
        });
        self.stats
            .telemetry
            .phase(Phase::Snapshot, snapshot_started);
        Ok(job)
    }
}

// A rollout action originates at f32 in the policy before being widened for trajectory
// storage. Accept it only if conversion recovers that exact sample, including subnormals.
fn narrow_action(value: f64) -> Option<f32> {
    let bits = value.to_bits();
    let sign = u32::try_from(bits >> 63).ok()? << 31;
    if value == 0.0 {
        return Some(f32::from_bits(sign));
    }
    let exponent = i32::try_from((bits >> 52) & 0x7ff).ok()? - 1023;
    if !(-149..=127).contains(&exponent) {
        return None;
    }
    let fraction = bits & ((1 << 52) - 1);
    let significand = (1 << 52) | fraction;
    let shift = 29 + (-126 - exponent).max(0);
    if significand & ((1 << shift) - 1) != 0 {
        return None;
    }
    let significand = u32::try_from(significand >> shift).ok()?;
    // In a normal value the leading 1 is implicit. Adding it to exponent - 1
    // encodes the biased exponent, while the subnormal case has no implicit bit.
    let exponent_bits = u32::try_from((exponent + 126).max(0)).ok()? << 23;
    Some(f32::from_bits(sign | (exponent_bits + significand)))
}

#[cfg(test)]
mod action_tests {
    use super::narrow_action;

    #[test]
    fn ppo_snapshot_accepts_exact_policy_samples_at_representation_boundaries() {
        for value in [
            0.0,
            -0.0,
            0.75,
            -0.75,
            f32::from_bits(1),
            f32::from_bits(0x7f_ffff),
            f32::MIN_POSITIVE,
            f32::MAX,
            f32::MIN,
        ] {
            assert_eq!(
                narrow_action(f64::from(value)).map(f32::to_bits),
                Some(value.to_bits())
            );
        }
        for value in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            1e-100,
            0.1,
        ] {
            assert!(narrow_action(value).is_none());
        }
    }
}

#[cfg(test)]
mod memory_doc_tests {
    use super::{MAX_REPLAY_SNAPSHOT_BYTES, MAX_REPLAY_SNAPSHOT_ROWS};

    fn documented_number<T: std::str::FromStr>(text: &str, prefix: &str, suffix: &str) -> T
    where
        T::Err: std::fmt::Debug,
    {
        let (value, _) = text
            .split_once(prefix)
            .expect("documented phrase")
            .1
            .split_once(suffix)
            .expect("documented number terminator");
        value
            .replace(',', "")
            .parse::<T>()
            .expect("documented number")
    }

    /// DOC-05: the replay snapshot caps in `IMITATION.md` match the trainer constants.
    #[test]
    fn imitation_guide_pins_the_replay_snapshot_caps() {
        const GUIDE: &str = include_str!("../IMITATION.md");
        let guide = GUIDE.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(MAX_REPLAY_SNAPSHOT_ROWS, 65_536);
        assert_eq!(MAX_REPLAY_SNAPSHOT_BYTES, 64 * 1024 * 1024);
        assert_eq!(
            documented_number::<usize>(&guide, "permitted draws, ", " rows"),
            MAX_REPLAY_SNAPSHOT_ROWS
        );
        let documented_mib: usize = documented_number(&guide, "rows and a ", " MiB snapshot rule");
        assert_eq!(documented_mib * 1024 * 1024, MAX_REPLAY_SNAPSHOT_BYTES);
        assert!(guide.contains(
            "For bounded updates, the deterministic snapshot selection is capped by the available rows, permitted draws, 65,536 rows and a 64 MiB snapshot rule based on the largest retained row width."
        ));
    }
}
