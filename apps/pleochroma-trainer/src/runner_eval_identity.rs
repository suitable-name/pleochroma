//! Identity and ordered results of model-independent reference passes.

use pleochroma_ai::model::TrainingMode;
use pleochroma_cut_core::optimize::ObjectiveFidelity;

use super::{Algorithm, EvalCase, EvalFidelity, EvalReport, ObjectiveSampling, RunConfig};

/// What the cached oracle drop depends on: the validation designs, the seed that draws their
/// targets and weights, and every setting of the run that shapes the oracle episode. The oracle
/// does not depend on the model, so while the key is unchanged the drop is too.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in super::super) struct OracleKey {
    entries: Vec<usize>,
    seed: u64,
    max_step_deg: f64,
    mode: TrainingMode,
    universal_spectrum: bool,
    fixed_target: String,
    line_search: Vec<f64>,
    label_h_deg: Option<f64>,
    objectives: ObjectiveSampling,
    same_material_frac: f32,
    #[serde(with = "super::super::recovery::fidelity")]
    train_fidelity: ObjectiveFidelity,
    validation_fidelity: EvalFidelity,
    objective_sweep: bool,
    #[serde(default = "cpu_environment_math")]
    environment_math: String,
    #[serde(default)]
    evaluation_revision: u32,
    #[serde(default)]
    environment_contract: u32,
    #[serde(default)]
    noise_std: Option<f32>,
}

fn cpu_environment_math() -> String {
    "cpu-env-v1".to_owned()
}

impl OracleKey {
    /// The key of an oracle pass over `entries` with `seed`, under the step limit `max_step_deg`
    /// that is in effect.
    pub(in super::super) fn new(
        cfg: &RunConfig,
        entries: &[usize],
        seed: u64,
        max_step_deg: f64,
    ) -> Self {
        Self {
            entries: entries.to_vec(),
            seed,
            max_step_deg,
            mode: cfg.mode,
            universal_spectrum: cfg.universal_spectrum,
            fixed_target: cfg.fixed_target.clone(),
            line_search: cfg.line_search.clone(),
            label_h_deg: cfg.label_h_deg,
            objectives: cfg.objectives,
            same_material_frac: cfg.same_material_frac,
            train_fidelity: cfg.train_fidelity,
            validation_fidelity: cfg.validation_fidelity,
            objective_sweep: cfg.objective_sweep,
            environment_math: crate::runner::CPU_ENVIRONMENT_MATH.to_owned(),
            evaluation_revision: EvalReport::REVISION,
            environment_contract: pleochroma_ai::env::ENVIRONMENT_CONTRACT_REVISION,
            noise_std: (cfg.algo == Algorithm::Imitation).then_some(cfg.explore_std),
        }
    }

    pub(in super::super) fn with_environment(mut self, accelerated: bool) -> Self {
        if accelerated {
            pleochroma_ai::env::CUDA_ENVIRONMENT_MATH.clone_into(&mut self.environment_math);
        }
        self
    }
}

/// The oracle's mean score drop on the validation designs, kept for as long as its [`OracleKey`]
/// matches.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(in super::super) struct OracleCache {
    pub(in super::super) key: OracleKey,
    pub(in super::super) drop: Option<f32>,
    #[serde(default)]
    pub(in super::super) noise_drop: Option<f32>,
    #[serde(default)]
    pub(in super::super) cases: Vec<EvalCase>,
}
