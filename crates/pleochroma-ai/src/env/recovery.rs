//! Exact episode snapshots for recovery at a completed training-iteration boundary.
//!
//! The caller rebuilds the immutable episode from the original design, settings and seed,
//! then restores its accepted geometry and measured values. Reconstruction reuses the saved
//! baseline evaluation after validating its geometry, score and material inputs. The
//! semantic identity governs current snapshots, with exact legacy comparison for historical
//! snapshots without one.

use std::{
    collections::BTreeMap,
    fmt::{self, Write as _},
};

use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design, ObjectiveComponents, ResolvedMaterial, optimize::ObjectiveFidelity,
};
use serde::{Deserialize, Serialize};

use super::{
    ContinuousTierAction, ENVIRONMENT_CONTRACT_REVISION,
    common::{CoreSettings, DesignEval, EnvCore},
    error::EnvError,
    material_features::{MaterialFeatures, resolved_material_for_design},
    reward::RewardEvaluator,
};

#[path = "recovery_encoding.rs"]
mod encoding;
#[path = "recovery_env.rs"]
mod environments;
pub use encoding::{authored_design_identity, resolved_material_identity};
#[path = "recovery_validation.rs"]
mod validation;
use validation::{validate_evaluation, validate_history, validate_shape_binding};

const PREVIOUS_SNAPSHOT_VERSION: u32 = 1;
const SNAPSHOT_VERSION: u32 = 2;

pub(super) const fn evaluation_math(accelerated: bool) -> &'static str {
    if accelerated {
        super::CUDA_ENVIRONMENT_MATH
    } else {
        validation::CPU_EPISODE_MATH
    }
}

impl EnvCore {
    pub(super) const fn evaluation_math(&self) -> &'static str {
        evaluation_math(self.execution.is_some())
    }
}

/// The only authored fields the environments are allowed to change.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DesignState {
    tiers: Vec<(f64, ConstraintState)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum ConstraintState {
    Existing,
    Named(Vec<String>),
    Scale(f64),
}

impl DesignState {
    /// Captures the mutable geometry, refusing any change outside the episode's action space.
    ///
    /// # Errors
    /// Returns an error when `current` differs from `base` outside angles and constraints.
    pub fn capture(base: &Design, current: &Design) -> Result<Self, EnvError> {
        let state = Self::from_tiers(current);
        if state.apply(base)? != *current {
            return Err(EnvError::InvalidConfig(
                "episode changed fields outside its action space",
            ));
        }
        Ok(state)
    }

    fn from_tiers(current: &Design) -> Self {
        Self {
            tiers: current
                .tiers
                .iter()
                .map(|tier| {
                    let constraint = match &tier.constraint {
                        MeetConstraint::MeetExisting => ConstraintState::Existing,
                        MeetConstraint::MeetNamed(names) => ConstraintState::Named(names.clone()),
                        MeetConstraint::ScaleReference(mast) => ConstraintState::Scale(*mast),
                    };
                    (tier.angle_deg, constraint)
                })
                .collect(),
        }
    }

    /// Restores the mutable geometry onto the original authored design.
    ///
    /// # Errors
    /// Refuses a changed tier count or non-finite saved geometry.
    pub fn apply(&self, base: &Design) -> Result<Design, EnvError> {
        if self.tiers.len() != base.tiers.len() {
            return Err(EnvError::InvalidConfig(
                "recovery tier count differs from its baseline",
            ));
        }
        let mut design = base.clone();
        for (tier, (angle, constraint)) in design.tiers.iter_mut().zip(&self.tiers) {
            if !angle.is_finite() {
                return Err(EnvError::InvalidConfig("recovery angle is not finite"));
            }
            tier.angle_deg = *angle;
            tier.constraint = match constraint {
                ConstraintState::Existing => MeetConstraint::MeetExisting,
                ConstraintState::Named(names) => MeetConstraint::MeetNamed(names.clone()),
                ConstraintState::Scale(mast) if mast.is_finite() => {
                    MeetConstraint::ScaleReference(*mast)
                }
                ConstraintState::Scale(_) => {
                    return Err(EnvError::InvalidConfig("recovery mast is not finite"));
                }
            };
        }
        Ok(design)
    }
}

