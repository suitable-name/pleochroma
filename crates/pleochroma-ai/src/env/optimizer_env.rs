//! Reinforcement learning environment for single-material gemstone cut optimization.
//!
//! Keeps the design's material fixed (the one it was authored for: its named preset and
//! overrides, or the `.asc` refractive index) and explores joint angle adjustments of the
//! movable tiers, mimicking `pleochroma-cut-core::optimize` while training an RL agent to
//! navigate the coupled non-convex optical space directly.
//!
//! The MDP is greedy (see `traits`): a candidate replaces the current design only when it is
//! a valid, girdle-keeping, non-regressing stone that scores strictly lower. A step may try
//! its action at several scales (a line search, [`OptimizerEnv::step_scaled`]) and keeps the
//! first improving one. The shared scorer includes yield when measurable and both face-up tone
//! goals. Imported `.asc` designs pin every tier to a mast; with
//! [`OptimizerEnvConfig::vary_anchored`] (the default) those tiers turn about their measured
//! hinge, as in the editor's Optimize.

use super::{
    action::ContinuousTierAction,
    common::{
        CoreSettings, CoreStep, DEFAULT_MIN_GIRDLE_RATIO, DEFAULT_TERMINAL_SCORE, EnvCore,
        design_source_material,
    },
    error::EnvError,
    material_features::MaterialFeatures,
    observation::GemstoneObservation,
    recovery::EpisodeSnapshot,
    reward::RewardConfig,
    teacher::{OracleOutcome, TeacherLabel, TierProbe},
    traits::{GemstoneRlEnv, Step},
};
use pleochroma::optics::raytracer::LightingPreset;
use pleochroma_cut_core::{
    Design, ObjectiveComponents, ObjectiveWeights, ResolvedMaterial, ShapeTarget,
    optimize::ObjectiveFidelity,
};
use std::collections::{BTreeMap, BTreeSet};

/// Environment configuration for cut optimization.
#[derive(Debug, Clone)]
pub struct OptimizerEnvConfig {
    /// Maximum search steps per episode (at least 1). Default 60, so the reachable range per
    /// episode (`max_steps * max_step_deg`) stays 30 degrees at the default step.
    pub max_steps: usize,
    /// Maximum angle delta permitted in a single step, degrees (finite, positive). Default
    /// 0.5: a joint one-degree move of every tier failed the manufacturability gate on 50 to
    /// 80 % of random proposals of a 24-free-tier design.
    pub max_step_deg: f64,
    /// Reward function weights and penalties.
    pub reward_config: RewardConfig,
    /// Objective scoring weights, including measured yield and either tone goal when available.
    pub weights: ObjectiveWeights,
    /// Evaluation fidelity during rollouts (Fast vs Full).
    pub fidelity: ObjectiveFidelity,
    /// Lighting preset used for training and endpoint scoring.
    pub lighting: LightingPreset,
    /// Optional shape target and additive penalty.
    pub shape_target: Option<ShapeTarget>,
    /// Probe displacement in degrees, also represented in observations.
    pub probe_scale_deg: f64,
    /// Optional allow-list of angle coordinates; coupled mast repairs remain enabled.
    pub only_tiers: Option<BTreeSet<usize>>,
    /// Inclusive authored-angle bounds by tier index.
    pub angle_bounds: BTreeMap<usize, (f64, f64)>,
    /// Optional measured source material override (for deterministic material augmentation).
    pub source_material_override: Option<ResolvedMaterial>,
    /// Let `ScaleReference` tiers (every tier of an imported `.asc`) move by turning about
    /// their hinge. Off, only meet-constrained tiers move and an imported design has none.
    pub vary_anchored: bool,
    /// An episode terminates when the score falls below this. Default `0.0`: ordinary positive
    /// scores continue to the step limit.
    pub terminal_score: f32,
    /// Fraction of the base design's thinnest girdle gap a candidate must keep (`0..=1`).
    pub min_girdle_ratio: f32,
}

impl Default for OptimizerEnvConfig {
    fn default() -> Self {
        Self {
            max_steps: 60,
            max_step_deg: 0.5,
            reward_config: RewardConfig::default(),
            weights: ObjectiveWeights::default(),
            fidelity: ObjectiveFidelity::Fast,
            lighting: LightingPreset::IsoHemisphere,
            shape_target: None,
            probe_scale_deg: 0.25,
            only_tiers: None,
            angle_bounds: BTreeMap::new(),
            source_material_override: None,
            vary_anchored: true,
            terminal_score: DEFAULT_TERMINAL_SCORE,
            min_girdle_ratio: DEFAULT_MIN_GIRDLE_RATIO,
        }
    }
}

