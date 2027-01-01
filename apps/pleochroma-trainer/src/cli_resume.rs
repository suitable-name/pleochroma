//! Committed run snapshots and a stable name for unattended restart.
//!
//! Payloads live in immutable generation directories. The small `latest.json` manifest is
//! replaced last, after every file is flushed. A crashed writer therefore never publishes
//! half a model with a different optimizer/replay state. Keep the latest two generations;
//! a damaged latest one falls back to the previous one.
//!
//! A resume restores the recorded configuration. Only the flags of [`validate_resume_flags`]
//! may change it, and each applied override is printed.

use std::{
    error::Error,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{
    cli_args::{CliArgs, build_config},
    cli_run_reporting::RunRecords,
    runner::{Algorithm, TrainingRunner},
};

#[path = "cli_resume_native.rs"]
pub mod native;
#[path = "cli_resume_outputs.rs"]
mod outputs;
#[path = "cli_resume_prepare.rs"]
mod preparation;
#[path = "cli_resume_stamps.rs"]
mod stamps;
#[path = "cli_resume_io.rs"]
mod storage;
#[cfg(test)]
#[path = "cli_resume_tests.rs"]
mod tests;

pub use outputs::{OutputPlan, Role};
pub use preparation::prepare;
#[cfg(test)]
use preparation::{open_session, resume_prefix};

pub type ResumeResult<T> = Result<T, Box<dyn Error>>;
const RESUME_SCHEMA: u32 = 1;

/// Work to perform after restoring the last completed training iteration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResumePhase {
    Training,
    ValidationPending,
    FinalEvaluationPending,
    Complete,
}

#[derive(Serialize, Deserialize)]
struct RunState {
    schema: u32,
    trainer_version: String,
    iteration: usize,
    phase: ResumePhase,
    args: CliArgs,
    database: Option<PathBuf>,
    records: RunRecords,
    #[serde(default)]
    identity: Option<RunIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct RunIdentity {
    original: outputs::Destination,
    owner: outputs::Destination,
    root_id: native::FileId,
    inputs: Vec<outputs::Input>,
}

/// Owns the run lock until the CLI exits, including during initialization/evaluation.
pub struct RecoverySession {
    prefix: PathBuf,
    root: PathBuf,
    manifest: PathBuf,
    database: Option<PathBuf>,
    restored: Option<PathBuf>,
    restored_iteration: Option<usize>,
    phase: ResumePhase,
    records: RunRecords,
    lock: File,
    identity: RunIdentity,
    plan: Arc<OutputPlan>,
}

impl RecoverySession {
    pub(super) const fn output_plan(&self) -> &Arc<OutputPlan> {
        &self.plan
    }

    pub(super) fn verify_inputs(&self) -> io::Result<()> {
        self.check_root()?;
        self.plan.verify_inputs()
    }

    fn check_root(&self) -> io::Result<()> {
        self.plan.verify_leases()?;
        preparation::check_root(&self.root, self.identity.root_id, &self.lock)
    }

    fn storage_guard<'a>(&'a self, root: &'a dyn Fn() -> io::Result<()>) -> storage::Guard<'a> {
        storage::Guard {
            plan: &self.plan,
            verify_root: root,
        }
    }

    pub(super) fn database_path(&self) -> Option<&Path> {
        self.database.as_deref()
    }

    pub(super) fn prefix(&self) -> &Path {
        &self.prefix
    }

    /// Mutable evaluation journal, separate from immutable training generations.
    pub(super) fn validation_directory(
        &self,
        iteration: usize,
        backend: &str,
    ) -> ResumeResult<PathBuf> {
        self.verify_inputs()?;
        // A physics or policy route change must not mix completed cases into an older journal,
        // so each route gets its own namespace and older directories are kept.
        let route = crate::runner::environment_route(backend);
        let directory = self.root.join(format!(
            "validation-v{}-{route}-{iteration:08}",
            crate::runner::EvalReport::REVISION
        ));
        preparation::check_journal(&directory)?;
        preparation::check_journal(&self.root.join("reference-cases-v1"))?;
        Ok(directory)
    }

    pub(super) const fn is_resumed(&self) -> bool {
        self.restored.is_some()
    }

    pub(super) const fn phase(&self) -> ResumePhase {
        self.phase
    }

    pub(super) fn take_records(&mut self) -> RunRecords {
        std::mem::take(&mut self.records)
    }

