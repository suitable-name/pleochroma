//! Training run telemetry and its JSON persistence, written by the CLI and the GUI worker and
//! read back by the GUI for analysis.

use serde::{Deserialize, Serialize};
use std::io::{BufWriter, Write};

#[path = "stats_matched.rs"]
pub mod matched;
#[path = "stats_observations.rs"]
pub mod observations;
#[path = "stats_time.rs"]
mod time;
#[cfg(test)]
pub use time::rfc3339_from_unix;
pub use time::rfc3339_utc_now;

/// Package compatibility version. The nested observations have their own semantic revision.
pub const STATS_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Wall-clock scheduling and host inference measurements for one streamed rollout.
/// Device work can complete during readback, so these are not GPU utilization figures.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RolloutSchedulingDiagnostics {
    /// Number of batched inference calls.
    pub forward_batches: usize,
    /// Sum of real observation rows across inference calls.
    pub real_rows: usize,
    /// Sum of device row counts, including dummy rows, across inference calls.
    pub padded_rows: usize,
    /// Sum of padded tier widths across calls, not a count of tier tokens.
    pub padded_tiers: usize,
    /// Host milliseconds spent validating inference inputs.
    pub validation_ms: f64,
    /// Host milliseconds spent obtaining the inference model view.
    pub inference_view_ms: f64,
    /// Host milliseconds spent packing inference inputs.
    pub packing_ms: f64,
    /// Host milliseconds spent submitting forward operations.
    pub forward_submit_ms: f64,
    /// Host milliseconds spent reading the forward outputs, including any device wait.
    pub readback_ms: f64,
    /// Host milliseconds spent unpacking the forward outputs.
    pub unpacking_ms: f64,
    /// Tail starts when slots with quota remaining fall to the CPU pool width.
    pub tail_slot_threshold: usize,
    /// Slots with quota remaining when the tail began.
    pub tail_start_slots: usize,
    /// Steps still required when the tail began.
    pub tail_start_steps_remaining: usize,
    /// Steps completed after the tail began.
    pub tail_completed_steps: usize,
    /// Wall time from that point through draining all work, including respawns.
    pub tail_secs: f64,
    /// Coordinator-observed time and completions by prior count of slots with
    /// quota remaining (including queued work); zero includes final respawn/drain.
    pub tail_by_remaining_slots: Vec<RolloutTailBucket>,
}

/// Coordinator-observed tail time and completions at one remaining-slot count.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RolloutTailBucket {
    /// Slots whose rollout quota had not yet been completed.
    pub slots_with_steps_remaining: usize,
    /// Wall seconds observed at this count.
    pub wall_secs: f64,
    /// Steps completed while this count was last observed.
    pub completed_steps: usize,
}

/// One fixed-cohort validation or test evaluation saved alongside run telemetry.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvaluationSnapshot {
    pub iteration: usize,
    pub kind: String,
    pub fidelity: String,
    #[serde(default)]
    pub evaluation_revision: u32,
    #[serde(default)]
    pub observation: Option<observations::EvaluationIdentity>,
    /// Matched train and validation family comparison, with coverage and any reason the
    /// signed gap is unavailable. Historical files may omit the diagnostic.
    #[serde(default)]
    pub matched_diagnostic: Option<matched::MatchedDiagnostic>,
    #[serde(default)]
    pub mean_counts: Option<crate::runner::EvaluationMeanCounts>,
    /// Mean certified Full score under the default deployment rollout for a complete cohort.
    #[serde(default)]
    pub mean_deployed_score: Option<f32>,
    #[serde(default)]
    pub distinct_entries: usize,
    #[serde(default)]
    pub distinct_families: usize,
    #[serde(default)]
    pub noise_drop: Option<f32>,
    #[serde(default)]
    pub noise_cached: bool,
    pub cases: Vec<crate::runner::EvalCase>,
}