/// The single-material RL optimization environment.
pub struct OptimizerEnv {
    config: OptimizerEnvConfig,
    source: ResolvedMaterial,
    pub(super) source_features: MaterialFeatures,
    pub(super) core: EnvCore,
}

impl OptimizerEnv {
    /// Construct a new optimizer environment seeded from a baseline design.
    ///
    /// # Errors
    ///
    /// [`EnvError`] when configuration is invalid, the design cannot be solved and scored, or
    /// no tier can move. A no-light result is scored normally and is not rejected at construction.
    pub fn new(design: Design, config: OptimizerEnvConfig) -> Result<Self, EnvError> {
        Self::build(design, config, None, None)
    }

    /// Restores an episode without repeating its optical measurements.
    ///
    /// # Errors
    /// Refuses changed baseline inputs or malformed saved measurements and features.
    pub fn from_episode(
        design: Design,
        config: OptimizerEnvConfig,
        snapshot: &EpisodeSnapshot,
    ) -> Result<Self, EnvError> {
        Self::from_episode_with_execution(design, config, snapshot, None)
    }

    /// Restore and verify an episode using the same execution services as its original route.
    ///
    /// # Errors
    /// As [`Self::from_episode`], including a failure of the selected execution service.
    pub fn from_episode_with_execution(
        design: Design,
        config: OptimizerEnvConfig,
        snapshot: &EpisodeSnapshot,
        execution: Option<std::sync::Arc<super::runtime::EnvExecution>>,
    ) -> Result<Self, EnvError> {
        Self::build(design, config, Some(snapshot), execution)
    }

    pub(super) fn build(
        design: Design,
        config: OptimizerEnvConfig,
        snapshot: Option<&EpisodeSnapshot>,
        execution: Option<std::sync::Arc<super::runtime::EnvExecution>>,
    ) -> Result<Self, EnvError> {
        let source = config
            .source_material_override
            .clone()
            .unwrap_or_else(|| design_source_material(&design));
        let settings = CoreSettings {
            max_steps: config.max_steps,
            max_step_deg: config.max_step_deg,
            weights: config.weights,
            fidelity: config.fidelity,
            terminal_score: config.terminal_score,
            min_girdle_ratio: config.min_girdle_ratio,
            vary_anchored: config.vary_anchored,
            task_kind: 0.0,
            lighting: config.lighting,
            shape_target: config.shape_target,
            probe_scale_deg: config.probe_scale_deg,
            only_tiers: config.only_tiers.clone(),
            angle_bounds: config.angle_bounds.clone(),
        };
        let core = match snapshot {
            Some(saved) => EnvCore::from_episode(
                design,
                source.gem.clone(),
                settings,
                config.reward_config.clone(),
                saved,
                execution,
            ),
            None => EnvCore::with_execution(
                design,
                source.gem.clone(),
                settings,
                config.reward_config.clone(),
                execution,
            ),
        }?;
        let source_features = match snapshot {
            Some(saved) => saved.checked_features(&core, &source, &source)?.0,
            None => super::recovery::material_features(&core, &source)?,
        };
        Ok(Self {
            config,
            source,
            source_features,
            core,
        })
    }

    /// The configuration the environment was built with.
    #[must_use]
    pub const fn config(&self) -> &OptimizerEnvConfig {
        &self.config
    }

    /// The material the design is scored in.
    #[must_use]
    pub const fn source_material(&self) -> &ResolvedMaterial {
        &self.source
    }

    /// Indices of the free tiers, the ones an action may move.
    #[must_use]
    pub fn free_tier_indices(&self) -> &[usize] {
        self.core.free_tiers()
    }

    /// The design the episode started from.
    #[must_use]
    pub const fn base_design(&self) -> &Design {
        self.core.base_design()
    }

    pub(crate) fn preservation_baseline(
        &self,
    ) -> std::sync::Arc<pleochroma_cut_core::meet_preservation::MeetPreservationBaseline> {
        self.core.preservation_baseline()
    }

    /// The design accepted so far in this episode; its score never rises.
    #[must_use]
    pub const fn current_design(&self) -> &Design {
        self.core.current_design()
    }

    /// Score of the base design under the configured fidelity (lower is better).
    #[must_use]
    pub const fn base_score(&self) -> f32 {
        self.core.base_score()
    }

