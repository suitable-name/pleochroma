//! Durable validation episodes at completed steps, including independent teacher progress.
//!
//! Each pass starts with a reset snapshot. Model, deployment, sampled and noise steps replay
//! from the last published episode, pilot RNG and accounting. After a successful step, the
//! journal publishes if the batching interval has elapsed or the pass is terminal. Oracle
//! steps always publish because their teacher records identify the exact pre-step state.
//!
//! The first teacher snapshot offered for an oracle step is published immediately. Subsequent
//! cumulative snapshots, including the end of the search, are eligible at the same interval.
//! The terminal pass record also includes step geometry, RNG and accounting in one payload.
//!
//! Both clocks are checked at safe boundaries. A long step or teacher unit can exceed the
//! interval. Interruption adds no publication of its own. Recovery reads the journal and
//! deterministically replays work after its stored positions.

use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use pleochroma_ai::env::{TeacherSearchSnapshot, recovery::EpisodeSnapshot};
use serde::{Deserialize, Serialize};

use super::{
    CaseProgress, ContinuousTierAction, EnvKind, EvalJob, GemstoneSetAttentionNetwork,
    InferenceScratch, Optics, Pilot, Played, RunnerError, action_from_direction,
    recovery::CaseJournal, work,
};
use crate::runner::progress::{ValidationPassPosition, ValidationTeacherProgress};

const LEGACY_VERSION: u32 = 2;
const PREVIOUS_VERSION: u32 = 3;
const VERSION: u32 = 4;

/// Minimum elapsed time for an ordinary publication at the next safe boundary.
const COMMIT_INTERVAL: Duration = Duration::from_secs(2);

/// Whether the step just played must be committed now (see the module docs).
fn commit_due(state: &PassSnapshot, since_commit: Duration) -> bool {
    state.done || matches!(state.pilot, Pilot::Oracle) || since_commit >= COMMIT_INTERVAL
}

/// Reference-only continuation must not initialize a cold policy backend unnecessarily.
pub(super) fn needs_policy(journal: &CaseJournal, sampled: bool) -> Result<bool, RunnerError> {
    for part in [Some("pass-model"), sampled.then_some("pass-sampled")]
        .into_iter()
        .flatten()
    {
        let saved: Option<PassSnapshot> = journal.load(part)?;
        if saved.is_none_or(|saved| !saved.schema_matches(journal.legacy()) || !saved.done) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// One atomic payload commits the accepted geometry, RNG and accounting together. A terminal
/// payload is also the completed-pass record, so no gap exists between the last step and its result.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PassSnapshot {
    version: u32,
    episode: EpisodeSnapshot,
    pilot: Pilot,
    steps: usize,
    evaluations: usize,
    #[serde(default)]
    evaluations_exact: Option<bool>,
    #[serde(default)]
    attempted_scales: Option<usize>,
    #[serde(default)]
    speculative_evaluations: Option<usize>,
    accepted: usize,
    consecutive_rejections: usize,
    rejections: BTreeMap<String, usize>,
    action_rms_sum: f64,
    base: Optics,
    elapsed_seconds: f64,
    done: bool,
}

impl Pilot {
    pub(super) const fn key(&self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Deployment => "deployment",
            Self::Sampled { .. } => "sampled",
            Self::DiagnosticSample { .. } => "matched-sampled",
            Self::Noise { .. } => "noise",
            Self::Oracle => "oracle",
        }
    }

    /// RNG state advances, but the pass kind and distribution cannot change during recovery.
    fn same_distribution(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Model, Self::Model)
            | (Self::Deployment, Self::Deployment)
            | (Self::Oracle, Self::Oracle) => true,
            (Self::Sampled { explore_std: a, .. }, Self::Sampled { explore_std: b, .. }) => {
                a.map(f32::to_bits) == b.map(f32::to_bits)
            }
            (Self::Noise { std: a, .. }, Self::Noise { std: b, .. }) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }
}