/// Atomically writes per-design outcomes collected so far.
pub fn save_evaluations(
    path: &std::path::Path,
    evaluations: &[EvaluationSnapshot],
) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut writer = BufWriter::new(temp.as_file_mut());
        serde_json::to_writer_pretty(&mut writer, evaluations)?;
        writer.flush()?;
    }
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Collection diagnostics for one rollout, separate from the rejection buckets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingDiagnostics {
    /// Steps rejected by meet or constraint preservation; a subset of `rej_unsafe`.
    pub preservation_rejected: usize,
    /// Reported proposals that projected to the exact current design and reused its evaluation.
    pub unchanged_proposals: usize,
    /// Fresh informative states admitted to the imitation replay aggregate.
    pub labels_added: usize,
    /// Requested teacher labels reused from the exact episode-local state cache.
    pub labels_reused: usize,
    /// Committed states scheduled for teacher supervision, including exact cache hits.
    #[serde(default)]
    pub labels_eligible: usize,
    /// Scheduled states for which a fresh teacher query actually ran.
    #[serde(default)]
    pub label_attempts: usize,
    /// Fresh teacher responses carrying finite supervised targets.
    #[serde(default)]
    pub fresh_labels_usable: usize,
    /// Requested scales reached by the step search, including invalid or unchanged proposals.
    #[serde(default)]
    pub candidate_scales_attempted: usize,
    /// Scored candidates outside the serial decision prefix.
    #[serde(default)]
    pub speculative_evaluations: usize,
    /// Completeness of the recorded work, absent in historical telemetry.
    #[serde(default)]
    pub evaluation_counts_exact: Option<bool>,
    /// Imitation episodes restarted at the consecutive rejection limit before their normal end.
    pub stalled_episodes: usize,
    /// Distinct loaded training entries that supplied a completed environment step.
    #[serde(default)]
    pub stepped_entries: usize,
    /// Connected source/geometry families represented among the stepped entries.
    #[serde(default)]
    pub stepped_families: usize,
    /// Distinct entries with a fresh informative label retained at replay insertion.
    #[serde(default)]
    pub fresh_label_entries: usize,
}

/// Provenance of a run's weights for its current holdout population.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldoutLineage {
    /// Initialized here, with every training family isolated.
    Isolated,
    /// Earlier exposure cannot be established from the available artifacts.
    #[default]
    Unverified,
    /// Historical evidence identifies weights trained on a held-out family.
    Exposed,
    /// The explicit shared smoke fixture.
    SharedSmokeFixture,
}

impl HoldoutLineage {
    pub(crate) fn new(split: &crate::dataset::DatasetSplit) -> Self {
        if split.is_shared_smoke_fixture() {
            Self::SharedSmokeFixture
        } else {
            Self::Isolated
        }
    }

    /// Reason this run cannot establish a clean holdout result.
    #[must_use]
    pub const fn exclusion_reason(self) -> Option<&'static str> {
        match self {
            Self::Isolated => None,
            Self::Unverified => {
                Some("Earlier exposure of these weights to held-out families is unverified.")
            }
            Self::Exposed => Some("Earlier training exposed these weights to a held-out family."),
            Self::SharedSmokeFixture => {
                Some("The smoke fixture shares its training and evaluation design.")
            }
        }
    }
}

/// Metadata of weights imported into a fresh optimizer and sampling state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeightSource {
    /// Iteration label recorded in the source checkpoint.
    pub iteration: u64,
    /// Seed recorded in the source checkpoint.
    pub seed: u64,
    /// Tier-slot layout recorded in the source checkpoint.
    pub max_tiers: usize,
    /// Teacher probe size recorded in the source checkpoint.
    pub probe_scale_deg: Option<f64>,
}

