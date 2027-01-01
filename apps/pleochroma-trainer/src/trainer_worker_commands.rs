//! The commands of the training worker: how each [`TrainerCommand`] changes the run and which
//! events answers it, plus the loading of the design library.
//!
//! A child module of `trainer_worker.rs`, so it sees the worker's private state.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::Instant,
};

use pleochroma_ai::model::{ModelTier, TrainingMode};

use super::{
    DatabaseOutcome, Flow, QueuedCommand, RunRequest, TrainerCommand, Worker, WorkerSignal,
    runner::{Algorithm, CUDA_LABEL, DeviceChoice, GPU_LABEL, Hyperparams, RunConfig},
    transactions::{StagedDatabase, publish_database},
};
use crate::{
    dataset::{
        DEFAULT_MAX_TIERS_CAP, DEFAULT_SPLIT_SEED, DatasetSplit, find_db_path, load_db_designs_from,
    },
    ui_state::{DatasetInfo, DesignSplit, WorkerEvent, design_infos},
};

/// Longest list of skipped designs written to the log individually.
const SKIPPED_LOGGED: usize = 5;
/// Configuration commands remembered while no data set is loaded.
const PENDING_CAP: usize = 64;
/// The reason given to a file command that arrives before any data set loaded.
const NO_DATASET: &str = "no data set is loaded";

/// The status line written when a data set is announced. `sizes` is workers, rollout steps,
/// mini-batch size and epochs. An imitation run with `updates_per_round > 0` trains that many
/// mini-batches per round and names no epochs (they only apply when it is 0).
pub(super) fn algorithm_status(
    algo: Algorithm,
    sizes: [usize; 4],
    updates_per_round: usize,
    device: &str,
) -> String {
    let [workers, rollout, mini_batch, epochs] = sizes;
    let training = if algo == Algorithm::Imitation && updates_per_round > 0 {
        format!("{updates_per_round} updates per round")
    } else {
        format!("{epochs} epochs")
    };
    format!(
        "Algorithm {algo} | pool: {workers} parallel envs | rollout {rollout} | \
         mini-batch {mini_batch} | {training} | {device}"
    )
}

/// A design library read and split, ready to build a run on.
pub(super) struct Loaded {
    pub(super) info: DatasetInfo,
    pub(super) split: DatasetSplit,
}

/// Where the worker gets a data set from; production reads the database, tests use a fixture.
pub(super) type DatasetLoader = fn(Option<PathBuf>) -> Result<Loaded, String>;

/// The path as an absolute, display-ready string (no symlink resolution, no `\\?\` prefix).
pub(super) fn absolute_text(path: &Path) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

/// Reads the design library at `path` (`None` = the default lookup) and splits it.
pub(super) fn load_dataset(path: Option<PathBuf>) -> Result<Loaded, String> {
    let path = match path {
        Some(path) => path,
        None => find_db_path().map_err(|e| e.to_string())?,
    };
    let records = load_db_designs_from(&path).map_err(|e| e.to_string())?;
    let split = DatasetSplit::from_records(&records, DEFAULT_SPLIT_SEED, DEFAULT_MAX_TIERS_CAP)
        .map_err(|e| format!("cannot build the data set: {e}"))?;
    let info = DatasetInfo {
        db_path: absolute_text(&path),
        designs: design_infos(&records, &split),
        train: split.train.len(),
        val: split.val.len(),
        test: split.test.len(),
    };
    Ok(Loaded { info, split })
}

/// Loads the first data set and builds the worker on it. On failure the error goes to the log
/// and into [`WorkerEvent::Dataset`], and the caller keeps waiting for a database.
pub(super) fn open_worker<'a>(
    path: Option<PathBuf>,
    events: &'a Sender<WorkerEvent>,
    signal: &'a WorkerSignal,
    loader: DatasetLoader,
    config: &RunConfig,
    request: Option<RunRequest>,
) -> Option<Worker<'a>> {
    let _ = events.send(WorkerEvent::Busy(Some("Loading the data set…".to_owned())));
    let built = loader(path).and_then(|loaded| {
        let staged = StagedDatabase::build(config, loaded, signal)?;
        if request.is_some() {
            publish_database(signal, &staged.info.db_path)?;
        }
        Ok(staged)
    });
    let worker = match built {
        Ok(staged) => {
            let mut worker = Worker {
                runner: staged.runner,
                events,
                signal,
                active: false,
                admission_epoch: 0,
                database_path: PathBuf::from(&staged.info.db_path),
                database_pending: None,
                checkpoint_pending: None,
                close_saved: false,
                loader,
                step_once: None,
                selected_entry: staged.selected.map(|(_, entry)| entry),
                designs: staged.info.designs.clone(),
                steps_per_sec: 0.0,
                history: Vec::new(),
                published_updates: 0,
                logs: Vec::new(),
                weights_dirty: false,
                run_generation: super::next_run_generation(),
            };
            worker.announce_dataset(staged.info, staged.selected, request);
            Some(worker)
        }
        Err(reason) => {
            let _ = events.send(WorkerEvent::log(
                "ERROR",
                format!("Could not load the data set: {reason}"),
            ));
            let event = if let Some(request) = request {
                WorkerEvent::Database {
                    request,
                    result: Err(reason),
                }
            } else {
                WorkerEvent::Dataset(Err(reason))
            };
            let _ = events.send(event);
            None
        }
    };
    let _ = events.send(WorkerEvent::Busy(None));
    worker
}

