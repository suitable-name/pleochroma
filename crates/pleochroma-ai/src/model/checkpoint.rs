//! Schema-versioned weight exports for inference and warm starts of new runs.
//!
//! A [`Checkpoint`] wraps the trained [`GemstoneSetAttentionNetwork`] with the metadata needed
//! to detect mismatches at load time: the training mode and model tier, the observation layout
//! it was trained against, and the training progress. This weight-only format omits Adam,
//! replay and episode state. Full training recovery uses
//! [`crate::training::BurnTrainer::save_training_state`] together with the trainer app's
//! runner-state bundle; its model and optimiser records have distinct base names.
//!
//! # Schema
//!
//! Schema 6 has the same network and omits the training probe displacement. It loads with
//! the default probe rule (use the rollout step limit). Earlier schemas are refused with
//! [`WeightError::UnsupportedSchema`] before the network is parsed, because their heads and
//! input embeddings differ from the current network. The network holds per-tier sensitivity and
//! residual action heads plus a gain head. The policy mean is composed from the sensitivities and
//! objective weights.

use super::{
    actor_critic::{GemstoneSetAttentionNetwork, ModelTier},
    checkpoint_export::publish,
    weights::WeightError,
};
use crate::{env::OBS_LAYOUT_VERSION, training::MAX_TIERS_LIMIT};
use serde::{Deserialize, Serialize};
use std::{fmt, fs::File, io, path::Path};

/// Schema version written by [`Checkpoint::save`] and required by [`Checkpoint::load`].
pub const CHECKPOINT_SCHEMA_VERSION: u32 = 7;

/// Read before the rest of the file, so a file of another schema is refused by its version
/// rather than by a missing network field.
#[derive(Deserialize)]
struct SchemaProbe {
    schema_version: u32,
}

/// Which task a model was trained for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrainingMode {
    /// Angle optimisation within one material.
    Optimizer,
    /// Retargeting a design from one material to another.
    Retarget,
}

impl fmt::Display for TrainingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Optimizer => "optimizer",
            Self::Retarget => "retarget",
        })
    }
}

/// A trained network plus the metadata needed to load it safely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Always [`CHECKPOINT_SCHEMA_VERSION`] for files written by this build.
    pub schema_version: u32,
    /// Task the network was trained for.
    pub mode: TrainingMode,
    /// Size tier the network was built from.
    pub tier: ModelTier,
    /// Observation layout version (`OBS_LAYOUT_VERSION`) the network was trained against.
    pub obs_layout_version: u32,
    /// Number of tier slots the batched training pass was padded to.
    pub max_tiers: usize,
    /// Completed trainer iterations when the checkpoint was written (rollout/training rounds for
    /// either PPO or imitation; this is not an Adam-step count).
    pub iteration: u64,
    /// Seed of the training run.
    pub seed: u64,
    /// Probe displacement observed during training, in degrees. Without recorded metadata,
    /// inference uses the rollout step limit unless the caller supplies a probe displacement.
    #[serde(default)]
    pub probe_scale_deg: Option<f64>,
    /// The trained network.
    pub network: GemstoneSetAttentionNetwork,
}

impl Checkpoint {
    /// Assemble a checkpoint at the current schema version.
    #[must_use]
    pub const fn new(
        mode: TrainingMode,
        tier: ModelTier,
        obs_layout_version: u32,
        max_tiers: usize,
        iteration: u64,
        seed: u64,
        network: GemstoneSetAttentionNetwork,
    ) -> Self {
        Self {
            schema_version: CHECKPOINT_SCHEMA_VERSION,
            mode,
            tier,
            obs_layout_version,
            max_tiers,
            iteration,
            seed,
            probe_scale_deg: None,
            network,
        }
    }

    /// Record the effective displacement represented in training observations.
    #[must_use]
    pub const fn with_probe_scale_deg(mut self, degrees: f64) -> Self {
        self.probe_scale_deg = Some(degrees);
        self
    }

    fn validate_probe_scale(&self) -> Result<(), WeightError> {
        if self
            .probe_scale_deg
            .is_some_and(|degrees| !crate::env::is_observable_displacement(degrees))
        {
            return Err(WeightError::Invalid(
                "invalid checkpoint probe displacement".into(),
            ));
        }
        Ok(())
    }

    /// Validate, sync and reopen a compact JSON checkpoint before publishing it atomically.
    ///
    /// # Errors
    ///
    /// Validation, serialization or IO errors, [`WeightError::PublicationBusy`] on reservation
    /// contention, or [`WeightError::PublicationUncertain`] if a possible replacement could not be
    /// confirmed durable.
    pub fn save(&self, path: &Path) -> Result<(), WeightError> {
        self.save_guarded(path, |_| Ok(()))
    }