/// A single recorded metrics point across training iterations.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IterationMetricPoint {
    /// Update availability was explicitly measured by the current producer.
    #[serde(default)]
    pub imitation_loss_availability: Option<observations::LossAvailability>,
    #[serde(default)]
    pub update_counts: Option<observations::UpdateCounts>,
    #[serde(default)]
    pub update_generation: Option<u64>,
    /// Complete elapsed timing. Old partial measurements retain their original scalar fields.
    #[serde(default)]
    pub timing: Option<observations::IterationTiming>,
    /// Model and cohort underlying the validation fields.
    #[serde(default)]
    pub validation_identity: Option<observations::EvaluationIdentity>,
    /// Iteration sequence number.
    pub iteration: usize,
    /// Collection diagnostics for this rollout (zero in older files).
    #[serde(default)]
    pub diagnostics: TrainingDiagnostics,
    /// Current replay occupancy; absent in telemetry recorded before these fields existed.
    #[serde(default)]
    pub replay_rows: Option<usize>,
    /// Conservatively accounted retained replay host bytes.
    #[serde(default)]
    pub replay_bytes: Option<usize>,
    /// Configured retained replay host byte budget.
    #[serde(default)]
    pub replay_budget_bytes: Option<usize>,
    /// Completed episode counter.
    pub episode: usize,
    /// Cumulative transition steps collected.
    pub total_steps: usize,
    /// Rollout throughput in environment steps per second.
    pub steps_per_sec: f32,
    /// Rolling mean reward per step.
    #[serde(alias = "mean_return")]
    pub mean_step_reward: f32,
    /// Lowest final episode score so far (lower is better); `None` before the first episode
    /// finished. Files written before this field was optional hold `0.0` for "none" and read
    /// back as `Some(0.0)`.
    #[serde(default)]
    pub best_score: Option<f32>,
    /// Actor policy loss.
    pub policy_loss: f32,
    /// Critic value loss.
    pub value_loss: f32,
    /// Action entropy.
    pub entropy: f32,
    /// PPO clipping fraction.
    pub clip_fraction: f32,
    /// Approximate KL divergence of the update.
    #[serde(default)]
    pub approx_kl: f32,
    /// Whether the geometry solved as a valid closed solid manifold.
    pub solid_closed: bool,
    /// Tilt brilliance percentage (0-100).
    pub brilliance: f32,
    /// Windowing light leakage percentage (0-100).
    pub windowing: f32,
    /// Extinction darkness percentage (0-100).
    pub extinction: f32,
    /// Volumetric yield percentage (0-100).
    pub yield_pct: f32,
    /// Latest diagnostic rollout score (deterministic policy, lower is better).
    #[serde(default)]
    pub val_score: Option<f32>,
    /// Full endpoint score used for checkpoint selection, absent in legacy history.
    #[serde(default)]
    pub val_deployed_score: Option<f32>,
    /// Latest validation brilliance; `None` until the first validation pass.
    #[serde(default)]
    pub val_brilliance: Option<f32>,
    /// Latest validation windowing; `None` until the first validation pass.
    #[serde(default)]
    pub val_windowing: Option<f32>,
    /// Mean raw reward per step of THIS iteration's rollout (not the smoothed
    /// `mean_step_reward`); higher is better. 0 in files that predate the field.
    #[serde(default)]
    pub mean_step_reward_raw: f32,
    /// Factor the rewards were multiplied by before GAE (`1 / std` of the discounted return);
    /// it keeps the critic's targets O(1). 0 in files that predate the field.
    #[serde(default)]
    pub reward_scale: f32,
    /// Critic quality `1 - Var(return - value) / Var(return)` of this rollout: 1 is perfect, 0
    /// is no better than the mean, higher is better; `None` when undefined.
    #[serde(default)]
    pub explained_variance: Option<f32>,
    /// Global gradient L2 norm before clipping, mean over the iteration's updates.
    #[serde(default)]
    pub grad_norm: f32,
    /// Mean of the three block `log_std` values (crown, pavilion, girdle) in pre-squash units;
    /// falling means the policy narrows, pinned at its lower bound means collapse.
    #[serde(default)]
    pub mean_log_std: f32,
    /// Whether the KL stop ended this iteration's epochs early.
    #[serde(default)]
    pub early_stopped: bool,
    /// Fraction of this rollout's steps that changed the design (0-1, higher is better).
    #[serde(default)]
    pub accepted_frac: f32,
    /// Episodes that finished during this rollout.
    #[serde(default)]
    pub episodes_finished: usize,
    /// Fraction of the finished episodes whose final score beat their base score (0-1, higher
    /// is better); 0 when none finished.
    #[serde(default)]
    pub episodes_improved_frac: f32,
    /// Rolling mean score drop (base minus final, points, higher is better) over the most
    /// recent finished episodes; `None` before the first episode finished.
    #[serde(default)]
    pub mean_improvement: Option<f32>,
    /// Steps rejected as unsafe (angle outside its window, no usable mast, non-finite or
    /// wrongly sized action) in this rollout.
    #[serde(default)]
    pub rej_unsafe: usize,
    /// Steps rejected because the candidate or its relations did not solve in this rollout.
    #[serde(default)]
    pub rej_unsolvable: usize,
    /// Steps rejected because the candidate was not a closed solid or scored non-finite.
    #[serde(default)]
    pub rej_not_closed: usize,
    /// Steps rejected by the girdle gate in this rollout.
    #[serde(default)]
    pub rej_girdle: usize,
    /// Steps rejected by the manufacturability gate in this rollout.
    #[serde(default)]
    pub rej_manufacturability: usize,
    /// Steps whose valid candidate did not beat the current score in this rollout.
    #[serde(default)]
    pub rej_not_improved: usize,
    /// Latest validation score drop of the model (deterministic direction plus line search; base
    /// minus final, points, higher is better); `None` until the first validation pass.
    #[serde(default)]
    pub val_improvement: Option<f32>,
    /// Latest validation score drop of one sampled episode per design, using the same stones
    /// and targets as `val_improvement`. This measures validation alone. The generalization gap
    /// comes from a separate matched diagnostic. `None` when no sampled score is available.
    #[serde(default)]
    pub val_improvement_sampled: Option<f32>,
    /// Designs the latest validation pass evaluated (0 until the first pass).
    #[serde(default)]
    pub val_designs: usize,
    /// Mean total imitation loss of this iteration's update (0 in PPO runs and in files that
    /// predate the field).
    #[serde(default)]
    pub imitation_loss: f32,
    /// Loss definition used by this update; absent in historical files and PPO runs.
    #[serde(default)]
    pub imitation_objective_revision: Option<String>,
    /// Mean squared error of the predicted component sensitivities over the labelled entries
    /// of this iteration's update, lower is better (0 in PPO runs and in older files).
    #[serde(default)]
    pub sens_mse: f32,
    /// Mean cosine between the squashed policy and verified teacher actions over this
    /// iteration's update (-1 to 1, higher is better); `None` when no
    /// imitation update ran.
    #[serde(default)]
    pub train_cosine: Option<f32>,
    /// Mean Huber loss on verified squashed actions (0 in PPO runs and older files).
    #[serde(default)]
    pub action_loss: f32,
    /// Selected unique samples with positive action supervision. Older files read as zero.
    #[serde(default)]
    pub action_samples: usize,
    /// Selected unique samples carrying an observed rejected action.
    #[serde(default)]
    pub rejected_action_samples: usize,
    /// Mean Huber loss of the predicted oracle gain in this iteration's update (0 in PPO runs
    /// and in older files).
    #[serde(default)]
    pub gain_loss: f32,
    /// Mean total loss the all-zero prediction would report on the same labels (0 in PPO runs
    /// and in older files): the floor the loss cannot beat without learning. A run whose loss
    /// sits at this baseline has collapsed to the zero prediction.
    #[serde(default)]
    pub zero_loss: f32,
    /// Zero-prediction baseline of the optimized per-sample sensitivity Huber.
    #[serde(default)]
    pub zero_sens: f32,
    /// Zero-prediction baseline of the balanced action Huber (the cost of abstaining).
    #[serde(default)]
    pub zero_action: f32,
    /// Zero-prediction baseline of the gain Huber.
    #[serde(default)]
    pub zero_gain: f32,
    /// Mini-batches of this iteration's update skipped for a non-finite loss or gradient (no
    /// optimizer step was taken for them). 0 in PPO runs and in older files.
    #[serde(default)]
    pub skipped_minibatches: usize,
    /// Labelled states in the aggregate the update trained on (0 in PPO runs and in older
    /// files).
    #[serde(default)]
    pub labelled_samples: usize,
    /// Finite training labels selected for the seven components in stable environment order.
    #[serde(default)]
    pub component_support: [usize; pleochroma_ai::env::N_COMPONENTS],
    /// Samples labelled by the finite-difference teacher in this iteration's rollout.
    #[serde(default)]
    pub labels_this_round: usize,
    /// Mean score drop of the oracle step over this iteration's labels (points, higher is
    /// better); `None` when the rollout produced no oracle figure.
    #[serde(default)]
    pub oracle_gain_mean: Option<f32>,
    /// Latest validation score drop of the finite-difference oracle (the same direction rule on
    /// the measured slopes plus line search; a reference direction, not a guaranteed upper bound),
    /// same stones and targets as `val_improvement`; `None` until the first validation pass.
    /// Compare it with `val_improvement`: the ratio `model / oracle` is the figure to watch.
    #[serde(default)]
    pub val_improvement_oracle: Option<f32>,
    /// Logical scored candidates per step of the latest validation's model pass (zero to
    /// the number of line-search scales); `None` until the first validation pass.
    /// Known identities and refused projections need no scorer call.
    #[serde(default)]
    pub val_evaluations_per_step: Option<f32>,
    /// Wall seconds this iteration spent collecting the rollout (labels included).
    #[serde(default)]
    pub rollout_secs: f32,
    /// Wall seconds this iteration spent measuring labels (the probe phase of the rollout).
    #[serde(default)]
    pub label_secs: f32,
    /// Wall seconds this iteration spent updating the network.
    #[serde(default)]
    pub update_secs: f32,
    /// Cumulative host milliseconds spent packing training batches.
    #[serde(default)]
    pub packing_ms: f32,
    /// Cumulative host milliseconds in training update bodies.
    #[serde(default)]
    pub training_host_ms: f32,
    /// Host milliseconds spent exporting weights to the inference twin.
    #[serde(default)]
    pub weight_export_ms: f32,
    /// Host milliseconds in batched rollout forwards (not device utilization).
    #[serde(default)]
    pub rollout_forward_ms: f32,
    #[serde(default)]
    pub rollout_scheduling: RolloutSchedulingDiagnostics,
    /// Wall seconds the main thread waited for the update thread (0 in files that predate the
    /// field; see [`Self::main_thread_secs`]).
    #[serde(default)]
    pub update_wait_secs: f32,
    /// The iteration whose rollout the update of this point trained on (the previous one in
    /// imitation runs); `None` when no update was installed during this iteration (the first
    /// one of a run) and in files that predate the field.
    #[serde(default)]
    pub update_of_iteration: Option<usize>,
    /// Candidate evaluations of this iteration: the steps' candidates, the label probes and the
    /// oracle candidates.
    #[serde(default)]
    pub evaluations_this_round: usize,
    /// Parallel environments (workers) of the run (0 in files that predate the field).
    #[serde(default)]
    pub workers: usize,
    /// Active rollout slots, capped by rollout size (0 in files that predate this field).
    #[serde(default)]
    pub effective_slots: usize,
    /// Persistent CPU pool width (1 when pool initialization falls back to serial).
    #[serde(default)]
    pub cpu_pool_threads: usize,
}

