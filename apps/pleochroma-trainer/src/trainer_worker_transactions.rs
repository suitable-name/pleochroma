//! Run-bound file transactions and acknowledgements from the worker boundary.

use std::path::{Path, PathBuf};

use super::{
    DatabaseDecision, DatabaseOutcome, RunRequest, TrainerCommand, Worker, WorkerEvent,
    WorkerSignal,
    commands::{Loaded, absolute_text},
    runner::{RunConfig, TrainingRunner},
};
use crate::ui_state::DatasetInfo;

pub(super) struct StagedDatabase {
    pub(super) info: DatasetInfo,
    pub(super) runner: TrainingRunner,
    pub(super) selected: Option<(usize, usize)>,
}

pub(super) fn publish_database(signal: &WorkerSignal, path: &str) -> Result<(), String> {
    check_shutdown(signal)?;
    if let Some(settings) = &signal.settings {
        settings
            .replace_database(path)
            .map_err(|error| format!("Could not remember the new library: {error}"))?;
    }
    Ok(())
}

fn check_shutdown(signal: &WorkerSignal) -> Result<(), String> {
    if signal.is_shutdown() {
        Err("The worker is stopping.".into())
    } else {
        Ok(())
    }
}

impl StagedDatabase {
    pub(super) fn build(
        config: &RunConfig,
        loaded: Loaded,
        signal: &WorkerSignal,
    ) -> Result<Self, String> {
        check_shutdown(signal)?;
        let runner = TrainingRunner::new_scoped(config.clone(), loaded.split, signal.new_scope())
            .map_err(|error| format!("Cannot start the new run: {error}"))?;
        check_shutdown(signal)?;
        let focus = runner.training_focus();
        let selected = runner
            .split()
            .by_record
            .iter()
            .position(|entry| *entry == Some(focus))
            .map(|record| (record, focus));
        check_shutdown(signal)?;
        Ok(Self {
            info: loaded.info,
            runner,
            selected,
        })
    }
}