/// Saved accepted episode state; all floating-point measurements must round-trip exactly.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EpisodeSnapshot {
    identity: String,
    current: DesignState,
    base_eval: DesignEval,
    current_eval: DesignEval,
    preform_volume: Option<f64>,
    best_score: f32,
    step_count: usize,
    last_components: Option<[f32; 3]>,
    source_features: MaterialFeatures,
    target_features: MaterialFeatures,
    /// Field-level identity of the inputs; `None` in snapshots that do not carry one.
    #[serde(default)]
    semantic_identity: Option<EpisodeIdentity>,
    #[serde(default)]
    version: u32,
    #[serde(default)]
    material_identity: Option<MaterialIdentity>,
    #[serde(default)]
    measurement_binding: Option<MeasurementBinding>,
    #[serde(default)]
    acceptance: Option<AcceptedMove>,
    #[serde(default)]
    historical_endpoint: bool,
}

/// Last accepted transition, retained independently of subsequent rejected probes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AcceptedMove {
    parent: DesignState,
    action_deg: Vec<f64>,
    step: usize,
    previous_score: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    movement_contract: Option<u32>,
}

impl EnvCore {
    pub(super) fn record_accepted_move(&mut self, action: &ContinuousTierAction, scale: f64) {
        self.acceptance = Some(AcceptedMove {
            parent: DesignState::from_tiers(&self.current_design),
            action_deg: action
                .deltas_deg
                .iter()
                .map(|delta| delta * scale)
                .collect(),
            step: self.step_count,
            previous_score: self.current_eval.score,
            movement_contract: Some(ENVIRONMENT_CONTRACT_REVISION),
        });
    }
}

fn baseline_identity(
    design: &Design,
    gem: &GemMaterial,
    settings: &CoreSettings,
    reward: &RewardEvaluator,
) -> String {
    format!("{design:?}\n{settings:?}\n{gem:?}\n{reward:?}")
}

/// Revision of the field list of [`EpisodeIdentity`]: bump it when a listed field changes
/// meaning. A newly listed field instead goes into [`ADDED_EPISODE_FIELDS`].
const LEGACY_EPISODE_IDENTITY_REVISION: u32 = 1;
const EPISODE_IDENTITY_REVISION: u32 = 2;

/// Episode fields listed after revision 1, each with the value that reproduces the behaviour of
/// snapshots saved before it was listed.
const ADDED_EPISODE_FIELDS: &[(&str, &str)] = &[];

/// The inputs a snapshot's saved measurements depend on, by stable field name.
///
/// Every episode setting is destructured under a fixed name, so a new setting does not compile
/// until it is listed (with its legacy value in [`ADDED_EPISODE_FIELDS`]) or ignored, and a
/// renamed one keeps its recorded name. The design, the material and the reward evaluator are
/// compared through digests of their complete values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct EpisodeIdentity {
    revision: u32,
    fields: BTreeMap<String, String>,
}