/// Oracle drops at or below this many points are treated as "nothing to gain": a ratio against
/// them would only amplify the quantisation of the score (about 0.16 points per ray).
const MIN_ORACLE_DROP: f32 = 1e-3;

#[path = "stats_point.rs"]
mod point;

/// The model's share of the oracle's score drop (`model / oracle`; 1 means the model matches the
/// finite-difference oracle).
///
/// `None` when the oracle drop is missing, not finite or too small for a ratio to mean anything.
#[must_use]
pub fn drop_ratio(model: f32, oracle: Option<f32>) -> Option<f32> {
    oracle
        .filter(|oracle_drop| oracle_drop.is_finite() && *oracle_drop > MIN_ORACLE_DROP)
        .map(|oracle_drop| model / oracle_drop)
}

/// The three validation drops as one phrase.
///
/// For example `drop model 4.20 / oracle 6.10 / sampled 1.30 (model/oracle 0.69)`; a missing
/// figure reads `-` and the ratio is left out when it is undefined (see [`drop_ratio`]).
#[must_use]
pub fn describe_drops(model: f32, oracle: Option<f32>, sampled: Option<f32>) -> String {
    let cell = |value: Option<f32>| value.map_or_else(|| "-".to_owned(), |d| format!("{d:.2}"));
    let ratio = drop_ratio(model, oracle)
        .map_or_else(String::new, |ratio| format!(" (model/oracle {ratio:.2})"));
    format!(
        "drop model {model:.2} / oracle {} / sampled {}{ratio}",
        cell(oracle),
        cell(sampled)
    )
}

