//! Reinforcement learning environments and Markov Decision Processes for gemstone design.
//!
//! Both environments are deterministic and greedy (see [`traits`]), take a per-tier action
//! ([`ContinuousTierAction`]) and describe the stone with the observation layout of
//! [`observation`], versioned by [`OBS_LAYOUT_VERSION`]. A step may try its action at several
//! scales and keep the first improving one ([`GemstoneRlEnv::step_scaled`]). [`teacher`]
//! holds measured per-tier component sensitivities and a separate verified behavior target.
//! Both environments expose `probe_tier` and `teacher_label_from_probes` so a trainer can
//! schedule probes independently, then select the best measured coordinate or gradient
//! candidate with bounded rescue. [`assemble_label`] and [`OracleOutcome`] are
//! slope-only helpers; they do not produce the behavior target.
//!
//! # Ordered scale search
//!
//! Use [`GemstoneRlEnv::step_scaled`] for policy steps and
//! [`OptimizerEnv::oracle_outcome`] or [`RetargetEnv::oracle_outcome`] for
//! slope-only oracle searches. Staged policy search uses
//! [`OptimizerEnv::prepare_step_scaled`] and [`OptimizerEnv::advance_step`]
//! (also available on [`RetargetEnv`]). Each advances through usable scales
//! in the supplied order and stops at the first accepted scale.
//!
//! The policy and slope-only `*_with` and `*_adaptive` search methods
//! are deprecated in 0.13. Drop the parallel flag or capacity callback when
//! migrating. The compatibility methods ignore these arguments throughout
//! the 0.13 series and are scheduled for removal in 0.14. Adaptive teacher
//! labeling and probe scheduling still support independent parallel work.

pub mod action;
mod common;
mod continuations;
pub mod design_features;
pub mod error;
mod evaluation;
mod features;
mod runtime;
pub use runtime::{CUDA_ENVIRONMENT_MATH, EnvExecution, ExecutionSnapshot};
pub mod material_features;
mod moves;
pub mod observation;
mod observe;
pub mod optimizer_env;
mod projection_benchmark;
pub mod recovery;
pub mod retarget_env;
pub mod reward;
mod stepping;
pub mod teacher;
#[cfg(test)]
mod test_fixtures;
pub mod traits;

pub use action::ContinuousTierAction;
pub use common::design_source_material;
pub(crate) use common::preform_volume;
pub use error::{EnvError, EvaluationCountOverflow, StagedWorkError};
pub(crate) use evaluation::evaluate_design;

/// Revision of policy coordinates, episode transitions and rewards, independently
/// of the scorer's CPU or accelerated arithmetic revision.
pub const ENVIRONMENT_CONTRACT_REVISION: u32 = 2;
pub use moves::{
    MAX_SAFE_CANDIDATE_ANGLE_DEG, MIN_SAFE_CANDIDATE_ANGLE_DEG,
    legacy_default_environment_compatible,
};
pub use observation::{
    CROWN_MAX_ANGLE_DEG, CROWN_MIN_ANGLE_DEG, GLOBAL_DIM, GemstoneObservation, GlobalFeature,
    IMMOBILE_INDEX, MOBILITY_INDEX, OBS_LAYOUT_VERSION, ObservationError,
    PAVILION_CRITICAL_MARGIN_DEG, PAVILION_MAX_ANGLE_DEG, TASK_KIND_INDEX, TIER_DIM, TierFeature,
    WEIGHT_FRACTION_INDEX, angle_envelope, flat_len, is_observable_displacement,
    objective_coefficients, split_flat, weight_fractions,
};
pub use optimizer_env::{OptimizerEnv, OptimizerEnvConfig};
pub use projection_benchmark::{
    ProjectionActionReport, ProjectionAttemptReport, ProjectionComparison, ProjectionProbeConfig,
    ProjectionProbeError, ProjectionProbeEvent, ProjectionProbeReport, projection_probe_actions,
    run_projection_probe, run_projection_probe_with_events, try_run_projection_probe_with_events,
};
pub use retarget_env::{RetargetEnv, RetargetEnvConfig};
pub use reward::{RewardConfig, RewardEvaluator, StepFlags};
pub use stepping::{StepWork, policy_scale_attempt_limit};
pub use teacher::{
    COMPONENT_BRILLIANCE_LOSS, COMPONENT_DEEPER_TONE_LOSS, COMPONENT_EXTINCTION,
    COMPONENT_LIGHTER_TONE_LOSS, COMPONENT_SHAPE_DISTANCE, COMPONENT_WINDOWING,
    COMPONENT_YIELD_LOSS, CoordinateProbe, DEFAULT_LINE_SEARCH, MEAN_BOUND, N_COMPONENTS,
    OracleOutcome, SLOPE_EPS, SLOPE_NORM_FLOOR, TEACHER_SEARCH_RECOVERY_REVISION, TeacherLabel,
    TeacherLabelWork, TeacherSearchSnapshot, TierProbe, TierProbeWork, TierSensitivity,
    action_from_direction, assemble_label, direction_from_slopes, score_slopes,
};
pub use traits::{GemstoneRlEnv, Step, StepInfo, StepRejection};

#[cfg(doctest)]
#[doc = concat!(
    "```rust\n",
    include_str!("../../tests/fixtures/legacy_search_consumer.rs"),
    "\n```"
)]
pub struct LegacyScaleSearchCompatibility;