    /// Score of [`Self::current_design`] under the configured fidelity.
    #[must_use]
    pub const fn current_score(&self) -> f32 {
        self.core.current_score()
    }

    /// Lowest score reached this episode (equals [`Self::current_score`]).
    #[must_use]
    pub const fn best_score(&self) -> f32 {
        self.core.best_score()
    }

    /// Optical components of the base design.
    #[must_use]
    pub const fn base_components(&self) -> ObjectiveComponents {
        self.core.base_components()
    }

    /// Optical components of [`Self::current_design`].
    #[must_use]
    pub const fn current_components(&self) -> ObjectiveComponents {
        self.core.current_components()
    }

    /// Components of the most recently scored proposal; `None` until one was scored this
    /// episode.
    #[must_use]
    pub const fn last_components(&self) -> Option<ObjectiveComponents> {
        self.core.last_components()
    }

    /// Steps taken in the current episode.
    #[must_use]
    pub const fn step_count(&self) -> usize {
        self.core.step_count()
    }

    /// Extract an observation from the current state.
    #[must_use]
    pub fn build_observation(&self) -> GemstoneObservation {
        self.core.observation(
            &self.source,
            &self.source,
            &self.source_features,
            &self.source_features,
        )
    }

    /// The objective weights the environment scores with (they are also in the observation,
    /// as fractions: `GlobalFeature::weight_fractions`).
    #[must_use]
    pub const fn weights(&self) -> &ObjectiveWeights {
        self.core.weights()
    }

    /// Per-tier score sensitivity at the current design, in score points per degree (lower
    /// score is better, so a negative entry means "increase this tier's angle").
    ///
    /// One entry per tier of the design: `None` for a tier the environment does not move, and
    /// for a free tier whose `+h_deg` and `-h_deg` candidates are both refused (unsafe, open,
    /// unscorable, or failing a gate). A side is measured at its executable displacement after
    /// angle bounds and policy squashing. Two feasible sides give a centered derivative
    /// (nonuniform if their lengths differ). One feasible side gives a one-sided slope
    /// against the current score. These are the score slopes of [`Self::teacher_label`]. Cost: one
    /// or two candidate evaluations per free tier. The environment is left unchanged (no step
    /// counted). An `h_deg` that is not finite and positive gives all `None`.
    #[must_use]
    pub fn score_gradient_fd(&self, h_deg: f64) -> Vec<Option<f32>> {
        self.core.score_gradient_fd(h_deg)
    }

    /// Measure component sensitivities and a verified improving behavior target.
    ///
    /// The target is the best measured coordinate or gradient-scale action, with at most
    /// eight additional rescue attempts when neither improves. No winner is not proof of a
    /// local optimum. Empty `scales`
    /// requests sensitivities only; an invalid `h_deg` gives an empty label. Pure: no state
    /// changes or steps are counted. See [`TeacherLabel`].
    #[must_use]
    pub fn teacher_label(&self, h_deg: f64, scales: &[f64]) -> TeacherLabel {
        self.core.teacher_label(h_deg, scales)
    }

    /// The probe of one tier: the unit of work of [`Self::teacher_label`], for a caller that
    /// schedules the probes of many environments itself.
    ///
    /// Both `+h_deg` and `-h_deg`, measured against the current design as the label measures
    /// each free tier; see [`TierProbe`]. `sensitivity: None` with `evaluations: 0` for a tier
    /// that is not free (pinned, or an index beyond the design's tiers) and for an `h_deg` that
    /// is not finite and positive; `sensitivity: None` with the evaluations actually spent when
    /// both candidates are refused. Pure and `&self`: no state changes, and probes of different
    /// tiers may run on different threads at once. Join the probes with
    /// [`Self::teacher_label_from_probes`] from this exact unchanged state.
    #[must_use]
    pub fn probe_tier(&self, tier: usize, h_deg: f64) -> TierProbe {
        self.core.probe_tier(tier, h_deg)
    }

    /// Finish a teacher label using previously measured probes of this unchanged state.
    ///
    /// Supply exactly one probe per tier, using the same `h_deg`. Stale or foreign probes
    /// violate this contract: provenance cannot be recovered from their numeric values.
    /// Malformed lengths or nonfinite measurements return an empty label.
    #[must_use]
    pub fn teacher_label_from_probes(
        &self,
        h_deg: f64,
        probes: &[TierProbe],
        scales: &[f64],
    ) -> TeacherLabel {
        self.teacher_label_from_probes_adaptive(h_deg, probes, scales, &|| false)
    }