    pub(super) fn restore_runner(&self, runner: &mut TrainingRunner) -> ResumeResult<()> {
        self.verify_inputs()?;
        if let Some(directory) = &self.restored {
            let iteration = self
                .restored_iteration
                .ok_or("recovery session is missing its restored iteration")?;
            runner.restore_recovery_at(directory, Some(iteration))?;
        }
        Ok(())
    }

    /// Commits a synchronized iteration boundary, then advances the stable resume target.
    pub(super) fn save(
        &mut self,
        runner: &mut TrainingRunner,
        args: &CliArgs,
        records: &RunRecords,
        phase: ResumePhase,
    ) -> ResumeResult<()> {
        runner.sync_update()?;
        let iteration = runner.stats().iteration;
        self.verify_inputs()?;
        let pending = storage::begin(&self.root)?;
        runner.save_recovery(pending.path())?;
        runner.save_checkpoint(&pending.path().join("model.ckpt.json"))?;
        let state = RunState {
            schema: RESUME_SCHEMA,
            trainer_version: env!("CARGO_PKG_VERSION").to_owned(),
            iteration,
            phase,
            args: args.clone(),
            database: self.database.clone(),
            records: records.persisted(),
            identity: Some(self.identity.clone()),
        };
        let resume = storage::write_json_stamped(&pending.path().join("resume.json"), &state)?;
        storage::publish(
            &pending,
            &self.root,
            &self.manifest,
            iteration,
            Some(&resume),
            Some(&self.storage_guard(&|| self.check_root())),
        )?;
        self.phase = phase;
        Ok(())
    }
}

fn validate_state(state: &RunState) -> ResumeResult<()> {
    if state.schema != RESUME_SCHEMA {
        return Err(format!("unsupported recovery schema {}", state.schema).into());
    }
    if state.trainer_version != env!("CARGO_PKG_VERSION") {
        return Err(format!(
            "recovery belongs to trainer {}, this binary is {}; use the matching binary or --warm-start a weight checkpoint",
            state.trainer_version, env!("CARGO_PKG_VERSION")
        ).into());
    }
    if state.iteration > state.args.iterations {
        return Err("recovery iteration exceeds the recorded run length".into());
    }
    if state
        .records
        .history
        .last()
        .is_some_and(|point| point.iteration != state.iteration)
        || state
            .records
            .evaluations
            .iter()
            .any(|evaluation| evaluation.iteration > state.iteration)
    {
        return Err("saved telemetry and recovery iteration disagree".into());
    }
    validate_saved_args(&state.args)?;
    match state.phase {
        ResumePhase::Complete | ResumePhase::FinalEvaluationPending
            if state.iteration != state.args.iterations =>
        {
            return Err("final recovery phase precedes the end of training".into());
        }
        ResumePhase::FinalEvaluationPending if !state.args.eval_test => {
            return Err("pending test evaluation was not enabled in the saved run".into());
        }
        ResumePhase::ValidationPending
            if state.iteration == 0
                || !(state.iteration.is_multiple_of(state.args.validation_every)
                    || state.iteration == state.args.iterations) =>
        {
            return Err("pending validation does not match the saved schedule".into());
        }
        _ => {}
    }
    Ok(())
}

/// The flags a resume may add to `--resume <run>`, in command-line order: the device, the save
/// cadence, the imitation learning rate and gradient clip (the recovery configuration identity
/// ignores both) and `--relabel`. Every other training flag is refused.
fn validate_resume_flags(raw: &[String]) -> ResumeResult<Vec<&'static str>> {
    let mut given = Vec::new();
    let mut index = 0;
    while index < raw.len() {
        let (flag, width) = match raw[index].as_str() {
            "--resume" | "--recover-generation" | "--fork-stats" | "--fork-weights" => (None, 2),
            "--no-update-check" => (None, 1),
            "--relabel" => (Some("--relabel"), 1),
            "--device" => (Some("--device"), 2),
            "--save-every" => (Some("--save-every"), 2),
            "--imitation-lr" => (Some("--imitation-lr"), 2),
            "--max-grad-norm" => (Some("--max-grad-norm"), 2),
            "--lr" => return Err(
                "--lr is the PPO learning rate, which a recovered run restores with its optimizer state; an imitation run takes --imitation-lr on resume. Use --warm-start to start a new configuration from weights.".into()
            ),
            other => return Err(format!(
                "{other} cannot override a recovered run; with --resume <run> only --device, --save-every, --imitation-lr, --max-grad-norm and --relabel may be given. Use --warm-start to start a new configuration from weights."
            ).into()),
        };
        if let Some(flag) = flag
            && !given.contains(&flag)
        {
            given.push(flag);
        }
        index += width;
    }
    Ok(given)
}