impl EpisodeIdentity {
    fn legacy(
        design: &Design,
        gem: &GemMaterial,
        settings: &CoreSettings,
        reward: &RewardEvaluator,
    ) -> Self {
        let CoreSettings {
            max_steps,
            max_step_deg,
            weights,
            fidelity,
            terminal_score,
            min_girdle_ratio,
            vary_anchored,
            task_kind,
            lighting,
            shape_target,
            probe_scale_deg,
            only_tiers,
            angle_bounds,
        } = settings;
        let shape = shape_target.map_or_else(
            || "none".to_owned(),
            |target| {
                format!(
                    "table={:?},crown={:?},weight={:?}",
                    target.table_percent, target.crown_to_pavilion, target.weight
                )
            },
        );
        let fields = [
            ("design", debug_digest(design)),
            ("material", debug_digest(gem)),
            ("reward", debug_digest(reward)),
            ("settings.max_steps", max_steps.to_string()),
            ("settings.max_step_deg", format!("{max_step_deg:?}")),
            (
                "settings.weights.windowing",
                format!("{:?}", weights.windowing),
            ),
            (
                "settings.weights.extinction",
                format!("{:?}", weights.extinction),
            ),
            (
                "settings.weights.tilt_brilliance",
                format!("{:?}", weights.tilt_brilliance),
            ),
            (
                "settings.weights.yield",
                format!("{:?}", weights.yield_weight),
            ),
            (
                "settings.weights.tone",
                format!("{:?}", weights.tone_weight),
            ),
            (
                "settings.weights.tone_goal",
                format!("{:?}", weights.tone_goal),
            ),
            (
                "settings.fidelity",
                match fidelity {
                    ObjectiveFidelity::Fast => "fast",
                    ObjectiveFidelity::Full => "full",
                }
                .to_owned(),
            ),
            ("settings.terminal_score", format!("{terminal_score:?}")),
            ("settings.min_girdle_ratio", format!("{min_girdle_ratio:?}")),
            ("settings.vary_anchored", vary_anchored.to_string()),
            ("settings.task_kind", format!("{task_kind:?}")),
            ("settings.lighting", format!("{lighting:?}")),
            ("settings.shape_target", shape),
            ("settings.probe_scale_deg", format!("{probe_scale_deg:?}")),
            ("settings.only_tiers", format!("{only_tiers:?}")),
            ("settings.angle_bounds", format!("{angle_bounds:?}")),
        ];
        Self {
            revision: LEGACY_EPISODE_IDENTITY_REVISION,
            fields: fields
                .into_iter()
                .map(|(field, value)| (field.to_owned(), value))
                .collect(),
        }
    }

    fn canonical(
        design: &Design,
        gem: &GemMaterial,
        settings: &CoreSettings,
        reward: &RewardEvaluator,
    ) -> Result<Self, EnvError> {
        let floats = |value: f32| format!("{:08x}", value.to_bits());
        let doubles = |value: f64| format!("{:016x}", value.to_bits());
        let CoreSettings {
            max_steps,
            max_step_deg,
            weights,
            fidelity,
            terminal_score,
            min_girdle_ratio,
            vary_anchored,
            task_kind,
            lighting,
            shape_target,
            probe_scale_deg,
            only_tiers,
            angle_bounds,
        } = settings;
        let shape = shape_target.map(|target| {
            (
                target.table_percent.map(f64::to_bits),
                target.crown_to_pavilion.map(f64::to_bits),
                target.weight.to_bits(),
            )
        });
        let bounds = angle_bounds
            .iter()
            .map(|(index, (low, high))| (index, low.to_bits(), high.to_bits()))
            .collect::<Vec<_>>();
        let fields = [
            ("design", authored_design_identity(design)?),
            ("material", encoding::scoring_material_identity(gem)?),
            ("reward", encoding::digest(reward)?),
            ("settings.max_steps", max_steps.to_string()),
            ("settings.max_step_deg", doubles(*max_step_deg)),
            ("settings.weights.windowing", floats(weights.windowing)),
            ("settings.weights.extinction", floats(weights.extinction)),
            (
                "settings.weights.tilt_brilliance",
                floats(weights.tilt_brilliance),
            ),
            ("settings.weights.yield", floats(weights.yield_weight)),
            ("settings.weights.tone", floats(weights.tone_weight)),
            (
                "settings.weights.tone_goal",
                match weights.tone_goal {
                    pleochroma_cut_core::ToneGoal::Lighter => "lighter",
                    pleochroma_cut_core::ToneGoal::Deeper => "deeper",
                }
                .to_owned(),
            ),
            (
                "settings.fidelity",
                match fidelity {
                    ObjectiveFidelity::Fast => "fast",
                    ObjectiveFidelity::Full => "full",
                }
                .to_owned(),
            ),
            ("settings.terminal_score", floats(*terminal_score)),
            ("settings.min_girdle_ratio", floats(*min_girdle_ratio)),
            ("settings.vary_anchored", vary_anchored.to_string()),
            ("settings.task_kind", floats(*task_kind)),
            ("settings.lighting", (*lighting as u8).to_string()),
            ("settings.shape_target", encoding::digest(&shape)?),
            ("settings.probe_scale_deg", doubles(*probe_scale_deg)),
            ("settings.only_tiers", encoding::digest(only_tiers)?),
            ("settings.angle_bounds", encoding::digest(&bounds)?),
        ];
        let mut fields: BTreeMap<_, _> = fields
            .into_iter()
            .map(|(field, value)| (field.to_owned(), value))
            .collect();
        fields.insert(
            "environment_contract".to_owned(),
            ENVIRONMENT_CONTRACT_REVISION.to_string(),
        );
        Ok(Self {
            revision: EPISODE_IDENTITY_REVISION,
            fields,
        })
    }

