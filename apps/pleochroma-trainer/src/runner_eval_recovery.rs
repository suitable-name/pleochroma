//! Durable validation cases and finer-grained continuation records.
//!
//! The caller owns the directory exclusively. A case is published only after its payload is
//! synced; temporary files left by interruption are never read as completed work. The identity
//! binds each case to its scoring revision. Separate versioned fragments preserve passes,
//! episode steps and teacher searches without rewriting training replay or model weights.

use std::{
    fs,
    io::{Cursor, ErrorKind, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{DesignResult, EvalJob, ObjectiveWeights, RunnerError};

const VERSION: u32 = super::EvalReport::REVISION;
const PREVIOUS_VERSION: u32 = 4;

/// Changing policy execution changes episode decisions even with identical checkpoint weights.
const POLICY_MATH: &str = "selected-backend-batched-forward-v1";

const PART_VERSION: u32 = 1;

#[path = "runner_eval_reference_journal.rs"]
mod references;

pub(super) struct Journal {
    directory: PathBuf,
    identity_stamp: u64,
    reference_directory: Option<PathBuf>,
    legacy_references: bool,
    historical_contract: bool,
}

/// One exact evaluation case, with small independently committed continuation payloads.
#[derive(Clone)]
pub(super) struct CaseJournal {
    directory: PathBuf,
    identity_stamp: u64,
    index: usize,
    entry: usize,
    weights: String,
    legacy: bool,
}

/// A boolean of the journal identity, serialized as the plain `bool` of the wire format.
#[derive(Clone, Copy)]
struct IdentityBool(bool);

impl Serialize for IdentityBool {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(self.0)
    }
}

#[derive(Serialize)]
struct JournalIdentity<'a> {
    identity_revision: u32,
    result_revision: u32,
    observation_layout: u32,
    policy_backend: &'static str,
    policy_math: &'static str,
    environment_math: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment_contract: Option<u32>,
    teacher_math: &'static str,
    network: &'a pleochroma_ai::model::GemstoneSetAttentionNetwork,
    corpus: super::super::recovery_identity::SemanticIdentity,
    entries: &'a [usize],
    cases: Vec<Vec<u8>>,
    fidelity: super::EvalFidelity,
    seed: u64,
    algorithm: &'static str,
    explore_std_bits: Option<u32>,
    noise_std_bits: Option<u32>,
    classical_budget: Option<usize>,
    objective_sweep: IdentityBool,
    sampled: bool,
    oracle: bool,
    noise: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyIdentity<'a> {
    version: u32,
    trainer_version: String,
    observation_layout: u32,
    policy_backend: String,
    policy_math: String,
    environment_math: String,
    network: std::borrow::Cow<'a, pleochroma_ai::model::GemstoneSetAttentionNetwork>,
    config: String,
    corpus: String,
    entries: Vec<usize>,
    tasks: Vec<(usize, String)>,
    fidelity: super::EvalFidelity,
    seed: u64,
    sampled: bool,
    oracle: bool,
    noise: bool,
}