/// Applies the resume flags of [`validate_resume_flags`] from `given` (the parsed command line)
/// to the restored `args`, before the run configuration is built from them. Returns one line
/// per applied override with the value before and after.
fn apply_resume_overrides(
    args: &mut CliArgs,
    given: &CliArgs,
    flags: &[&str],
) -> ResumeResult<Vec<String>> {
    let before = build_config(args);
    let save_every = args.save_every;
    for &flag in flags {
        match flag {
            "--imitation-lr" | "--max-grad-norm" if args.algo != Algorithm::Imitation => {
                return Err(format!(
                    "{flag} applies to --algo imitation; this run trains ppo, whose optimizer settings are restored with its state. Use --warm-start to start a new configuration from weights."
                )
                .into());
            }
            "--device" => args.device = given.device,
            "--relabel" => args.relabel = true,
            "--save-every" => args.save_every = given.save_every,
            "--imitation-lr" => args.imitation_lr = given.imitation_lr,
            "--max-grad-norm" => args.max_grad_norm = given.max_grad_norm,
            _ => {}
        }
    }
    let after = build_config(args);
    Ok(flags
        .iter()
        .filter_map(|&flag| {
            let change = match flag {
                "--device" => format!("{:?} -> {:?}", before.device, after.device),
                "--relabel" => {
                    "a changed environment backend relabels the replay instead of refusing the resume"
                        .to_owned()
                }
                "--save-every" => format!("every {save_every} -> every {} iterations", args.save_every),
                "--imitation-lr" => format!(
                    "peak learning rate {:e} -> {:e}",
                    before.imitation.learning_rate, after.imitation.learning_rate
                ),
                "--max-grad-norm" => format!(
                    "gradient-norm clip {} -> {}",
                    before.imitation.max_grad_norm, after.imitation.max_grad_norm
                ),
                _ => return None,
            };
            Some(format!("resume override {flag}: {change}"))
        })
        .collect())
}

/// Deserialized settings bypass the CLI parser, so check its bounds again before allocating.
fn validate_saved_args(args: &CliArgs) -> ResumeResult<()> {
    args.validate()?;
    for (name, value, minimum, maximum) in [
        ("iterations", Some(args.iterations), 1, usize::MAX),
        ("workers", Some(args.workers), 1, crate::runner::MAX_WORKERS),
        ("batch-size", Some(args.batch_size), 16, 4096),
        ("mini-batch", args.mini_batch, 8, 1024),
        ("epochs", args.epochs, 1, 16),
        ("updates-per-round", args.updates_per_round, 0, 100_000),
        ("validation-designs", Some(args.validation_designs), 1, 64),
        ("validation-every", Some(args.validation_every), 1, 1000),
        ("label-every", args.label_every, 0, 64),
        ("label-capacity", args.label_capacity, 1, 1_000_000),
        ("label-memory-mib", args.label_memory_mib, 1, 1_048_576),
        ("max-rejected-steps", args.max_rejected_steps, 0, 100_000),
        (
            "max-tiers",
            Some(args.max_tiers),
            1,
            pleochroma_ai::training::MAX_TIERS_LIMIT,
        ),
        ("save-every", Some(args.save_every), 0, 1_000_000),
        ("classical-baseline", args.classical_budget, 1, 4096),
    ] {
        if value.is_some_and(|value| !(minimum..=maximum).contains(&value)) {
            return Err(format!("saved {name} is outside {minimum}..={maximum}").into());
        }
    }
    let config = crate::cli_args::build_config(args);
    config.ppo.validate()?;
    config.imitation.validate()?;
    for (name, value) in [
        ("step limit", config.max_step_deg),
        ("probe size", config.label_h_deg),
    ] {
        if value.is_some_and(|value| !value.is_finite() || value <= 0.0) {
            return Err(format!("saved {name} must be finite and positive").into());
        }
    }
    if !config.explore_std.is_finite()
        || config.explore_std < 0.0
        || !(0.0..=1.0).contains(&config.same_material_frac)
        || !(0.0..=1.0).contains(&config.full_fidelity_frac)
        || config.line_search.is_empty()
        || config
            .line_search
            .iter()
            .any(|scale| !scale.is_finite() || *scale <= 0.0)
    {
        return Err("saved exploration, sampling fraction or line search is invalid".into());
    }
    Ok(())
}