    /// What differs between this saved identity and `current`, one `field: saved -> current`
    /// line per field; empty when they match.
    fn changes(&self, current: &Self, allow_added_fields: bool) -> Vec<String> {
        if self.revision != current.revision {
            return vec![format!(
                "identity revision: {} -> {}",
                self.revision, current.revision
            )];
        }
        let mut changes = Vec::new();
        for (field, value) in &current.fields {
            match self.fields.get(field) {
                Some(saved) if saved == value => {}
                Some(saved) => changes.push(format!("{field}: {saved} -> {value}")),
                None if allow_added_fields
                    && ADDED_EPISODE_FIELDS
                        .iter()
                        .any(|&(name, default)| name == field && default == value) => {}
                None => changes.push(format!("{field}: (not recorded) -> {value}")),
            }
        }
        for (field, saved) in &self.fields {
            if !current.fields.contains_key(field) {
                changes.push(format!("{field}: {saved} -> (no longer recorded)"));
            }
        }
        changes
    }
}

/// 64-bit FNV-1a over everything written to it, without keeping the text.
struct DigestWriter {
    hash: u64,
    bytes: usize,
}

impl DigestWriter {
    fn digest_bytes(bytes: &[u8]) -> String {
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("fnv1a64:{hash:016x}:{}", bytes.len())
    }
}

impl fmt::Write for DigestWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            self.hash ^= u64::from(byte);
            self.hash = self.hash.wrapping_mul(0x0100_0000_01b3);
        }
        self.bytes += text.len();
        Ok(())
    }
}

/// A compact, deterministic digest of `value`'s `Debug` text: equal values, equal digests.
fn debug_digest(value: &impl fmt::Debug) -> String {
    let mut digest = DigestWriter {
        hash: 0xcbf2_9ce4_8422_2325,
        bytes: 0,
    };
    // The writer never fails; only a faulty `Debug` impl could, and its partial digest still
    // differs from a complete one.
    let _ = write!(digest, "{value:?}");
    format!("fnv1a64:{:016x}:{}", digest.hash, digest.bytes)
}

impl EpisodeSnapshot {
    fn capture(
        core: &EnvCore,
        materials: MaterialIdentity,
        source: &MaterialFeatures,
        target: &MaterialFeatures,
    ) -> Result<Self, EnvError> {
        let mut snapshot = Self {
            identity: String::new(),
            current: DesignState::capture(&core.base_design, &core.current_design)?,
            base_eval: core.base_eval.clone(),
            current_eval: core.current_eval.clone(),
            preform_volume: core.preform_volume,
            best_score: core.best_score,
            step_count: core.step_count,
            last_components: core
                .last_components
                .map(|c| [c.windowing_pct, c.extinction_pct, c.tilt_brilliance_pct]),
            source_features: source.clone(),
            target_features: target.clone(),
            semantic_identity: Some(EpisodeIdentity::canonical(
                &core.base_design,
                &core.gem,
                &core.settings,
                &core.reward,
            )?),
            version: SNAPSHOT_VERSION,
            material_identity: Some(materials),
            measurement_binding: None,
            acceptance: core.acceptance.clone(),
            historical_endpoint: core.current_design != core.base_design
                && core.acceptance.is_none(),
        };
        snapshot.measurement_binding = Some(MeasurementBinding {
            digest: snapshot
                .measurement_digest(&core.base_evaluation_math, &core.current_evaluation_math)?,
            base_math: core.base_evaluation_math.clone(),
            current_math: core.current_evaluation_math.clone(),
        });
        Ok(snapshot)
    }

    /// Whether this record supplies the required identity and measurement provenance.
    #[must_use]
    pub const fn has_complete_identity(&self) -> bool {
        matches!(self.version, PREVIOUS_SNAPSHOT_VERSION | SNAPSHOT_VERSION)
            && self.semantic_identity.is_some()
            && self.material_identity.is_some()
            && self.measurement_binding.is_some()
    }