impl PassSnapshot {
    fn start(env: &EnvKind, pilot: Pilot, base: Optics) -> Result<Self, RunnerError> {
        Ok(Self {
            version: VERSION,
            episode: env.snapshot_episode()?,
            pilot,
            steps: 0,
            evaluations: 0,
            evaluations_exact: Some(true),
            attempted_scales: Some(0),
            speculative_evaluations: Some(0),
            accepted: 0,
            consecutive_rejections: 0,
            rejections: BTreeMap::new(),
            action_rms_sum: 0.0,
            base,
            elapsed_seconds: 0.0,
            done: false,
        })
    }

    const fn schema_matches(&self, legacy: bool) -> bool {
        (matches!(self.version, VERSION | PREVIOUS_VERSION) && self.episode.has_complete_identity())
            || (legacy && self.version == LEGACY_VERSION)
    }

    fn restore(
        &self,
        env: &mut EnvKind,
        expected: &Pilot,
        legacy: bool,
    ) -> Result<(), RunnerError> {
        let rejected = self
            .rejections
            .values()
            .try_fold(0usize, |sum, value| sum.checked_add(*value));
        let (components, yield_pct) = self.episode.baseline_measurements();
        let base = Optics {
            brilliance: components.tilt_brilliance_pct,
            windowing: components.windowing_pct,
            extinction: components.extinction_pct,
            yield_pct: yield_pct.unwrap_or(0.0),
        };
        let (max_steps, terminal_score) = env.episode_limits();
        let (base_score, score) = self.episode.scores();
        let deterministic = matches!(self.pilot, Pilot::Model | Pilot::Deployment);
        let stalled = deterministic
            && self.consecutive_rejections >= pleochroma_ai::inference::DEFAULT_STALL_STEPS;
        let oracle_refused = matches!(self.pilot, Pilot::Oracle) && rejected.is_some_and(|n| n > 0);
        let done = self.steps > 0
            && (self.steps >= max_steps || score < terminal_score || stalled || oracle_refused);
        if !self.schema_matches(legacy)
            || !self.pilot.same_distribution(expected)
            || self.accepted > self.steps
            || self.consecutive_rejections > self.steps - self.accepted
            || (!deterministic && self.consecutive_rejections != 0)
            || rejected != Some(self.steps - self.accepted)
            || (self.accepted == 0) != (base_score.to_bits() == score.to_bits())
            || self.evaluations < self.accepted
            || !self.valid_search_accounting()
            || (self.steps == 0 && (self.evaluations != 0 || self.action_rms_sum != 0.0))
            || !self.action_rms_sum.is_finite()
            || self.action_rms_sum < 0.0
            || !self.elapsed_seconds.is_finite()
            || self.elapsed_seconds < 0.0
            || self.base != base
            || self.done != done
        {
            return Err(RunnerError::Data(
                "invalid validation pass recovery payload".into(),
            ));
        }
        if self.episode.step_count() != self.steps {
            return Err(RunnerError::Data(
                "validation episode and pass step counts differ".into(),
            ));
        }
        env.restore_episode(&self.episode, legacy)?;
        Ok(())
    }

    fn valid_search_accounting(&self) -> bool {
        if self.version != VERSION {
            return self.evaluations_exact.is_none()
                && self.attempted_scales.is_none()
                && self.speculative_evaluations.is_none();
        }
        let Some(attempts) = self.attempted_scales else {
            return false;
        };
        self.evaluations_exact == Some(true)
            && self.speculative_evaluations == Some(0)
            && attempts >= self.steps
            && (self.steps != 0 || attempts == 0)
            && (self.pilot.key() == "oracle" || self.evaluations <= attempts)
    }

    fn validate_count_bound(&self, scales: &[f64], tiers: usize) -> Result<(), RunnerError> {
        let scale_limit = pleochroma_ai::env::policy_scale_attempt_limit(scales) as u128;
        let teacher_limit = if matches!(self.pilot, Pilot::Oracle) {
            3 * tiers as u128 + scale_limit + 8
        } else {
            0
        };
        let steps = self.steps as u128;
        if self.evaluations as u128 > steps * (scale_limit + teacher_limit)
            || self
                .attempted_scales
                .is_some_and(|attempts| attempts as u128 > steps * scale_limit)
        {
            return Err(RunnerError::Data(
                "validation evaluation counts exceed the possible search work".into(),
            ));
        }
        Ok(())
    }