    /// Save a checkpoint and check the destination immediately before replacement.
    ///
    /// The guard runs with the publication lock held and receives the open, validated staged file
    /// so the caller can record the identity that will be installed. If it returns an error, the
    /// destination is left untouched.
    ///
    /// # Errors
    ///
    /// The same errors as [`Self::save`], plus [`WeightError::Io`] for a rejected guard.
    pub fn save_guarded(
        &self,
        path: &Path,
        before_replace: impl FnOnce(&File) -> io::Result<()>,
    ) -> Result<(), WeightError> {
        if self.schema_version != CHECKPOINT_SCHEMA_VERSION {
            return Err(unsupported_schema(self.schema_version));
        }
        self.validate(OBS_LAYOUT_VERSION)?;
        publish(self, path, before_replace)
    }

    /// Load and validate a checkpoint, migrating schema 6 to the current schema.
    ///
    /// # Errors
    ///
    /// Unsupported schema, observation layout mismatch, other validation errors, or IO/JSON errors.
    pub fn load(path: &Path, expected_obs_layout_version: u32) -> Result<Self, WeightError> {
        Self::load_bytes(&std::fs::read(path)?, expected_obs_layout_version)
    }

    /// Decode and validate the captured bytes of a checkpoint file.
    ///
    /// # Errors
    ///
    /// Unsupported schema, observation layout mismatch, invalid metadata or network, or JSON errors.
    pub fn load_bytes(bytes: &[u8], expected_obs_layout_version: u32) -> Result<Self, WeightError> {
        let probe: SchemaProbe = serde_json::from_slice(bytes)?;
        check_readable_schema(probe.schema_version)?;
        let mut checkpoint: Self = serde_json::from_slice(bytes)?;
        checkpoint.validate(expected_obs_layout_version)?;
        checkpoint.schema_version = CHECKPOINT_SCHEMA_VERSION;
        Ok(checkpoint)
    }

    fn validate(&self, expected_obs_layout_version: u32) -> Result<(), WeightError> {
        self.validate_header(expected_obs_layout_version)?;
        self.validate_payload()
    }

    fn validate_header(&self, expected_obs_layout_version: u32) -> Result<(), WeightError> {
        check_readable_schema(self.schema_version)?;
        check_layout_stamp(self.obs_layout_version, expected_obs_layout_version)?;
        check_layout_stamp(self.obs_layout_version, OBS_LAYOUT_VERSION)
    }

    fn validate_payload(&self) -> Result<(), WeightError> {
        if self.schema_version == 6 && self.probe_scale_deg.is_some() {
            return Err(WeightError::Invalid(
                "schema 6 checkpoint cannot carry probe displacement metadata".into(),
            ));
        }
        self.validate_probe_scale()?;
        if !(1..=MAX_TIERS_LIMIT).contains(&self.max_tiers) {
            return Err(WeightError::Invalid(format!(
                "checkpoint max_tiers must be 1..={MAX_TIERS_LIMIT} (got {})",
                self.max_tiers
            )));
        }
        self.network.validate_observation_model()?;
        let (width, heads, layers) = self.tier.config();
        for (what, expected, got) in [
            ("d_model", width, self.network.d_model),
            ("num_heads", heads, self.network.num_heads),
            ("attn_layers", layers, self.network.attn_layers.len()),
        ] {
            if expected != got {
                return Err(WeightError::DimensionMismatch {
                    what: format!("{what} for model tier {}", self.tier.code_str()),
                    expected,
                    got,
                });
            }
        }
        Ok(())
    }

    /// Validate an in-memory checkpoint for use with this build and the requested training mode.
    ///
    /// # Errors
    ///
    /// Unsupported schema, mode or observation layout mismatch, or an invalid network or metadata.
    pub fn validate_for(&self, expected_mode: TrainingMode) -> Result<(), WeightError> {
        self.validate_header(OBS_LAYOUT_VERSION)?;
        self.ensure_mode(expected_mode)?;
        self.validate_payload()
    }

    /// Reject the checkpoint unless it was trained for `expected`.
    ///
    /// # Errors
    /// [`WeightError::ModeMismatch`].
    pub fn ensure_mode(&self, expected: TrainingMode) -> Result<(), WeightError> {
        if self.mode == expected {
            Ok(())
        } else {
            Err(WeightError::ModeMismatch {
                expected,
                got: self.mode,
            })
        }
    }
}