    /// Attach original resolved inputs verified through a historical parent record.
    ///
    /// The caller must establish these inputs from the original run or journal identity.
    /// The resulting snapshot still checks its recorded features, semantic revision,
    /// physical geometry and measurements against the resolved inputs during restore.
    ///
    /// # Errors
    /// Returns an error when the supplied input identity cannot be encoded.
    pub fn bind_verified_legacy_materials(
        &self,
        source: &ResolvedMaterial,
        target: &ResolvedMaterial,
    ) -> Result<Option<Self>, EnvError> {
        if self.version != 0 || self.material_identity.is_some() {
            return Ok(None);
        }
        let mut bound = self.clone();
        bound.material_identity = Some(MaterialIdentity::new(source, target)?);
        Ok(Some(bound))
    }

    /// Baseline optical components and measured yield committed with the episode.
    #[must_use]
    pub const fn baseline_measurements(&self) -> (ObjectiveComponents, Option<f32>) {
        (self.base_eval.components, self.base_eval.yield_pct)
    }

    /// Baseline and accepted objective scores committed with this episode.
    #[must_use]
    pub const fn scores(&self) -> (f32, f32) {
        (self.base_eval.score, self.current_eval.score)
    }

    /// Number of completed steps committed with this snapshot.
    #[must_use]
    pub const fn step_count(&self) -> usize {
        self.step_count
    }

    /// Checks the original inputs before saved values can replace optical scoring.
    pub(super) fn validated_baseline(
        &self,
        design: &Design,
        gem: &GemMaterial,
        settings: &CoreSettings,
        reward: &RewardEvaluator,
    ) -> Result<(Option<f64>, DesignEval), EnvError> {
        self.validate_identity(design, gem, settings, reward)?;
        let current = self.current.apply(design)?;
        validate_evaluation(&self.base_eval, design, settings)?;
        validate_evaluation(&self.current_eval, &current, settings)?;
        validate_history(self, design == &current, settings)?;
        validate_shape_binding(self, design)?;
        Ok((self.preform_volume, self.base_eval.clone()))
    }

    fn validate_identity(
        &self,
        design: &Design,
        gem: &GemMaterial,
        settings: &CoreSettings,
        reward: &RewardEvaluator,
    ) -> Result<(), EnvError> {
        let changes = match (self.version, &self.semantic_identity) {
            (0, None) if self.identity == baseline_identity(design, gem, settings, reward) => {
                return Ok(());
            }
            (0, Some(saved)) => saved.changes(
                &EpisodeIdentity::legacy(design, gem, settings, reward),
                true,
            ),
            (PREVIOUS_SNAPSHOT_VERSION | SNAPSHOT_VERSION, Some(saved)) => {
                let mut expected = EpisodeIdentity::canonical(design, gem, settings, reward)?;
                if self.version == PREVIOUS_SNAPSHOT_VERSION {
                    expected.fields.remove("environment_contract");
                }
                saved.changes(&expected, false)
            }
            (0 | PREVIOUS_SNAPSHOT_VERSION | SNAPSHOT_VERSION, None) => {
                return Err(EnvError::InvalidConfig(
                    "recovery episode has missing or incompatible input identity",
                ));
            }
            _ => {
                return Err(EnvError::InvalidConfig(
                    "unsupported recovery episode schema",
                ));
            }
        };
        if !changes.is_empty() {
            return Err(EnvError::UnsupportedDesign(format!(
                "recovery episode baseline, settings or scoring material changed ({})",
                changes.join("; "),
            )));
        }
        Ok(())
    }

    fn measurement_digest(&self, base_math: &str, current_math: &str) -> Result<String, EnvError> {
        encoding::digest(&(
            base_math,
            current_math,
            &self.semantic_identity,
            &self.material_identity,
            &self.current,
            &self.base_eval,
            &self.current_eval,
            self.preform_volume,
            self.best_score,
            self.step_count,
            self.last_components,
            &self.acceptance,
            self.historical_endpoint,
        ))
    }