/// Handles a command that arrives while no data set is loaded: a start is refused with one
/// error, file commands are answered with a failure, configuration commands wait in `pending`
/// for the data set, the rest is ignored with a warning.
pub(super) fn defer_without_dataset(
    queued: QueuedCommand,
    pending: &mut Vec<QueuedCommand>,
    events: &Sender<WorkerEvent>,
) {
    let log = |level: &str, text: String| {
        let _ = events.send(WorkerEvent::log(level, text));
    };
    let command = queued.command;
    match command {
        TrainerCommand::Start | TrainerCommand::StepOnce | TrainerCommand::Pause => {
            log(
                "ERROR",
                "Cannot train: no data set is loaded. Choose a database first.".to_owned(),
            );
            let _ = events.send(WorkerEvent::RunControlAcknowledged(queued.serial));
        }
        TrainerCommand::SwitchMode(_)
        | TrainerCommand::SwitchTier(_)
        | TrainerCommand::SetTargetMaterial(_)
        | TrainerCommand::ToggleCorpusMode
        | TrainerCommand::ToggleSpectrumMode
        | TrainerCommand::SetHyperparams { .. } => {
            if pending.len() < PENDING_CAP {
                pending.push(QueuedCommand { command, ..queued });
            }
        }
        TrainerCommand::SaveWeights { .. } => {
            let _ = events.send(WorkerEvent::WeightsSaved(Err(NO_DATASET.to_owned())));
        }
        TrainerCommand::PrepareWeights { request, .. } => {
            let _ = events.send(WorkerEvent::WeightsPrepared {
                request,
                result: Err(NO_DATASET.into()),
            });
        }
        TrainerCommand::ResolveWeights {
            request,
            load: true,
        } => {
            let _ = events.send(WorkerEvent::WeightsLoaded {
                request,
                result: Err(NO_DATASET.into()),
            });
        }
        TrainerCommand::ExportStats(_) => {
            let _ = events.send(WorkerEvent::StatsExported(Err(NO_DATASET.to_owned())));
        }
        TrainerCommand::Reset
        | TrainerCommand::SelectDbDesign(_)
        | TrainerCommand::ToggleDevice => log(
            "WARN",
            format!("Ignored {command:?}: no data set is loaded"),
        ),
        TrainerCommand::PrepareDatabase { request, .. }
        | TrainerCommand::ResolveDatabase { request, .. } => {
            let _ = events.send(WorkerEvent::Database {
                request,
                result: Err(NO_DATASET.into()),
            });
        }
        TrainerCommand::SaveAndClose { request, .. } => {
            let _ = events.send(WorkerEvent::CloseSaved {
                request,
                result: Err(NO_DATASET.into()),
            });
        }
        TrainerCommand::Shutdown | TrainerCommand::ResolveWeights { load: false, .. } => {}
    }
}

const fn mode_from_index(index: usize) -> Option<TrainingMode> {
    match index {
        0 => Some(TrainingMode::Optimizer),
        1 => Some(TrainingMode::Retarget),
        _ => None,
    }
}

const REBUILD: &str = "Rebuilding the environments…";