    fn record_search(
        &mut self,
        info: &pleochroma_ai::env::StepInfo,
        teacher_evaluations: usize,
    ) -> Result<(), RunnerError> {
        let overflow = || RunnerError::Data("validation evaluation count overflow".into());
        let evaluations = self
            .evaluations
            .checked_add(teacher_evaluations)
            .and_then(|total| total.checked_add(info.evaluations))
            .ok_or_else(overflow)?;
        let add = |total: Option<usize>, step: Option<usize>| {
            total
                .zip(step)
                .map(|(total, step)| total.checked_add(step).ok_or_else(overflow))
                .transpose()
        };
        let attempted = add(self.attempted_scales, info.attempted_scales)?;
        let speculative = add(self.speculative_evaluations, info.speculative_evaluations)?;
        self.evaluations = evaluations;
        self.attempted_scales = attempted;
        self.speculative_evaluations = speculative;
        Ok(())
    }

    fn report_position(&self, progress: &CaseProgress<'_>, durable: bool) {
        let position = ValidationPassPosition {
            steps: self.steps,
            terminal: self.done,
        };
        progress.update_pass(&self.pilot, |pass| {
            pass.completed = position;
            if durable {
                pass.durable = Some(position);
            }
        });
    }

    fn played(self, env: &EnvKind, restored_complete: bool) -> Played {
        Played {
            obs: env.build_observation(),
            steps: self.steps,
            evaluations: self.evaluations,
            evaluations_exact: self.evaluations_exact,
            attempted_scales: self.attempted_scales,
            speculative_evaluations: self.speculative_evaluations,
            accepted: self.accepted,
            rejections: self.rejections,
            action_rms_sum: self.action_rms_sum,
            base: self.base,
            seconds: self.elapsed_seconds,
            restored_complete,
        }
    }
}