/// Serialized training run telemetry record.
///
/// Exported by the CLI trainer on a remote headless machine or by the GUI worker, and loaded
/// into the Slint GUI for visual analysis. Scores are composite loss points. Lower is better.
/// The configured objective can include measurable yield and a shape penalty. The scale depends
/// on the active terms and can exceed 100 points.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrainingRunStats {
    /// Explicit observations added by current producers. Historical files leave this absent.
    #[serde(default)]
    pub telemetry: Option<observations::RunTelemetry>,
    /// Schema format version (the writer's crate version).
    pub version: String,
    /// RFC 3339 UTC timestamp of the export.
    pub timestamp_rfc3339: String,
    /// Training mode: "Optimizer" or "Retarget".
    pub mode: String,
    /// Model tier architecture: "S", "M", "L", "XL", "XXL".
    pub model_tier: String,
    /// Execution backend device label.
    pub device: String,
    /// The emitting build and active backend at export time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) build_provenance: Option<crate::provenance::BuildProvenance>,
    /// Human-readable title of the active gemstone design.
    pub active_design_title: String,
    /// Filename of the active gemstone design.
    pub active_design_filename: String,
    /// Target material name, or "Universal Spectrum".
    pub target_material: String,
    /// Total completed iterations.
    pub total_iterations: usize,
    /// Total completed episodes.
    pub total_episodes: usize,
    /// Total transition steps taken.
    pub total_steps: usize,
    /// Lowest final episode score on the train split; `None` before the first episode finished.
    /// (Older files hold `0.0` for "none" and read back as `Some(0.0)`.)
    #[serde(default)]
    pub best_score: Option<f32>,
    /// Largest score drop (base minus final, points, higher is better) any finished training
    /// episode achieved; `None` before the first episode finished. Unlike `best_score` it does
    /// not depend on which design happened to have the lowest base score.
    #[serde(default)]
    pub best_improvement: Option<f32>,
    /// Final rolling mean reward per step (the field keeps its historical name).
    pub final_return: f32,
    /// Starting baseline brilliance.
    pub baseline_brilliance: f32,
    /// Starting baseline windowing.
    pub baseline_windowing: f32,
    /// Starting baseline extinction.
    pub baseline_extinction: f32,
    /// Starting baseline volumetric yield.
    pub baseline_yield_pct: f32,
    /// Final achieved brilliance.
    pub final_brilliance: f32,
    /// Final achieved windowing.
    pub final_windowing: f32,
    /// Final achieved extinction.
    pub final_extinction: f32,
    /// Final achieved volumetric yield.
    pub final_yield_pct: f32,
    /// Latest diagnostic rollout score on the unseen validation split; absent without a successful case.
    /// (Older files hold `0.0` for "none" and read back as `Some(0.0)`.)
    #[serde(default)]
    pub val_score: Option<f32>,
    /// Full endpoint score used for checkpoint selection, absent for incomplete cohorts.
    #[serde(default)]
    pub val_deployed_score: Option<f32>,
    /// Mean signed train-minus-validation score drop in points across independent family pairs
    /// evaluated with the same frozen weights and sampled rollout conditions. `None` when the
    /// current run lacks an eligible matched comparison. See `telemetry.generalization` for
    /// coverage, uncertainty and reasons a gap is unavailable.
    ///
    /// Older exports compared rolling training episodes with sampled validation episodes.
    /// Exports from before the sampled pass used deterministic validation. Some older files
    /// also stored missing gaps as `0.0`, which still deserializes as `Some(0.0)`.
    #[serde(default)]
    pub generalization_gap: Option<f32>,
    /// Count of designs in the training split.
    pub train_designs_count: usize,
    /// Count of designs in the validation split.
    pub val_designs_count: usize,
    /// Count of designs in the test split.
    pub test_designs_count: usize,
    /// Salt of the split hash, so the split can be reproduced.
    #[serde(default)]
    pub split_seed: u64,
    /// Whether the weights support a clean holdout claim for this corpus.
    #[serde(default)]
    pub holdout_lineage: HoldoutLineage,
    /// Canonical field identities of the effective split and connected families.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus_identity: Option<std::collections::BTreeMap<String, String>>,
    /// Origin metadata for a weight-only import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_source: Option<WeightSource>,
    /// Earlier evaluation counts may have saturated at the former per-step limit.
    #[serde(default = "unknown_historical_counts")]
    pub legacy_evaluation_counts: bool,
    /// Training algorithm of the run, `"imitation"` or `"ppo"` (empty in files that predate the
    /// field, which were all PPO runs).
    #[serde(default)]
    pub algo: String,
    /// Label period of the run: every N-th rollout sample was labelled by the finite-difference
    /// teacher; 0 = no labels (0 in files that predate the field).
    #[serde(default)]
    pub label_every: usize,
    /// How the objective weights of the episodes were drawn, `"balanced"`, `"presets"` or
    /// `"mixed"` (empty in files that predate the field).
    #[serde(default)]
    pub objectives: String,
    /// Training scoring fidelity (`fast` or `full`).
    #[serde(default)]
    pub train_fidelity: String,
    /// Share of Fast training episodes that actually teach the Full tilt objective.
    #[serde(default)]
    pub full_fidelity_frac: f32,
    /// Endpoint fidelity used for held-out validation.
    #[serde(default)]
    pub validation_fidelity: String,
    /// Episode-seeded shape target policy used by trainer environments.
    #[serde(default)]
    pub shape_target_sampling: String,
    /// Episode-seeded lighting policy used by trainer environments.
    #[serde(default)]
    pub lighting_sampling: String,
    /// Whether fixed held-out objectives were swept across all named presets.
    #[serde(default)]
    pub objective_sweep: bool,
    /// Optional candidate budget used by the classical comparison.
    #[serde(default)]
    pub classical_budget: Option<usize>,
    /// Standard deviation of the exploration noise added to the policy mean in imitation
    /// rollouts, pre-squash units (0.0 in files that predate the field and in PPO runs).
    #[serde(default)]
    pub explore_std: f32,
    /// Consecutive rejected-step limit for imitation episode restarts; 0 disables it and is
    /// always exported for PPO runs. Older files also read as 0.
    #[serde(default)]
    pub max_rejected_steps: usize,
    /// Step limit in effect, degrees per step and tier (0 in files that predate the field).
    #[serde(default)]
    pub max_step_deg: f64,
    /// Recent per-iteration mean step rewards.
    pub recent_rewards: Vec<f32>,
    /// Sequential time series of iteration metric points.
    pub metrics_history: Vec<IterationMetricPoint>,
    /// Chronological log events (timestamp, level, message).
    pub event_logs: Vec<(String, String, String)>,
}

#[path = "stats_io.rs"]
mod io;
#[cfg(test)]
use io::major;

const fn unknown_historical_counts() -> bool {
    true
}

#[cfg(test)]
#[path = "stats_tests.rs"]
mod tests;