const fn check_readable_schema(version: u32) -> Result<(), WeightError> {
    if matches!(version, 6 | CHECKPOINT_SCHEMA_VERSION) {
        Ok(())
    } else {
        Err(unsupported_schema(version))
    }
}

const fn unsupported_schema(got: u32) -> WeightError {
    WeightError::UnsupportedSchema {
        expected: CHECKPOINT_SCHEMA_VERSION,
        got,
    }
}

const fn check_layout_stamp(got: u32, expected: u32) -> Result<(), WeightError> {
    if expected == got {
        Ok(())
    } else {
        Err(WeightError::ObsLayoutMismatch { expected, got })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        env::{GLOBAL_DIM, TIER_DIM, WEIGHT_FRACTION_INDEX},
        model::{Linear, validation_fixtures::NETWORK_CORRUPTIONS},
    };

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("pleochroma-ai-{}-{name}", std::process::id()))
    }

    fn small_checkpoint() -> Checkpoint {
        let tier = ModelTier::Small;
        Checkpoint::new(
            TrainingMode::Optimizer,
            tier,
            OBS_LAYOUT_VERSION,
            24,
            17,
            99,
            tier.init_network(5),
        )
    }

    #[test]
    fn round_trip_preserves_everything() {
        let path = temp_path("roundtrip.json");
        let original = small_checkpoint();
        original.save(&path).unwrap();
        let loaded = Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(original, loaded);
    }

    #[test]
    fn a_schema_six_file_without_probe_metadata_loads_with_the_default_probe_rule() {
        let path = temp_path("legacy-probe.json");
        let mut value = serde_json::to_value(small_checkpoint()).unwrap();
        value["schema_version"] = serde_json::Value::from(6);
        value.as_object_mut().unwrap().remove("probe_scale_deg");
        std::fs::write(&path, value.to_string()).unwrap();
        let migrated = Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(migrated.schema_version, CHECKPOINT_SCHEMA_VERSION);
        assert_eq!(migrated.probe_scale_deg, None);
        let original = small_checkpoint();
        assert_eq!(migrated.network, original.network);
        migrated.save(&path).unwrap();
        let reloaded = Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(reloaded, migrated);
        let tiers = vec![vec![0.1; TIER_DIM]; 3];
        let global = vec![0.2; GLOBAL_DIM];
        assert_eq!(
            reloaded.network.forward_full(&tiers, &global).unwrap(),
            original.network.forward_full(&tiers, &global).unwrap()
        );
        let config = crate::inference::InferenceConfig {
            probe_scale_deg: Some(0.0625),
            ..crate::inference::InferenceConfig::optimizer()
        };
        let legacy = crate::inference::RlOptimizerModel::from_checkpoint(migrated, config).unwrap();
        assert_eq!(legacy.config().probe_scale_deg, Some(0.0625));
    }

    #[test]
    fn checkpoint_rejects_overflow_and_underflow_in_the_probe_token() {
        let mut checkpoint = small_checkpoint();
        for invalid in [f64::MAX, f64::MIN_POSITIVE, f64::from(f32::from_bits(45))] {
            checkpoint.probe_scale_deg = Some(invalid);
            assert!(checkpoint.validate_probe_scale().is_err());
        }
        checkpoint.probe_scale_deg = Some(f64::from(f32::from_bits(46)));
        assert!(checkpoint.validate_probe_scale().is_ok());
    }

    #[test]
    fn saving_over_an_existing_checkpoint_replaces_the_previous_file() {
        let path = temp_path("replace.json");
        let first = small_checkpoint();
        first.save(&path).unwrap();
        let mut second = small_checkpoint();
        second.iteration += 1;
        second.seed += 1;
        second.save(&path).unwrap();
        let loaded = Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(loaded.iteration, second.iteration);
        assert_eq!(loaded.seed, second.seed);
    }

    #[test]
    fn layout_and_mode_mismatches_are_rejected() {
        let path = temp_path("mismatch.json");
        small_checkpoint().save(&path).unwrap();
        let wrong_layout = OBS_LAYOUT_VERSION + 1;
        let layout = Checkpoint::load(&path, wrong_layout);
        let loaded = Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            layout,
            Err(WeightError::ObsLayoutMismatch { expected, got })
                if expected == wrong_layout && got == OBS_LAYOUT_VERSION
        ));
        assert!(matches!(
            loaded.ensure_mode(TrainingMode::Retarget),
            Err(WeightError::ModeMismatch { .. })
        ));
        assert!(loaded.ensure_mode(TrainingMode::Optimizer).is_ok());
    }

    #[test]
    fn wrong_schema_version_is_rejected() {
        let path = temp_path("schema.json");
        let mut checkpoint = small_checkpoint();
        checkpoint.schema_version = CHECKPOINT_SCHEMA_VERSION + 1;
        encode_fixture(&path, &checkpoint);
        let result = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(result, Err(WeightError::UnsupportedSchema { .. })));
    }

    #[test]
    fn schema_seven_stores_probe_context_alongside_the_richer_inputs() {
        assert_eq!(CHECKPOINT_SCHEMA_VERSION, 7);
        assert_eq!(small_checkpoint().schema_version, 7);
        let path = temp_path("schema7.json");
        small_checkpoint()
            .with_probe_scale_deg(0.125)
            .save(&path)
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["schema_version"], 7);
        assert_eq!(value["probe_scale_deg"], 0.125);
        let network = value["network"].as_object().unwrap();
        assert!(network.contains_key("sens_head") && network.contains_key("gain_head"));
        assert!(network.contains_key("action_head"));
        assert!(!network.contains_key("actor_mean_head"));
    }

    #[test]
    fn a_version_three_file_is_refused_by_its_schema_version() {
        let path = temp_path("v3.json");
        // Relabel a fresh file as version 3 so the schema check, not the field parse, refuses it.
        let mut value = serde_json::to_value(small_checkpoint()).unwrap();
        value["schema_version"] = serde_json::Value::from(3u32);
        std::fs::write(&path, value.to_string()).unwrap();
        let result = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
        std::fs::remove_file(&path).unwrap();
        assert!(
            matches!(
                result,
                Err(WeightError::UnsupportedSchema {
                    expected: CHECKPOINT_SCHEMA_VERSION,
                    got: 3
                })
            ),
            "{result:?}"
        );
    }

    #[test]
    fn a_version_four_file_is_refused_before_parsing_the_missing_action_head() {
        let path = temp_path("v4.json");
        let mut value = serde_json::to_value(small_checkpoint()).unwrap();
        value["schema_version"] = serde_json::Value::from(4u32);
        value["network"]
            .as_object_mut()
            .unwrap()
            .remove("action_head");
        std::fs::write(&path, value.to_string()).unwrap();
        let result = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            result,
            Err(WeightError::UnsupportedSchema {
                expected: CHECKPOINT_SCHEMA_VERSION,
                got: 4
            })
        ));
    }

    #[test]
    fn version_five_cannot_reinterpret_the_enlarged_input_embeddings() {
        let path = temp_path("v5.json");
        let mut value = serde_json::to_value(small_checkpoint()).unwrap();
        value["schema_version"] = serde_json::Value::from(5u32);
        value["obs_layout_version"] = serde_json::Value::from(6u32);
        std::fs::write(&path, value.to_string()).unwrap();
        let result = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            result,
            Err(WeightError::UnsupportedSchema { got: 5, .. })
        ));
    }

    #[test]
    fn a_network_that_cannot_carry_the_weight_fractions_is_refused() {
        let path = temp_path("narrow.json");
        let mut checkpoint = small_checkpoint();
        checkpoint.network.d_global = WEIGHT_FRACTION_INDEX;
        checkpoint.network.global_proj =
            Linear::init_xavier(WEIGHT_FRACTION_INDEX, checkpoint.network.d_model, 4);
        encode_fixture(&path, &checkpoint);
        let result = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
        std::fs::remove_file(&path).unwrap();
        let err = result.unwrap_err();
        assert!(
            matches!(err, WeightError::DimensionMismatch { .. }),
            "{err}"
        );
        assert!(err.to_string().contains("d_global"), "{err}");
    }

    fn encode_fixture(path: &Path, checkpoint: &Checkpoint) {
        std::fs::write(path, serde_json::to_vec(checkpoint).unwrap()).unwrap();
    }

    /// Encode a small checkpoint after `damage` and return the decoder error.
    fn load_error_after(name: &str, damage: impl FnOnce(&mut Checkpoint)) -> WeightError {
        let path = temp_path(name);
        let mut checkpoint = small_checkpoint();
        damage(&mut checkpoint);
        encode_fixture(&path, &checkpoint);
        let result = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
        std::fs::remove_file(&path).unwrap();
        result.unwrap_err()
    }

    #[test]
    fn a_malformed_sensitivity_or_gain_head_is_refused_on_load() {
        let err = load_error_after("bad-sens.json", |c| {
            c.network.sens_head.biases.pop();
        });
        assert!(
            matches!(err, WeightError::DimensionMismatch { .. }),
            "{err}"
        );
        assert!(err.to_string().contains("sens_head.biases"), "{err}");

        let err = load_error_after("bad-gain.json", |c| {
            c.network.gain_head.weights.pop();
        });
        assert!(
            matches!(err, WeightError::DimensionMismatch { .. }),
            "{err}"
        );
        assert!(err.to_string().contains("gain_head.weights"), "{err}");

        let err = load_error_after("bad-action.json", |c| {
            c.network.action_head.weights.pop();
        });
        assert!(err.to_string().contains("action_head.weights"), "{err}");
    }

    #[test]
    fn legacy_checkpoint_with_conflicting_probe_metadata_is_rejected() {
        let error = load_error_after("legacy-explicit-probe.json", |checkpoint| {
            checkpoint.schema_version = 6;
            checkpoint.probe_scale_deg = Some(0.125);
        });
        assert!(matches!(error, WeightError::Invalid(_)), "{error}");
        assert!(error.to_string().contains("schema 6"), "{error}");
    }

    #[test]
    fn raw_malformed_models_are_rejected_by_the_decoder() {
        for &(name, corrupt) in NETWORK_CORRUPTIONS {
            let error = load_error_after("malformed-network.json", |checkpoint| {
                corrupt(&mut checkpoint.network);
            });
            if matches!(
                name,
                "attn_layers[0].v_proj"
                    | "post_attn_norms[0]"
                    | "sens_head"
                    | "final_norm"
                    | "log_std_raw[0]"
            ) {
                // JSON represents non-finite numbers as null, so these cannot form a typed model.
                assert!(matches!(error, WeightError::Json(_)), "{name}: {error}");
            } else {
                assert!(error.to_string().contains(name), "{name}: {error}");
            }
        }
    }

    #[test]
    fn raw_malformed_metadata_is_rejected_by_the_decoder() {
        let path = temp_path("malformed-metadata.json");
        let good = serde_json::to_value(small_checkpoint()).unwrap();
        for (field, bad) in [
            ("mode", serde_json::json!("UnknownMode")),
            ("tier", serde_json::json!("UnknownTier")),
            ("tier", serde_json::json!("Large")),
            (
                "obs_layout_version",
                serde_json::json!(OBS_LAYOUT_VERSION + 1),
            ),
            ("max_tiers", serde_json::json!(0)),
            ("max_tiers", serde_json::json!(MAX_TIERS_LIMIT + 1)),
            ("probe_scale_deg", serde_json::json!(-1.0)),
        ] {
            let mut raw = good.clone();
            raw[field] = bad;
            std::fs::write(&path, raw.to_string()).unwrap();
            let load = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
            assert!(load.is_err(), "decoder accepted invalid {field}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn malformed_exports_cannot_replace_the_last_checkpoint() {
        let path = temp_path("preserve-existing.json");
        let good = small_checkpoint();
        good.save(&path).unwrap();
        let prior = std::fs::read(&path).unwrap();

        for &(name, corrupt) in NETWORK_CORRUPTIONS {
            let mut candidate = good.clone();
            corrupt(&mut candidate.network);
            let error = candidate.save(&path).unwrap_err();
            assert!(error.to_string().contains(name), "{error}");
            assert_eq!(std::fs::read(&path).unwrap(), prior, "{name}");
        }
        let metadata: &[fn(&mut Checkpoint)] = &[
            |item| item.schema_version += 1,
            |item| item.schema_version = 6,
            |item| item.obs_layout_version += 1,
            |item| item.max_tiers = 0,
            |item| item.max_tiers = MAX_TIERS_LIMIT + 1,
            |item| item.tier = ModelTier::Large,
            |item| item.probe_scale_deg = Some(f64::INFINITY),
        ];
        for corrupt in metadata {
            let mut candidate = good.clone();
            corrupt(&mut candidate);
            assert!(candidate.save(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), prior);
        }
        assert_eq!(Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap(), good);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn truncated_weights_are_rejected_on_load() {
        let path = temp_path("truncated.json");
        let mut checkpoint = small_checkpoint();
        checkpoint.network.tier_proj.weights.pop();
        encode_fixture(&path, &checkpoint);
        let result = Checkpoint::load(&path, OBS_LAYOUT_VERSION);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(result, Err(WeightError::DimensionMismatch { .. })));
    }
}