impl EvalJob<'_> {
    /// Continues a pass from its last committed step. A stored terminal step returns without a
    /// policy forward, RNG draw, optical evaluation, or repeated environment step.
    pub(super) fn play(
        &self,
        env: &mut EnvKind,
        pilot: Pilot,
        scratch: &mut InferenceScratch,
        progress: &CaseProgress<'_>,
        journal: Option<&CaseJournal>,
    ) -> Result<Played, RunnerError> {
        self.check_execution()?;
        progress.begin_pass(&pilot);
        let part = format!("pass-{}", pilot.key());
        let saved: Option<PassSnapshot> = journal
            .map(|journal| journal.load(&part))
            .transpose()?
            .flatten();
        let mut state = if let Some(saved) = saved {
            saved.validate_count_bound(&self.cfg.line_search, env.current_design().tiers.len())?;
            saved.restore(env, &pilot, journal.is_some_and(CaseJournal::legacy))?;
            saved.report_position(progress, true);
            progress.stage(&format!(
                "{}: restore committed step {}",
                pilot.name(),
                saved.steps
            ));
            if saved.done {
                self.check_execution()?;
                return Ok(saved.played(env, true));
            }
            saved
        } else {
            progress.stage(&format!("{}: reset episode", pilot.name()));
            let obs = env.reset(self.seed);
            self.check_backend()?;
            let state = PassSnapshot::start(env, pilot, Optics::from_global(&obs.global))?;
            state.report_position(progress, false);
            self.check_cancellation()?;
            if let Some(journal) = journal {
                journal.save(&part, &state)?;
                state.report_position(progress, true);
            }
            state
        };
        let elapsed_before = state.elapsed_seconds;
        let started = Instant::now();
        let mut committed = Instant::now();
        loop {
            self.check_execution()?;
            self.play_step(env, &mut state, scratch, progress, journal)?;
            state.elapsed_seconds = elapsed_before + started.elapsed().as_secs_f64();
            let part = part.as_str();
            let publish =
                journal.map(|journal| move |state: &PassSnapshot| journal.save(part, state));
            if self.finish_step(env, &mut state, progress, committed.elapsed(), publish)? {
                committed = Instant::now();
            }
            if state.done {
                return Ok(state.played(env, false));
            }
        }
    }

    fn finish_step(
        &self,
        env: &EnvKind,
        state: &mut PassSnapshot,
        progress: &CaseProgress<'_>,
        since_commit: Duration,
        publish: Option<impl FnOnce(&PassSnapshot) -> Result<(), RunnerError>>,
    ) -> Result<bool, RunnerError> {
        state.report_position(progress, false);
        self.check_cancellation()?;
        let Some(publish) = publish.filter(|_| commit_due(state, since_commit)) else {
            return Ok(false);
        };
        state.episode = env.snapshot_episode()?;
        progress.stage(&format!(
            "{} step {}: commit recovery",
            state.pilot.name(),
            state.steps
        ));
        self.check_cancellation()?;
        publish(state)?;
        state.report_position(progress, true);
        Ok(true)
    }

    fn play_step(
        &self,
        env: &mut EnvKind,
        state: &mut PassSnapshot,
        scratch: &mut InferenceScratch,
        progress: &CaseProgress<'_>,
        journal: Option<&CaseJournal>,
    ) -> Result<(), RunnerError> {
        let obs = env.build_observation();
        let max_step = env.max_step_deg();
        let oracle = matches!(state.pilot, Pilot::Oracle);
        let proposal = if oracle {
            if self.execution.is_some() {
                "host search control; CUDA geometry/optics"
            } else {
                "CPU search/geometry/optics"
            }
        } else {
            self.backend
        };
        progress.stage(&format!(
            "{} step {}: {proposal}",
            state.pilot.name(),
            state.steps + 1
        ));
        let (mut action, teacher_evaluations) = if oracle {
            self.recovered_oracle_action(env, max_step, state.steps, progress, journal)?
        } else {
            self.propose(env, &obs, &mut state.pilot, scratch, progress)?
        };
        self.check_execution()?;
        if !oracle {
            GemstoneSetAttentionNetwork::project_actions(
                &mut action,
                &obs.tiers,
                obs.global.target_critical_angle_deg,
                max_step,
            );
        }
        let free = obs.free_tier_mask();
        let count = free.iter().filter(|&&movable| movable).count();
        if count > 0 {
            let squared: f64 = action
                .deltas_deg
                .iter()
                .zip(&free)
                .filter(|(_, movable)| **movable)
                .map(|(delta, _)| delta * delta)
                .sum();
            state.action_rms_sum += (squared / count as f64).sqrt();
        }
        // The teacher verifies its command under the same first-accepted search as deployment.
        let scales = &self.cfg.line_search;
        let backend = if self.execution.is_some() {
            "CUDA"
        } else {
            "CPU"
        };
        progress.stage(&format!(
            "{} step {}: geometry and optical scoring on {backend}",
            state.pilot.name(),
            state.steps + 1,
        ));
        let step = env.step_scaled(&action, scales);
        self.check_backend()?;
        // A cancelled accelerated search can look like a physical refusal. A CPU step
        // or an accepted accelerated step reached a valid boundary even if stop is pending.
        if self.execution.is_some() && step.info.scale.is_none() {
            self.check_cancellation()?;
        }
        state.record_search(&step.info, teacher_evaluations)?;
        state.steps += 1;
        state.accepted += usize::from(step.info.scale.is_some());
        if let Some(reason) = &step.info.rejection {
            *state.rejections.entry(format!("{reason:?}")).or_insert(0) += 1;
        }
        let stall_limit = match state.pilot {
            Pilot::DiagnosticSample { stall_limit, .. } => stall_limit,
            Pilot::Model | Pilot::Deployment => pleochroma_ai::inference::DEFAULT_STALL_STEPS,
            _ => 0,
        };
        let stalled = stall_limit > 0
            && pleochroma_ai::inference::policy_stalled(
                &mut state.consecutive_rejections,
                step.info.rejection.is_some(),
                stall_limit,
            );
        state.done =
            step.terminated || step.truncated || stalled || (oracle && step.info.scale.is_none());
        Ok(())
    }

    fn recovered_oracle_action(
        &self,
        env: &EnvKind,
        max_step: f64,
        steps: usize,
        progress: &CaseProgress<'_>,
        journal: Option<&CaseJournal>,
    ) -> Result<(ContinuousTierAction, usize), RunnerError> {
        let Some(journal) = journal else {
            return Ok(self.oracle_action(env, max_step, progress));
        };
        // A new accepted state must never consume an earlier state's teacher continuation.
        let part = format!("oracle-teacher-{steps:06}");
        let saved = journal.load(&part)?;
        self.recover_teacher(
            env,
            max_step,
            progress,
            TeacherProgress::new(steps + 1, saved.as_ref()),
            saved,
            &|snapshot| journal.save(&part, snapshot),
        )
    }

    fn recover_teacher(
        &self,
        env: &EnvKind,
        max_step: f64,
        progress: &CaseProgress<'_>,
        teacher: TeacherProgress,
        saved: Option<TeacherSearchSnapshot>,
        save: &(dyn Fn(&TeacherSearchSnapshot) -> Result<(), RunnerError> + Sync),
    ) -> Result<(ContinuousTierAction, usize), RunnerError> {
        teacher.report(progress);
        let publisher = Mutex::new(teacher);
        let h = self.cfg.label_h_deg.unwrap_or(max_step);
        let label = work::oracle_with_recovery(
            env,
            h,
            &self.cfg.line_search,
            progress.tail,
            saved,
            &|snapshot| {
                publisher
                    .lock()
                    .map_err(|_| "teacher publisher poisoned".to_owned())?
                    .record(
                        snapshot,
                        progress,
                        Instant::now,
                        || self.check_execution(),
                        save,
                    )
            },
        );
        let mut teacher = publisher
            .into_inner()
            .map_err(|_| RunnerError::Data("teacher publisher poisoned".into()))?;
        if let Some(error) = teacher.error {
            return Err(error);
        }
        let label = label.map_err(RunnerError::Data)?;
        // A complete restored snapshot can produce a label without any checkpoint callback.
        teacher.confirm_restore();
        teacher.report(progress);
        let raw = label
            .action_target
            .unwrap_or_else(|| vec![0.0; label.tiers.len()]);
        Ok((action_from_direction(&raw, max_step), label.evaluations))
    }
}

