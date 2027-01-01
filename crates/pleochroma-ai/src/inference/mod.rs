//! Inference pipelines for running trained optimizer and retarget networks.
//!
//! Both models wrap a [`GemstoneSetAttentionNetwork`](crate::model::GemstoneSetAttentionNetwork)
//! (the network the trainer produces and a [`Checkpoint`](crate::model::Checkpoint) carries),
//! run it greedily in the matching environment and report a result in the shape the rest of the
//! workspace already consumes:
//!
//! - [`RlOptimizerModel::optimize`] returns cut-core's `OptimizeResult`.
//! - [`RlRetargetModel::retarget_certified`] returns [`CertifiedRetargetResult`] with exact angles,
//!   masts, materialized design and preservation facts. The compact proposal also carries solved
//!   vectors.
//!
//! # How a run goes
//!
//! Each step the network predicts, per tier, how much each objective component changes per
//! degree. The policy mean combines those sensitivities using the objective's coefficients and
//! adds a learned residual action on mobile tiers (so one model can condition on every weighting).
//! The deterministic action
//! `tanh(mean) * max_step_deg` is projected onto the feasible angles. The environment then tries
//! the action along a line search ([`InferenceConfig::line_search`], by default the full action,
//! then half and a quarter of it) and keeps the first candidate that improves the stone, so the
//! model supplies a direction and the environment finds the length. A run ends after
//! [`InferenceConfig::steps`] steps, when the environment ends the episode, or after
//! [`InferenceConfig::stall_steps`] consecutive steps without an accepted candidate. The result
//! reports the candidate evaluations the rollout spent.
//!
//! # What is supported
//!
//! Models are task-specific; each wrapper accepts only its matching checkpoint mode.
//! Objectives support finite nonnegative weighting of windowing, extinction, tilt
//! brilliance, measurable yield, either tone goal and an optional shape penalty.
//!
//! Every fallible step returns an [`InferenceError`]; nothing panics on a bad network file or
//! an unsolvable design, and nothing falls back to a made-up answer. Settings live in
//! [`InferenceConfig`]. Runs are deterministic: the same network, design and settings give
//! identical results.

mod config;
mod error;
pub mod optimizer_model;
mod policy;
mod report;
pub mod retarget_model;

pub use config::{
    DEFAULT_OPTIMIZER_STEP_DEG, DEFAULT_RETARGET_STEP_DEG, DEFAULT_STALL_STEPS, DEFAULT_STEPS,
    InferenceConfig,
};
pub use error::InferenceError;
pub use optimizer_model::RlOptimizerModel;
pub use policy::PolicyWork;
pub use report::{ScoreReadout, score_design_at_fidelity};
pub use retarget_model::{CertifiedRetargetResult, RlRetargetModel, RlRetargetProposal};

/// Record the latest deterministic policy step and check its consecutive-rejection limit.
/// A zero limit disables early stopping.
pub const fn policy_stalled(consecutive: &mut usize, rejected: bool, limit: usize) -> bool {
    *consecutive = if rejected {
        consecutive.saturating_add(1)
    } else {
        0
    };
    limit > 0 && *consecutive >= limit
}