impl Worker<'_> {
    pub(super) fn handle(&mut self, queued: QueuedCommand) -> Flow {
        let QueuedCommand {
            command,
            epoch,
            serial,
        } = queued;
        if self.signal.is_shutdown() || matches!(command, TrainerCommand::Shutdown) {
            return Flow::Stop;
        }
        if self.transaction_blocks(&command, serial) {
            return Flow::Continue;
        }
        match command {
            TrainerCommand::Start | TrainerCommand::Pause | TrainerCommand::StepOnce => {
                self.run_control(&command, epoch, serial);
            }
            TrainerCommand::Reset => self.busy(REBUILD, Self::reset),
            TrainerCommand::SaveWeights { request, path } => {
                if request.generation == Some(self.run_generation) {
                    self.busy("Saving weights…", |w| w.save_weights(&path));
                } else {
                    let _ = self.events.send(WorkerEvent::WeightsSaved(Err(
                        "The run changed while the save file was being chosen.".into(),
                    )));
                }
            }
            TrainerCommand::PrepareWeights { request, path } => {
                self.busy("Checking checkpoint…", |worker| {
                    worker.prepare_weights(request, path);
                });
            }
            TrainerCommand::ResolveWeights { request, load } => self.resolve_weights(request, load),
            TrainerCommand::ExportStats(path) => {
                self.busy("Exporting the run…", |w| w.export_stats(&path));
            }
            TrainerCommand::SwitchMode(index) => {
                self.busy(REBUILD, |w| w.switch_mode(index));
            }
            TrainerCommand::SelectDbDesign(index) => self.select_db_design(index),
            TrainerCommand::ToggleDevice => {
                self.busy("Switching the compute device…", Self::toggle_device);
            }
            TrainerCommand::SetTargetMaterial(name) => {
                self.busy(REBUILD, |w| w.set_target_material(&name));
            }
            TrainerCommand::ToggleCorpusMode => self.busy(REBUILD, Self::toggle_corpus_mode),
            TrainerCommand::ToggleSpectrumMode => self.busy(REBUILD, Self::toggle_spectrum_mode),
            TrainerCommand::SwitchTier(text) => {
                self.busy(format!("Switching to size {text}…"), |w| {
                    w.switch_tier(&text);
                });
            }
            TrainerCommand::SetHyperparams {
                workers,
                rollout_size,
                mini_batch,
                ppo_epochs,
                updates_per_round,
                learning_rate,
                clip_epsilon,
                gae_lambda,
            } => {
                let hp = Hyperparams {
                    workers,
                    rollout_size,
                    mini_batch,
                    ppo_epochs,
                    learning_rate,
                    clip_epsilon,
                    gae_lambda,
                };
                if workers.min(rollout_size) == self.runner.config().effective_workers() {
                    self.set_hyperparams(&hp, updates_per_round);
                } else {
                    self.busy(REBUILD, |w| w.set_hyperparams(&hp, updates_per_round));
                }
            }
            TrainerCommand::PrepareDatabase { request, path } => {
                self.prepare_database(request, path, epoch);
            }
            TrainerCommand::ResolveDatabase { request, decision } => {
                self.resolve_database(request, decision);
            }
            TrainerCommand::SaveAndClose { request, path } => {
                self.save_and_close(request, &path);
            }
            TrainerCommand::Shutdown => return Flow::Stop,
        }
        Flow::Continue
    }

    /// Tells the UI about the data set the runner was just built on: the `Dataset` event, the log
    /// lines, the first design as the selected one, the first snapshot and the backend.
    pub(super) fn announce_dataset(
        &mut self,
        info: DatasetInfo,
        selected: Option<(usize, usize)>,
        request: Option<RunRequest>,
    ) {
        let (train, val, test) = (info.train, info.val, info.test);
        let db_path = info.db_path.clone();
        let initial = if request.is_none() {
            let _ = self.events.send(WorkerEvent::Dataset(Ok(info)));
            None
        } else {
            Some(info)
        };

        let split = self.runner.split();
        let max_tiers = split.max_tiers;
        let skipped = split.skipped.clone();
        let coverage = split.coverage();
        self.log("DB", format!(
            "Corpus: {} ASC / {} native, {} families, {} with relations, {} with dimensional targets, {} concave",
            coverage.asc, coverage.native, coverage.geometric_families, coverage.relations,
            coverage.dimensional_targets, coverage.concave,
        ));
        for note in coverage.analytical_scope_notes {
            self.log("WARN", note);
        }
        self.log(
            "DB",
            format!(
                "Data set {db_path}: {train} train / {val} val / {test} test designs, padded to \
                 {max_tiers} tiers"
            ),
        );
        if val == 0 {
            self.log(
                "WARN",
                "validation split is empty: no validation will run and no generalization gap is reported",
            );
        }
        if !skipped.is_empty() {
            self.log(
                "WARN",
                format!("{} designs were skipped at load time", skipped.len()),
            );
            for s in skipped.iter().take(SKIPPED_LOGGED) {
                self.log("WARN", format!("skipped '{}': {}", s.title, s.reason));
            }
        }
        let hp = self.runner.hyperparams();
        let status = algorithm_status(
            self.runner.config().algo,
            [hp.workers, hp.rollout_size, hp.mini_batch, hp.ppo_epochs],
            self.runner.config().imitation.updates_per_round,
            self.runner.device_label(),
        );
        self.log("DB", status);
        self.flush_warnings();
        let label = self.runner.device_label().to_owned();
        if let (Some(request), Some(info)) = (request, initial) {
            self.database_reply(
                request,
                Ok(DatabaseOutcome::Replaced {
                    info,
                    snapshot: Box::new(self.snapshot()),
                    selected: selected.map(|(index, _)| index),
                    device: label,
                }),
            );
        } else {
            if let Some((index, entry)) = selected {
                self.announce_selection(index, entry);
            }
            self.send_snapshot();
            let _ = self.events.send(WorkerEvent::DeviceChanged(Ok(label)));
        }
    }

    /// A failed iteration pauses training and leaves the run inconsistent (half-stepped
    /// episodes, an update thread that may hold steps the installed weights never received).
    /// The GUI keeps no recovery bundle, so starting again re-synchronises instead: fresh
    /// environments, both trainers reloaded from the installed weights (the optimizer moments
    /// start over); statistics and labels stay. Returns whether training may start.
    pub(super) fn resync_if_failed(&mut self) -> bool {
        if !self.runner.needs_resync() {
            return true;
        }
        let resynced = self.busy(REBUILD, |w| w.runner.resync_after_failure());
        let ready = match resynced {
            Ok(()) => {
                self.log(
                    "RECOVER",
                    "Recovered from the failed iteration: environments rebuilt and the trainer \
                     reloaded with the last installed weights (optimizer moments restarted); \
                     statistics and labels kept",
                );
                true
            }
            Err(e) => {
                self.report_error("Cannot resume after the failed iteration", &e);
                false
            }
        };
        self.flush_warnings();
        ready
    }

    fn reset(&mut self) {
        self.active = false;
        if self.runner.has_pending_update() {
            if let Err(error) = self.runner.drain_update() {
                self.log(
                    "WARN",
                    format!("The previous update failed before reset: {error}"),
                );
            }
            self.publish_updates();
        }
        match self.runner.reset() {
            Ok(()) => {
                self.restart_bookkeeping();
                self.log("RESET", "Environments and statistics reset; weights kept");
            }
            Err(e) => self.report_error("Reset failed", &e),
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    fn save_weights(&mut self, path: &Path) {
        // An imitation update may still be training; the checkpoint includes it.
        let started = Instant::now();
        let outcome = self
            .runner
            .sync_update()
            .map_err(|error| error.to_string())
            .and_then(|()| self.write_checkpoint(path))
            .map(|()| absolute_text(path));
        self.runner
            .observe_external(crate::stats::observations::Phase::Save, started);
        self.publish_updates();
        match &outcome {
            Ok(saved) => {
                self.weights_dirty = false;
                self.log("CHECKPOINT", format!("Saved weights checkpoint to {saved}"));
            }
            Err(e) => self.log(
                "ERROR",
                format!("Failed to save weights to {}: {e}", path.display()),
            ),
        }
        let _ = self.events.send(WorkerEvent::WeightsSaved(outcome));
        self.send_snapshot();
    }

    fn export_stats(&mut self, path: &Path) {
        let stats = self.runner.export_stats(&self.history, &self.logs);
        let outcome = stats
            .save_to_path(path)
            .map(|()| absolute_text(path))
            .map_err(|e| e.to_string());
        match &outcome {
            Ok(saved) => self.log("EXPORT", format!("Saved training telemetry to {saved}")),
            Err(e) => self.log(
                "ERROR",
                format!("Failed to export stats to {}: {e}", path.display()),
            ),
        }
        let _ = self.events.send(WorkerEvent::StatsExported(outcome));
    }

    fn select_db_design(&mut self, index: usize) {
        match self.runner.select_record(index) {
            Ok(entry) => {
                self.selected_entry = Some(entry);
                self.announce_selection(index, entry);
            }
            Err(e) => {
                self.log("WARN", format!("Cannot select design #{index}: {e}"));
            }
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    fn announce_selection(&mut self, index: usize, entry: usize) {
        let selected = &self.runner.split().entries[entry];
        let (title, tier_count) = (selected.title.clone(), selected.design.tiers.len());
        self.log("INSPECTOR", format!("Inspecting {title}"));
        let split = DesignSplit::for_entry(self.runner.split(), entry);
        let _ = self.events.send(WorkerEvent::DesignSelected {
            index,
            title,
            tier_count,
            split,
        });
    }

    fn set_target_material(&mut self, name: &str) {
        match self.runner.set_fixed_target(name) {
            Ok(()) => self.log("MATERIAL", format!("Target material set to {name}")),
            Err(e) => self.log("WARN", format!("Target material not changed: {e}")),
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    fn toggle_corpus_mode(&mut self) {
        let on = !self.runner.config().corpus_mode;
        match self.runner.set_corpus_mode(on) {
            Ok(()) if on => self.log(
                "CONFIG",
                "Full corpus: workers cycle through the train split",
            ),
            Ok(()) => {
                let focus = &self.runner.split().entries[self.runner.training_focus()].title;
                self.log("CONFIG", format!("Single stone focus: {focus}"));
            }
            Err(e) => self.report_error("Mode change failed", &e),
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    fn toggle_spectrum_mode(&mut self) {
        let on = !self.runner.config().universal_spectrum;
        match self.runner.set_universal_spectrum(on) {
            Ok(()) => self.log(
                "CONFIG",
                if on {
                    format!(
                        "Universal spectrum: targets sampled from {}",
                        crate::ui_state::spectrum_text()
                    )
                } else {
                    "Fixed target material".to_owned()
                },
            ),
            Err(e) => self.report_error("Mode change failed", &e),
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    fn set_hyperparams(&mut self, hp: &Hyperparams, updates_per_round: usize) {
        let result = self
            .runner
            .set_hyperparams_with_updates(hp, Some(updates_per_round));
        match &result {
            Ok(()) => self.log(
                "CONFIG",
                format!("Hyperparameters applied: {hp:?}, updates per round {updates_per_round}"),
            ),
            Err(e) => self.log("WARN", format!("Hyperparameters refused: {e}")),
        }
        let _ = self.events.send(WorkerEvent::hyperparams_outcome(&result));
        self.flush_warnings();
        self.send_snapshot();
    }

    fn switch_mode(&mut self, index: usize) {
        let Some(mode) = mode_from_index(index) else {
            self.log("WARN", format!("Unknown model mode {index}"));
            return;
        };
        if self.runner.has_pending_update() {
            if let Err(error) = self.runner.drain_update() {
                self.log(
                    "WARN",
                    format!("The previous update failed before the mode switch: {error}"),
                );
            }
            self.publish_updates();
        }
        match self.runner.set_mode(mode) {
            Ok(()) => {
                self.restart_bookkeeping();
                self.log(
                    "MODE",
                    format!("Switched to the {mode} model; statistics restarted, weights kept"),
                );
            }
            Err(e) => self.report_error("Mode switch failed", &e),
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    fn switch_tier(&mut self, text: &str) {
        let Some(tier) = ModelTier::from_str_loose(text) else {
            self.log("WARN", format!("Unknown model tier '{text}'"));
            return;
        };
        match self.runner.set_tier(tier) {
            Ok(()) => {
                self.restart_bookkeeping();
                // The model is initialised from the seed again: nothing is left to save.
                self.weights_dirty = false;
                self.log(
                    "MODEL",
                    format!(
                        "Model re-initialised as size {} (~{} params); statistics restarted",
                        tier.code_str(),
                        tier.param_count_approx()
                    ),
                );
            }
            Err(e) => self.report_error("Tier switch failed", &e),
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    fn toggle_device(&mut self) {
        // The GUI switch covers CPU and WGPU only, by design. CUDA counts as a GPU here, so
        // toggling from CUDA selects CPU; the CLI offers CUDA as a separate opt-in.
        let current = self.runner.device_label();
        let target = if current == GPU_LABEL || current == CUDA_LABEL {
            DeviceChoice::Cpu
        } else {
            DeviceChoice::Gpu
        };
        match self.runner.set_device(target) {
            Ok(label) => {
                self.invalidate_checkpoint();
                self.log(
                    "DEVICE",
                    format!("Backend is now {label}; optimizer state restarted"),
                );
                let _ = self
                    .events
                    .send(WorkerEvent::DeviceChanged(Ok(label.to_owned())));
            }
            Err(e) => {
                let current = self.runner.device_label();
                self.log(
                    "ERROR",
                    format!("Backend switch failed, staying on {current}: {e}"),
                );
                let _ = self
                    .events
                    .send(WorkerEvent::DeviceChanged(Err(e.to_string())));
            }
        }
        self.flush_warnings();
    }
}