struct TeacherProgress {
    position: ValidationTeacherProgress,
    restored_units: Option<usize>,
    last_commit: Option<Instant>,
    error: Option<RunnerError>,
}

impl TeacherProgress {
    fn new(step: usize, saved: Option<&TeacherSearchSnapshot>) -> Self {
        Self {
            position: ValidationTeacherProgress {
                step,
                completed_units: 0,
                durable_units: None,
            },
            restored_units: saved.map(TeacherSearchSnapshot::completed_units),
            last_commit: None,
            error: None,
        }
    }

    const fn confirm_restore(&mut self) {
        if let Some(units) = self.restored_units.take() {
            self.position.completed_units = units;
            self.position.durable_units = Some(units);
        }
    }

    fn report(&self, progress: &CaseProgress<'_>) {
        progress.update_pass(&Pilot::Oracle, |pass| {
            pass.teacher = Some(self.position.clone());
        });
    }

    /// Search callbacks are ordered and cumulative. A publish or cancellation failure
    /// leaves the durable cursor unchanged and blocks any later callbacks from publishing.
    fn record(
        &mut self,
        snapshot: &TeacherSearchSnapshot,
        progress: &CaseProgress<'_>,
        clock: impl Fn() -> Instant,
        check: impl FnOnce() -> Result<(), RunnerError>,
        save: impl FnOnce(&TeacherSearchSnapshot) -> Result<(), RunnerError>,
    ) -> Result<(), String> {
        if let Some(error) = &self.error {
            return Err(error.to_string());
        }
        // A callback is only reached after the teacher validates the restored snapshot.
        self.confirm_restore();
        let units = snapshot.completed_units();
        self.position.completed_units = units;
        self.report(progress);
        progress.stage(&format!(
            "oracle step {}: {units} teacher units completed",
            self.position.step
        ));
        let result = check().and_then(|()| {
            if self
                .last_commit
                .is_none_or(|last| clock().saturating_duration_since(last) >= COMMIT_INTERVAL)
            {
                save(snapshot)?;
                self.last_commit = Some(clock());
                self.position.durable_units = Some(units);
                self.report(progress);
            }
            Ok(())
        });
        if let Err(error) = result {
            let message = error.to_string();
            self.error = Some(error);
            return Err(message);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "runner_eval_episode_tests.rs"]
mod tests;