const fn environment_math(job: EvalJob<'_>) -> &'static str {
    if job.execution.is_some() {
        pleochroma_ai::env::CUDA_ENVIRONMENT_MATH
    } else {
        crate::runner::CPU_ENVIRONMENT_MATH
    }
}

fn legacy_inputs_equivalent(job: EvalJob<'_>, entries: &[usize]) -> bool {
    use pleochroma_ai::env::{
        OptimizerEnvConfig, RetargetEnvConfig, legacy_default_environment_compatible,
    };
    use pleochroma_cut_core::meet_preservation::PreservationPolicy;

    entries.iter().all(|&entry| {
        let Some(item) = job.split.entries.get(entry) else {
            return false;
        };
        let salted = job.seed ^ (entry as u64).wrapping_mul(0x9E37_79B9);
        let Ok(target) = super::super::pick_target(
            job.cfg,
            salted,
            &item.design,
            item.authored_material.as_ref(),
        ) else {
            return false;
        };
        let (steps, step, policy) = if let Some(target) = target {
            let config = RetargetEnvConfig::new_with_target(target.material);
            (
                config.max_steps,
                config.max_step_deg,
                PreservationPolicy::RETARGET,
            )
        } else {
            let config = OptimizerEnvConfig::default();
            (
                config.max_steps,
                config.max_step_deg,
                PreservationPolicy::OPTIMIZE,
            )
        };
        legacy_default_environment_compatible(
            &item.design,
            steps,
            job.cfg.max_step_deg.unwrap_or(step),
            policy,
        )
    })
}

fn legacy_identity<'a>(
    job: EvalJob<'a>,
    entries: &[usize],
    tasks: &[(usize, Option<ObjectiveWeights>)],
    original_config: Option<&str>,
    corpus: String,
) -> LegacyIdentity<'a> {
    let config = original_config.map_or_else(
        || {
            let mut config = job.cfg.clone();
            config.device = super::super::DeviceChoice::Auto;
            format!("{config:?}")
        },
        str::to_owned,
    );
    LegacyIdentity {
        version: VERSION,
        trainer_version: env!("CARGO_PKG_VERSION").to_owned(),
        observation_layout: pleochroma_ai::env::OBS_LAYOUT_VERSION,
        policy_backend: job.backend.to_owned(),
        policy_math: POLICY_MATH.to_owned(),
        environment_math: environment_math(job).to_owned(),
        network: std::borrow::Cow::Borrowed(job.net),
        config,
        corpus,
        entries: entries.to_vec(),
        tasks: tasks
            .iter()
            .map(|(entry, weights)| (*entry, format!("{weights:?}")))
            .collect(),
        fidelity: job.fidelity,
        seed: job.seed,
        sampled: job.passes.sampled,
        oracle: job.passes.oracle,
        noise: job.passes.noise,
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyMigration {
    original: Vec<u8>,
    canonical: Vec<u8>,
    canonical_stamp: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseRecord {
    version: u32,
    identity_stamp: u64,
    index: usize,
    entry: usize,
    weights: String,
    payload: Vec<u8>,
    payload_stamp: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PartRecord {
    version: u32,
    identity_stamp: u64,
    index: usize,
    entry: usize,
    weights: String,
    part: String,
    payload: Vec<u8>,
    payload_stamp: u64,
}

impl Journal {
    #[cfg(test)]
    pub(super) fn open(
        directory: &Path,
        job: EvalJob<'_>,
        entries: &[usize],
        tasks: &[(usize, Option<ObjectiveWeights>)],
    ) -> Result<Self, RunnerError> {
        Self::open_with_legacy(directory, job, entries, tasks, None)
    }

    pub(super) fn open_with_legacy(
        directory: &Path,
        job: EvalJob<'_>,
        entries: &[usize],
        tasks: &[(usize, Option<ObjectiveWeights>)],
        original_inputs: Option<(&str, &str)>,
    ) -> Result<Self, RunnerError> {
        let canonical = Self::canonical(job, entries, tasks, false)?;
        ensure_directory(directory)?;
        if let Some(journal) =
            Self::bridge_legacy(directory, &canonical, job, entries, tasks, original_inputs)?
        {
            return Ok(journal);
        }
        let namespace = directory.join(format!("job-{:016x}", stamp(&canonical)));
        let mut journal = if regular_bytes(&namespace.join("identity.mpk"))?.is_none() {
            Self::open_previous_namespace(directory, job, entries, tasks)?
        } else {
            None
        }
        .map_or_else(|| Self::open_identity(&namespace, &canonical), Ok)?;
        let corpus = super::super::recovery_identity::corpus_identity(job.split)?;
        journal.reference_directory = Some(references::open_corpus(directory, &encode(&corpus)?)?);
        Ok(journal)
    }

    fn open_previous_namespace(
        directory: &Path,
        job: EvalJob<'_>,
        entries: &[usize],
        tasks: &[(usize, Option<ObjectiveWeights>)],
    ) -> Result<Option<Self>, RunnerError> {
        let canonical = Self::canonical(job, entries, tasks, true)?;
        let directory = directory.join(format!("job-{:016x}", stamp(&canonical)));
        if regular_bytes(&directory.join("identity.mpk"))?.is_none() {
            return Ok(None);
        }
        if !legacy_inputs_equivalent(job, entries) {
            eprintln!(
                "Validation retained the previous journal at {}. Its policy coordinates may differ under the current environment contract. Computing a new journal.",
                directory.display(),
            );
            return Ok(None);
        }
        let mut journal = Self::open_identity(&directory, &canonical)?;
        journal.historical_contract = true;
        Ok(Some(journal))
    }

    fn canonical(
        job: EvalJob<'_>,
        entries: &[usize],
        tasks: &[(usize, Option<ObjectiveWeights>)],
        historical: bool,
    ) -> Result<Vec<u8>, RunnerError> {
        let corpus = super::super::recovery_identity::corpus_identity(job.split)?;
        encode(&JournalIdentity {
            identity_revision: 1,
            result_revision: if historical {
                PREVIOUS_VERSION
            } else {
                VERSION
            },
            observation_layout: pleochroma_ai::env::OBS_LAYOUT_VERSION,
            policy_backend: job.backend,
            policy_math: POLICY_MATH,
            environment_math: environment_math(job),
            environment_contract: (!historical)
                .then_some(pleochroma_ai::env::ENVIRONMENT_CONTRACT_REVISION),
            teacher_math: if historical {
                "canonical-teacher-search-v2"
            } else {
                pleochroma_ai::env::TEACHER_SEARCH_RECOVERY_REVISION
            },
            network: job.net,
            entries,
            cases: tasks
                .iter()
                .map(|&(entry, weights)| {
                    references::identity_for_contract(job, entry, weights, historical)
                })
                .collect::<Result<_, _>>()?,
            corpus,
            fidelity: job.fidelity,
            seed: job.seed,
            algorithm: job.cfg.algo.name(),
            explore_std_bits: job.explore_std().map(f32::to_bits),
            noise_std_bits: job.passes.noise.then(|| job.cfg.explore_std.to_bits()),
            classical_budget: job.cfg.classical_budget,
            objective_sweep: IdentityBool(job.cfg.objective_sweep),
            sampled: job.passes.sampled,
            oracle: job.passes.oracle,
            noise: job.passes.noise,
        })
    }

    fn bridge_legacy(
        directory: &Path,
        canonical: &[u8],
        job: EvalJob<'_>,
        entries: &[usize],
        tasks: &[(usize, Option<ObjectiveWeights>)],
        original_inputs: Option<(&str, &str)>,
    ) -> Result<Option<Self>, RunnerError> {
        let migration_path = directory.join("semantic-identity.mpk");
        let previous_migration = regular_bytes(&migration_path)?;
        let Some(saved) = regular_bytes(&directory.join("identity.mpk"))? else {
            if previous_migration.is_some() {
                return Err(failure(
                    "open",
                    "migrated journal lost its original identity",
                ));
            }
            for item in fs::read_dir(directory).map_err(|error| failure("read directory", error))? {
                let item = item.map_err(|error| failure("inspect directory entry", error))?;
                if item.file_name().to_string_lossy().starts_with("case-") {
                    return Err(failure("open", "legacy records are missing their identity"));
                }
            }
            return Ok(None);
        };
        let saved_identity: LegacyIdentity<'_> = decode(&saved)?;
        saved_identity.network.validate()?;
        let historical = saved_identity.version == PREVIOUS_VERSION;
        if historical && !legacy_inputs_equivalent(job, entries) {
            eprintln!(
                "Validation retained the previous journal at {}. Its policy coordinates may differ under the current environment contract. Computing a new journal.",
                directory.display(),
            );
            return Ok(None);
        }
        let migration = if let Some(bytes) = previous_migration {
            let migration: LegacyMigration = decode(&bytes)?;
            if migration.original != saved
                || migration.canonical_stamp != stamp(&migration.canonical)
            {
                return Err(failure("open", "legacy migration provenance is corrupt"));
            }
            migration
        } else {
            let original_config = original_inputs.map(|(config, _)| config);
            let corpus = original_inputs.map_or_else(
                || job.split.recovery_identity(),
                |(_, corpus)| corpus.to_owned(),
            );
            let mut current = legacy_identity(job, entries, tasks, original_config, corpus);
            if historical {
                current.version = PREVIOUS_VERSION;
            }
            if encode(&current)? != saved {
                eprintln!(
                    "Validation retained the previous journal at {}. Its historical identity could not be verified against this job. Computing a new journal.",
                    directory.display(),
                );
                return Ok(None);
            }
            let migration = LegacyMigration {
                original: saved.clone(),
                canonical: canonical.to_vec(),
                canonical_stamp: stamp(canonical),
            };
            atomic_bytes(&migration_path, &encode(&migration)?)?;
            migration
        };
        if migration.canonical != canonical
            && (!historical || migration.canonical != Self::canonical(job, entries, tasks, true)?)
        {
            return Ok(None);
        }
        Ok(Some(Self {
            directory: directory.to_owned(),
            identity_stamp: stamp(&saved),
            reference_directory: Some(references::open_corpus(
                directory,
                saved_identity.corpus.as_bytes(),
            )?),
            legacy_references: true,
            historical_contract: historical,
        }))
    }

    fn open_identity(directory: &Path, identity: &[u8]) -> Result<Self, RunnerError> {
        ensure_directory(directory)?;
        let path = directory.join("identity.mpk");
        match regular_bytes(&path)? {
            Some(saved) if saved == identity => {}
            Some(_) => {
                return Err(failure(
                    "open",
                    "job identity/backend/math changed, old journal version, or corrupt identity; refusing completed-case reuse (use a fresh validation journal directory)",
                ));
            }
            None => {
                for entry in fs::read_dir(directory).map_err(|e| failure("read directory", e))? {
                    let entry = entry.map_err(|e| failure("inspect directory entry", e))?;
                    if !entry.file_name().to_string_lossy().starts_with("pending-") {
                        return Err(failure(
                            "open",
                            "journal identity is missing beside existing files",
                        ));
                    }
                }
                atomic_bytes(&path, identity)?;
                #[cfg(unix)]
                if let Some(parent) = directory.parent() {
                    sync_directory(parent)?;
                }
            }
        }
        Ok(Self {
            directory: directory.to_owned(),
            identity_stamp: stamp(identity),
            reference_directory: None,
            legacy_references: false,
            historical_contract: false,
        })
    }

    pub(super) fn case(
        &self,
        index: usize,
        entry: usize,
        weights: Option<ObjectiveWeights>,
    ) -> CaseJournal {
        CaseJournal {
            directory: self.directory.clone(),
            identity_stamp: self.identity_stamp,
            index,
            entry,
            weights: self.weights_key(weights),
            legacy: self.legacy_references,
        }
    }

    fn weights_key(&self, weights: Option<ObjectiveWeights>) -> String {
        if self.legacy_references {
            return format!("{weights:?}");
        }
        weights.map_or_else(
            || "sampled-context".to_owned(),
            |weights| {
                let (values, tone) = references::weights_identity(weights);
                values.into_iter().fold(tone.to_owned(), |mut key, bits| {
                    use std::fmt::Write as _;
                    let _ = write!(key, "-{bits:08x}");
                    key
                })
            },
        )
    }

    /// An exact model-independent case shared by validation iterations of this run.
    pub(super) fn reference_case(
        &self,
        job: EvalJob<'_>,
        entry: usize,
        weights: Option<ObjectiveWeights>,
    ) -> Result<CaseJournal, RunnerError> {
        let root = match &self.reference_directory {
            Some(directory) => directory.clone(),
            None => references::open_corpus(
                &self.directory,
                &encode(&super::super::recovery_identity::corpus_identity(
                    job.split,
                )?)?,
            )?,
        };
        let identity = if self.legacy_references {
            references::legacy_identity(job, entry, weights, self.historical_contract)?
        } else {
            references::identity_for_contract(job, entry, weights, self.historical_contract)?
        };
        let directory = root.join(format!("case-{:016x}", stamp(&identity)));
        // The hash is only a path discriminator. Exact identity bytes guard collisions.
        let salted = job.seed ^ (entry as u64).wrapping_mul(0x9E37_79B9);
        let resolved = weights.unwrap_or_else(|| super::draw_weights(job.cfg.objectives, salted));
        let mut reference = Self::open_identity(&directory, &identity)?;
        reference.legacy_references = self.legacy_references;
        reference.historical_contract = self.historical_contract;
        Ok(reference.case(0, entry, Some(resolved)))
    }

    pub(super) fn load(
        &self,
        index: usize,
        entry: usize,
        weights: Option<ObjectiveWeights>,
    ) -> Result<Option<DesignResult>, RunnerError> {
        let Some(bytes) = regular_bytes(&self.path(index))? else {
            return Ok(None);
        };
        let record: CaseRecord = decode(&bytes)?;
        if (record.version != VERSION
            && !(self.historical_contract && record.version == PREVIOUS_VERSION))
            || record.identity_stamp != self.identity_stamp
            || record.index != index
            || record.entry != entry
            || record.weights != self.weights_key(weights)
            || record.payload_stamp != stamp(&record.payload)
        {
            return Err(failure(
                "load case",
                format!("case {index} is incompatible or corrupt"),
            ));
        }
        decode(&record.payload).map(Some)
    }

    pub(super) fn save(
        &self,
        index: usize,
        entry: usize,
        weights: Option<ObjectiveWeights>,
        result: &DesignResult,
    ) -> Result<(), RunnerError> {
        let payload = encode(result)?;
        let record = CaseRecord {
            version: VERSION,
            identity_stamp: self.identity_stamp,
            index,
            entry,
            weights: self.weights_key(weights),
            payload_stamp: stamp(&payload),
            payload,
        };
        atomic_bytes(&self.path(index), &encode(&record)?)
    }

    fn path(&self, index: usize) -> PathBuf {
        self.directory.join(format!("case-{index:06}.mpk"))
    }
}

impl CaseJournal {
    pub(super) const fn legacy(&self) -> bool {
        self.legacy
    }

    pub(super) fn load<T: DeserializeOwned>(&self, part: &str) -> Result<Option<T>, RunnerError> {
        let path = self.path(part)?;
        let Some(bytes) = regular_bytes(&path)? else {
            return Ok(None);
        };
        let record: PartRecord = decode(&bytes)?;
        if record.version != PART_VERSION
            || record.identity_stamp != self.identity_stamp
            || record.index != self.index
            || record.entry != self.entry
            || record.weights != self.weights
            || record.part != part
            || record.payload_stamp != stamp(&record.payload)
        {
            return Err(failure(
                "load continuation",
                format!("case {} part {part} is incompatible or corrupt", self.index),
            ));
        }
        decode(&record.payload).map(Some)
    }

    pub(super) fn save<T: Serialize>(&self, part: &str, value: &T) -> Result<(), RunnerError> {
        let path = self.path(part)?;
        let payload = encode(value)?;
        let record = PartRecord {
            version: PART_VERSION,
            identity_stamp: self.identity_stamp,
            index: self.index,
            entry: self.entry,
            weights: self.weights.clone(),
            part: part.to_owned(),
            payload_stamp: stamp(&payload),
            payload,
        };
        atomic_bytes(&path, &encode(&record)?)
    }

    fn path(&self, part: &str) -> Result<PathBuf, RunnerError> {
        if part.is_empty()
            || part.len() > 96
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(failure(
                "continuation path",
                "invalid continuation part name",
            ));
        }
        Ok(self
            .directory
            .join(format!("case-{:06}.part-{part}.mpk", self.index)))
    }
}

/// Create directories without traversing an existing symlink/reparse point.
fn ensure_directory(path: &Path) -> Result<(), RunnerError> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        ensure_directory(parent)?;
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(failure("open", "journal path is not a regular directory")),
        Err(error) if error.kind() == ErrorKind::NotFound => match fs::create_dir(path) {
            Ok(()) => {
                #[cfg(unix)]
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    sync_directory(parent)?;
                }
                Ok(())
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                let metadata = fs::symlink_metadata(path)
                    .map_err(|e| failure("inspect created directory", e))?;
                if metadata.is_dir() && !metadata.file_type().is_symlink() {
                    Ok(())
                } else {
                    Err(failure("open", "journal path is not a regular directory"))
                }
            }
            Err(error) => Err(failure("create directory", error)),
        },
        Err(error) => Err(failure("inspect directory", error)),
    }
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>, RunnerError> {
    let mut bytes = Vec::new();
    value
        .serialize(&mut rmp_serde::Serializer::new(&mut bytes).with_struct_map())
        .map_err(|e| failure("encode", e))?;
    Ok(bytes)
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, RunnerError> {
    let mut cursor = Cursor::new(bytes);
    let value = T::deserialize(&mut rmp_serde::Deserializer::new(&mut cursor))
        .map_err(|e| failure("decode", e))?;
    if cursor.position() != bytes.len() as u64 {
        return Err(failure("decode", "unexpected trailing bytes"));
    }
    Ok(value)
}

fn regular_bytes(path: &Path) -> Result<Option<Vec<u8>>, RunnerError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => fs::read(path)
            .map(Some)
            .map_err(|e| failure("read payload", e)),
        Ok(_) => Err(failure(
            "read payload",
            "journal payload is not a regular file",
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failure("inspect payload", error)),
    }
}