    pub(super) fn checked_features(
        &self,
        core: &EnvCore,
        source: &ResolvedMaterial,
        target: &ResolvedMaterial,
    ) -> Result<(MaterialFeatures, MaterialFeatures), EnvError> {
        let actual = MaterialIdentity::new(source, target)?;
        match &self.material_identity {
            Some(saved) if *saved == actual => {}
            Some(_) => {
                return Err(EnvError::InvalidConfig(
                    "recovery source or target material changed",
                ));
            }
            None if self.version == 0 => {
                let authored = super::design_source_material(&core.base_design);
                if actual.source != resolved_material_identity(&authored)?
                    && actual.source != actual.target
                {
                    return Err(EnvError::InvalidConfig(
                        "legacy episode does not establish its source material override",
                    ));
                }
            }
            None => {
                return Err(EnvError::InvalidConfig(
                    "recovery episode is missing its source and target identity",
                ));
            }
        }
        let source = material_features(core, source)?;
        let target = material_features(core, target)?;
        if self.source_features != source || self.target_features != target {
            return Err(EnvError::InvalidConfig(
                "recovery material observations differ from resolved inputs",
            ));
        }
        Ok((source, target))
    }
    /// Validates the baseline and identity, then applies the saved state.
    ///
    /// [`EnvCore::build`] already validated the baseline and needs only the state application,
    /// so it calls [`Self::restore_validated`] directly; the public `restore_episode` paths go
    /// through this validating entry point.
    pub(super) fn restore(&self, core: &mut EnvCore) -> Result<(), EnvError> {
        self.validated_baseline(&core.base_design, &core.gem, &core.settings, &core.reward)?;
        self.restore_validated(core)
    }

    /// Applies the saved state without repeating the baseline validation the caller already
    /// performed (see [`Self::restore`]).
    pub(super) fn restore_validated(&self, core: &mut EnvCore) -> Result<(), EnvError> {
        let current = validation::validate_geometry(self, core)?;
        core.invalidate_work();
        core.policy_free = core.space.policy_tiers(&current);
        core.current_design = current;
        core.acceptance.clone_from(&self.acceptance);
        if self.version < SNAPSHOT_VERSION
            && let Some(accepted) = &mut core.acceptance
        {
            accepted.movement_contract = Some(1);
        }
        core.base_eval = self.base_eval.clone();
        core.current_eval = self.current_eval.clone();
        let fallback = core.evaluation_math();
        let (base_math, current_math) = self
            .measurement_binding
            .as_ref()
            .map_or((fallback, fallback), |binding| {
                (binding.base_math.as_str(), binding.current_math.as_str())
            });
        core.base_evaluation_math = base_math.to_owned();
        core.current_evaluation_math = current_math.to_owned();
        core.preform_volume = self.preform_volume;
        core.best_score = self.best_score;
        core.step_count = self.step_count;
        core.last_components =
            self.last_components
                .map(
                    |[windowing_pct, extinction_pct, tilt_brilliance_pct]| ObjectiveComponents {
                        windowing_pct,
                        extinction_pct,
                        tilt_brilliance_pct,
                    },
                );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialIdentity {
    source: String,
    target: String,
    layout: u32,
}

impl MaterialIdentity {
    fn new(source: &ResolvedMaterial, target: &ResolvedMaterial) -> Result<Self, EnvError> {
        Ok(Self {
            source: resolved_material_identity(source)?,
            target: resolved_material_identity(target)?,
            layout: super::OBS_LAYOUT_VERSION,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeasurementBinding {
    base_math: String,
    current_math: String,
    digest: String,
}

pub(super) fn material_features(
    core: &EnvCore,
    material: &ResolvedMaterial,
) -> Result<MaterialFeatures, EnvError> {
    if !material.n_d.is_finite()
        || material.n_d < 1.0
        || !(0.0..=90.0).contains(&material.critical_angle_deg)
    {
        return Err(EnvError::InvalidConfig(
            "invalid resolved material index or critical angle",
        ));
    }
    let prepared =
        resolved_material_for_design(&core.base_design, material, core.base_eval.width_axis);
    MaterialFeatures::capture(&prepared.gem).map_err(EnvError::InvalidConfig)
}

pub(super) use encoding::{ToneWire, components_wire};

#[cfg(test)]
use super::{OptimizerEnv, RetargetEnv};
#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