    /// Finish the same label; on a Rayon pool worker its gradient candidates fan out, off a
    /// pool they do while `parallel` reports spare capacity.
    ///
    /// Results and costs are deterministic; the same probe provenance contract applies.
    #[must_use]
    pub fn teacher_label_from_probes_adaptive(
        &self,
        h_deg: f64,
        probes: &[TierProbe],
        scales: &[f64],
        parallel: &(dyn Fn() -> bool + Sync),
    ) -> TeacherLabel {
        self.core
            .teacher_label_from_probes_adaptive(h_deg, probes, scales, parallel)
    }

    /// The oracle step of a label for the given score slopes: the steepest-descent action of
    /// `slopes` (one entry per tier of the design, `score_slopes` of the probes in
    /// `env::teacher`) tried at `scales` in order, without changing the environment.
    ///
    /// The gain is the current score minus the score of the first accepted scale, `Some(0.0)`
    /// when none was accepted. The default outcome (no gain, no scale, no evaluation) is the
    /// answer for empty or unusable `scales` (this differs from [`GemstoneRlEnv::step_scaled`],
    /// where an empty list means the unit scale), for `slopes` of any other length than the
    /// design's tier count, and for slopes without a finite entry. See [`OracleOutcome`].
    /// Pure, like [`Self::probe_tier`].
    #[must_use]
    pub fn oracle_outcome(&self, slopes: &[Option<f32>], scales: &[f64]) -> OracleOutcome {
        self.core.oracle_outcome(slopes, scales)
    }

    /// Compatibility bridge to [`Self::oracle_outcome`]. The flag is ignored.
    #[deprecated(since = "0.13.0", note = "use oracle_outcome for ordered scale search")]
    #[must_use]
    pub fn oracle_outcome_with(
        &self,
        slopes: &[Option<f32>],
        scales: &[f64],
        _parallel: bool,
    ) -> OracleOutcome {
        self.oracle_outcome(slopes, scales)
    }

    /// Compatibility bridge to [`GemstoneRlEnv::step_scaled`]. The flag is ignored.
    #[deprecated(
        since = "0.13.0",
        note = "use GemstoneRlEnv::step_scaled for ordered scale search"
    )]
    pub fn step_scaled_with(
        &mut self,
        action: &ContinuousTierAction,
        scales: &[f64],
        _parallel: bool,
    ) -> Step<GemstoneObservation> {
        self.step_scaled(action, scales)
    }

    /// Compatibility bridge to [`Self::oracle_outcome`]. The callback is never called.
    #[deprecated(since = "0.13.0", note = "use oracle_outcome for ordered scale search")]
    #[must_use]
    pub fn oracle_outcome_adaptive(
        &self,
        slopes: &[Option<f32>],
        scales: &[f64],
        _parallel: &(dyn Fn() -> bool + Sync),
    ) -> OracleOutcome {
        self.oracle_outcome(slopes, scales)
    }

    /// Compatibility bridge to [`GemstoneRlEnv::step_scaled`]. The callback is never called.
    #[deprecated(
        since = "0.13.0",
        note = "use GemstoneRlEnv::step_scaled for ordered scale search"
    )]
    pub fn step_scaled_adaptive(
        &mut self,
        action: &ContinuousTierAction,
        scales: &[f64],
        _parallel: &(dyn Fn() -> bool + Sync),
    ) -> Step<GemstoneObservation> {
        self.step_scaled(action, scales)
    }

    /// The step the trait methods return: the core outcome plus the observation after it.
    fn finish(&self, outcome: CoreStep) -> Step<GemstoneObservation> {
        Step {
            observation: self.build_observation(),
            reward: outcome.reward,
            terminated: outcome.terminated,
            truncated: outcome.truncated,
            info: outcome.info,
        }
    }
}

impl GemstoneRlEnv for OptimizerEnv {
    type Observation = GemstoneObservation;
    type Action = ContinuousTierAction;

    fn reset(&mut self, _seed: u64) -> Self::Observation {
        self.core.reset();
        self.build_observation()
    }

    fn step(&mut self, action: &Self::Action) -> Step<Self::Observation> {
        let outcome = self.core.step(action);
        self.finish(outcome)
    }

    fn step_scaled(&mut self, action: &Self::Action, scales: &[f64]) -> Step<Self::Observation> {
        let outcome = self.core.step_scaled(action, scales);
        self.finish(outcome)
    }
}

#[cfg(test)]
#[path = "optimizer_env_tests.rs"]
mod tests;