fn atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), RunnerError> {
    use crate::cli_resume::native::file_id;

    let parent = path
        .parent()
        .ok_or_else(|| failure("save", "missing parent directory"))?;
    ensure_directory(parent)?;
    let parent_id = file_id(parent).map_err(|error| failure("inspect journal directory", error))?;
    let old = journal_file_id(path)?;
    let mut temporary = tempfile::Builder::new()
        .prefix("pending-")
        .tempfile_in(parent)
        .map_err(|e| failure("create temporary payload", e))?;
    temporary
        .write_all(bytes)
        .map_err(|e| failure("write payload", e))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|e| failure("sync payload", e))?;
    ensure_existing_directory(parent)?;
    if file_id(parent).map_err(|error| failure("inspect journal directory", error))? != parent_id
        || journal_file_id(path)? != old
    {
        return Err(failure(
            "save",
            "journal destination changed before publication",
        ));
    }
    temporary
        .persist(path)
        .map_err(|e| failure("publish payload", e.error))?;
    #[cfg(unix)]
    sync_directory(parent)?;
    Ok(())
}

fn ensure_existing_directory(path: &Path) -> Result<(), RunnerError> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        ensure_existing_directory(parent)?;
    }
    let metadata =
        fs::symlink_metadata(path).map_err(|error| failure("inspect directory", error))?;
    if !metadata.is_dir() {
        return Err(failure(
            "save",
            "journal ancestor is not a regular directory",
        ));
    }
    Ok(())
}

fn journal_file_id(path: &Path) -> Result<Option<crate::cli_resume::native::FileId>, RunnerError> {
    use crate::cli_resume::native::{check_single_link, file_id};

    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            check_single_link(path).map_err(|error| failure("inspect journal payload", error))?;
            file_id(path)
                .map(Some)
                .map_err(|error| failure("inspect journal payload", error))
        }
        Ok(_) => Err(failure("save", "journal payload is not a regular file")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failure("inspect destination", error)),
    }
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<(), RunnerError> {
    fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|e| failure("sync directory", e))
}

/// Detects accidental corruption; full job identity is compared byte-for-byte separately.
fn stamp(bytes: &[u8]) -> u64 {
    crate::hash::fnv1a64(bytes.iter().copied())
}

fn failure(operation: &str, error: impl std::fmt::Display) -> RunnerError {
    RunnerError::Data(format!("validation recovery {operation}: {error}"))
}

#[cfg(test)]
#[path = "runner_eval_recovery_tests.rs"]
mod tests;