impl Worker<'_> {
    pub(super) fn acknowledge_control(&self, serial: u64) {
        self.send_snapshot();
        let _ = self
            .events
            .send(WorkerEvent::RunControlAcknowledged(serial));
    }

    fn settle_step(&mut self) {
        if let Some(serial) = self.step_once.take() {
            self.acknowledge_control(serial);
        }
    }

    pub(super) fn quiesce(&mut self) -> Result<(), String> {
        self.active = false;
        self.settle_step();
        self.busy("Finishing the current update…", |worker| {
            let result = worker
                .runner
                .drain_update()
                .map_err(|error| error.to_string());
            worker.publish_updates();
            result
        })
    }

    pub(super) fn run_control(&mut self, command: &TrainerCommand, epoch: u64, serial: u64) {
        match command {
            TrainerCommand::Pause => {
                match self.quiesce() {
                    Ok(()) => self.log("INFO", "Training paused"),
                    Err(error) => self.log(
                        "ERROR",
                        format!("Training paused after an update failure: {error}"),
                    ),
                }
                self.flush_warnings();
            }
            TrainerCommand::Start | TrainerCommand::StepOnce => {
                if self.signal.admits(epoch) && self.resync_if_failed() && self.signal.admits(epoch)
                {
                    self.admission_epoch = epoch;
                    if matches!(command, TrainerCommand::StepOnce) {
                        self.active = false;
                        self.step_once = Some(serial);
                        return;
                    }
                    self.active = true;
                    self.log("INFO", "Training started");
                }
            }
            _ => {}
        }
        self.acknowledge_control(serial);
    }

    pub(super) fn transaction_blocks(&self, command: &TrainerCommand, serial: u64) -> bool {
        if self.database_pending.is_none() && !self.close_saved {
            return false;
        }
        let reason = "Another file operation must finish first.";
        match command {
            TrainerCommand::ResolveDatabase { .. } if !self.close_saved => return false,
            TrainerCommand::PrepareDatabase { request, .. }
            | TrainerCommand::ResolveDatabase { request, .. } => {
                self.database_reply(*request, Err(reason.into()));
            }
            TrainerCommand::SaveAndClose { request, .. } => {
                let _ = self.events.send(WorkerEvent::CloseSaved {
                    request: *request,
                    result: Err(reason.into()),
                });
            }
            TrainerCommand::PrepareWeights { request, .. } => {
                let _ = self.events.send(WorkerEvent::WeightsPrepared {
                    request: *request,
                    result: Err(reason.into()),
                });
            }
            TrainerCommand::ResolveWeights {
                request,
                load: true,
            } => {
                let _ = self.events.send(WorkerEvent::WeightsLoaded {
                    request: *request,
                    result: Err(reason.into()),
                });
            }
            TrainerCommand::ResolveWeights { load: false, .. } => return false,
            TrainerCommand::Start | TrainerCommand::StepOnce | TrainerCommand::Pause => {
                self.acknowledge_control(serial);
            }
            _ => {
                let _ = self.events.send(WorkerEvent::log("WARN", reason));
            }
        }
        true
    }

    pub(super) fn database_reply(
        &self,
        request: RunRequest,
        result: Result<DatabaseOutcome, String>,
    ) {
        let _ = self.events.send(WorkerEvent::Database { request, result });
    }

    pub(super) fn prepare_database(&mut self, request: RunRequest, path: PathBuf, epoch: u64) {
        if request.generation != Some(self.run_generation) {
            self.publish_updates();
            self.database_reply(
                request,
                Err("The run changed while the database was being chosen.".into()),
            );
            self.admission_epoch = epoch;
            self.send_snapshot();
            return;
        }
        if same_database(&self.database_path, &path) {
            self.publish_updates();
            self.database_reply(request, Ok(DatabaseOutcome::Unchanged));
            self.send_snapshot();
            return;
        }
        self.invalidate_checkpoint();
        match self.quiesce() {
            Err(error) => self.database_reply(request, Err(error)),
            Ok(()) if self.weights_dirty => {
                self.database_pending = Some((request, path));
                self.database_reply(request, Ok(DatabaseOutcome::NeedsDecision));
            }
            Ok(()) => self.replace_database(request, path, None),
        }
        self.flush_warnings();
        self.send_snapshot();
    }

    pub(super) fn resolve_database(&mut self, request: RunRequest, decision: DatabaseDecision) {
        if !self
            .database_pending
            .as_ref()
            .is_some_and(|(pending, _)| *pending == request)
            || request.generation != Some(self.run_generation)
        {
            self.database_reply(
                request,
                Err("The database request is no longer current.".into()),
            );
            return;
        }
        let Some((_, path)) = self.database_pending.take() else {
            return;
        };
        match decision {
            DatabaseDecision::Cancel => {
                self.database_reply(request, Ok(DatabaseOutcome::Cancelled));
            }
            DatabaseDecision::Discard => self.replace_database(request, path, None),
            DatabaseDecision::Save(target) => self.replace_database(request, path, Some(target)),
        }
        self.send_snapshot();
    }

    fn replace_database(&mut self, request: RunRequest, path: PathBuf, save: Option<PathBuf>) {
        let result = self
            .busy("Preparing the new library…", |worker| {
                let loaded = (worker.loader)(Some(path))?;
                StagedDatabase::build(worker.runner.config(), loaded, worker.signal)
            })
            .and_then(|staged| {
                if let Some(path) = save {
                    check_save_target(&path, Path::new(&staged.info.db_path))?;
                    self.busy("Saving weights…", |worker| worker.write_checkpoint(&path))?;
                }
                publish_database(self.signal, &staged.info.db_path)?;
                Ok(staged)
            });
        match result {
            Ok(staged) => {
                self.runner = staged.runner;
                self.selected_entry = staged.selected.map(|(_, entry)| entry);
                self.database_path = PathBuf::from(&staged.info.db_path);
                self.designs.clone_from(&staged.info.designs);
                self.weights_dirty = false;
                self.restart_bookkeeping();
                self.announce_dataset(staged.info, staged.selected, Some(request));
            }
            Err(error) => self.database_reply(request, Err(error)),
        }
    }

    pub(super) fn write_checkpoint(&self, path: &Path) -> Result<(), String> {
        check_shutdown(self.signal)?;
        check_save_target(path, &self.database_path)?;
        self.runner
            .save_checkpoint(path)
            .map_err(|error| error.to_string())
    }

    pub(super) fn save_and_close(&mut self, request: RunRequest, path: &Path) {
        let result = if request.generation == Some(self.run_generation) {
            self.invalidate_checkpoint();
            self.quiesce()
                .and_then(|()| {
                    self.busy("Saving weights…", |worker| worker.write_checkpoint(path))
                })
                .map(|()| absolute_text(path))
        } else {
            self.active = false;
            self.settle_step();
            self.publish_updates();
            Err("The run changed while the save file was being chosen.".into())
        };
        let saved = result.is_ok();
        if self
            .events
            .send(WorkerEvent::CloseSaved { request, result })
            .is_ok()
            && saved
        {
            self.weights_dirty = false;
            self.close_saved = true;
        }
        self.flush_warnings();
        self.send_snapshot();
    }
}

fn check_save_target(target: &Path, database: &Path) -> Result<(), String> {
    if same_database(database, target) {
        return Err("A weights checkpoint cannot replace a library database.".into());
    }
    Ok(())
}

pub fn same_database(current: &Path, candidate: &Path) -> bool {
    std::fs::canonicalize(current)
        .ok()
        .zip(std::fs::canonicalize(candidate).ok())
        .is_some_and(|(current, candidate)| current == candidate)
}
