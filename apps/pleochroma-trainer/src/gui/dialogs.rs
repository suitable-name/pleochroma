//! Native file dialogs (`rfd`), awaited on the Slint event loop so they stay on the main thread
//! (macOS requires it) without blocking the loop.
//!
//! One dialog at a time; no Slint object and no `RefCell` borrow is held across the await.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use rfd::AsyncFileDialog;

use super::{Gui, UiMessage, worker_handle::ClosePhase};
use crate::{
    TrainingController,
    runner::checkpoint_file_name,
    stats::TrainingRunStats,
    trainer_worker::{DatabaseDecision, RunRequest, TrainerCommand},
    ui_state::ProgressSnapshot,
};

/// File name offered by the Save Weights dialog.
pub fn default_weights_name(snapshot: Option<&ProgressSnapshot>) -> String {
    snapshot.map_or_else(
        || "pleochroma-weights.json".to_owned(),
        |s| checkpoint_file_name(s.mode, s.tier, s.iteration),
    )
}

/// File name offered by the Export Run dialog.
pub fn default_run_name(snapshot: Option<&ProgressSnapshot>) -> String {
    snapshot.map_or_else(
        || "pleochroma-run.json".to_owned(),
        |s| {
            format!(
                "pleochroma-run-{}-{}-iter{}.json",
                s.mode,
                s.tier.code_str().to_ascii_lowercase(),
                s.iteration
            )
        },
    )
}

/// The path with a `.json` extension when the user typed none.
pub fn ensure_json(path: PathBuf) -> PathBuf {
    if path.extension().is_some() {
        path
    } else {
        path.with_extension("json")
    }
}

/// The folder of a chosen file as text, for the settings.
pub fn parent_dir_text(path: &Path) -> Option<String> {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.to_string_lossy().into_owned())
}

/// Reads the save-database prompt flag; a free function because the generated method item is
/// not higher-ranked over the controller lifetime.
fn database_prompt(controller: &TrainingController<'_>) -> bool {
    controller.get_database_prompt()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CheckpointSelection {
    Choosing(RunRequest),
    Checking(RunRequest),
    Ready(RunRequest),
    Loading(RunRequest),
}

impl Gui {
    /// Runs one dialog on the event loop and hands the chosen path to `done`.
    fn run_dialog(
        self: &Rc<Self>,
        dialog: AsyncFileDialog,
        save: bool,
        done: impl FnOnce(&Rc<Self>, Option<PathBuf>) + 'static,
    ) {
        if self.dialog_busy.replace(true) {
            return;
        }
        #[cfg(test)]
        {
            let result = std::mem::take(&mut *self.dialog_result.borrow_mut());
            match result {
                super::DialogResult::Missing => {}
                super::DialogResult::Cleared => {
                    self.dialog_busy.set(false);
                    done(self, None);
                    return;
                }
                super::DialogResult::Value(path) => {
                    self.dialog_busy.set(false);
                    done(self, Some(path));
                    return;
                }
            }
        }
        let gui = self.clone();
        let done = Rc::new(std::cell::RefCell::new(Some(done)));
        let on_result = Rc::clone(&done);
        let spawned = slint::spawn_local(async move {
            let picked = if save {
                dialog.save_file().await
            } else {
                dialog.pick_file().await
            };
            gui.dialog_busy.set(false);
            if let Some(done) = on_result.borrow_mut().take() {
                done(&gui, picked.map(|file| file.path().to_path_buf()));
            }
        });
        // Dropping the handle detaches the task; it runs to completion on the event loop.
        if let Err(error) = spawned {
            self.dialog_busy.set(false);
            if let Some(done) = done.borrow_mut().take() {
                done(self, None);
            }
            self.notify(&format!("Could not open the file dialog: {error}"), true);
        }
    }

    /// The remembered folder of the weights (`true`) or run-file (`false`) dialogs, if it exists.
    fn start_dir(&self, weights: bool) -> Option<PathBuf> {
        let settings = self.settings.snapshot();
        let dir = if weights {
            settings.weights_dir.as_deref()
        } else {
            settings.stats_dir.as_deref()
        };
        dir.map(PathBuf::from).filter(|p| p.is_dir())
    }

    fn remember_dir(&self, path: &Path, weights: bool) {
        if let Some(dir) = parent_dir_text(path) {
            self.update_settings(|s| {
                if weights {
                    s.weights_dir = Some(dir);
                } else {
                    s.stats_dir = Some(dir);
                }
            });
        }
    }

    fn dialog(&self, title: &str, weights_dir: bool) -> AsyncFileDialog {
        let dialog = AsyncFileDialog::new()
            .set_title(title)
            .add_filter("JSON file", &["json"]);
        match self.start_dir(weights_dir) {
            Some(dir) => dialog.set_directory(dir),
            None => dialog,
        }
    }

    /// Save Weights; `then_close` is the "Save and Close" path of the close prompt.
    pub(super) fn save_weights(self: &Rc<Self>, then_close: bool) {
        if self.dialog_busy.get()
            || self.database.get().is_some()
            || self.checkpoint.get().is_some()
            || self.phase.get() != ClosePhase::Open
        {
            return;
        }
        let request = self.file_request();
        if self.dead.get() || self.worker.borrow().is_finished() || request.generation.is_none() {
            self.notify("The current run cannot save weights.", true);
            return;
        }
        if then_close {
            self.phase.set(ClosePhase::ChoosingFile(request));
            self.set_file_pending(true);
            self.with_c(|c| c.set_close_prompt(false));
        }
        let name = default_weights_name(self.live.borrow().snapshot.as_ref());
        let dialog = self.dialog("Save Weights", true).set_file_name(name);
        self.run_dialog(dialog, true, move |gui, path| {
            if then_close {
                gui.finish_close_dialog(request, path);
            } else if let Some(path) = path {
                gui.send(TrainerCommand::SaveWeights {
                    request,
                    path: ensure_json(path),
                });
            }
        });
    }

    pub(super) fn finish_close_dialog(&self, request: RunRequest, path: Option<PathBuf>) {
        if self.phase.get() != ClosePhase::ChoosingFile(request) {
            return;
        }
        if let Some(path) = path {
            let queued = self.send_serial(
                TrainerCommand::SaveAndClose {
                    request,
                    path: ensure_json(path),
                },
                request.id,
            );
            if queued {
                self.phase.set(ClosePhase::SavingFirst(request));
                return;
            }
        }
        self.restore_close_prompt();
    }

    pub(super) fn load_weights(self: &Rc<Self>) {
        if self.dialog_busy.get()
            || self.database.get().is_some()
            || self.checkpoint.get().is_some()
            || self.phase.get() != ClosePhase::Open
            || self.dead.get()
            || self.run_pending.get().is_some()
            || !self
                .with_c(|c| c.get_db_state() == 1 && !c.get_close_prompt())
                .unwrap_or_default()
        {
            return;
        }
        let request = self.file_request();
        if request.generation.is_none() {
            return;
        }
        self.checkpoint
            .set(Some(CheckpointSelection::Choosing(request)));
        self.set_file_pending(true);
        self.run_dialog(
            self.dialog("Load Weights", true),
            false,
            move |gui, path| {
                gui.finish_checkpoint_dialog(request, path);
            },
        );
    }

    fn finish_checkpoint_dialog(&self, request: RunRequest, path: Option<PathBuf>) {
        if self.checkpoint.get() != Some(CheckpointSelection::Choosing(request)) {
            return;
        }
        let Some(path) = path else {
            self.clear_checkpoint_request();
            return;
        };
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        if self.send_serial(TrainerCommand::PrepareWeights { request, path }, request.id) {
            self.checkpoint
                .set(Some(CheckpointSelection::Checking(request)));
            self.with_c(|c| c.set_checkpoint_selection(name.into()));
        } else {
            self.clear_checkpoint_request();
        }
    }

    pub(super) fn resolve_checkpoint(&self, load: bool) {
        let request = match self.checkpoint.get() {
            Some(CheckpointSelection::Ready(request)) => request,
            Some(CheckpointSelection::Checking(request)) if !load => request,
            _ => return,
        };
        let queued = self.send_serial(TrainerCommand::ResolveWeights { request, load }, request.id);
        if load && queued {
            self.checkpoint
                .set(Some(CheckpointSelection::Loading(request)));
            self.hide_checkpoint_selection();
        } else {
            self.clear_checkpoint_request();
        }
    }

    pub(super) fn handle_checkpoint_prepared(
        &self,
        request: RunRequest,
        result: Result<(), String>,
    ) {
        match (self.checkpoint.get(), result) {
            (Some(CheckpointSelection::Checking(current)), Ok(())) if current == request => {
                self.checkpoint
                    .set(Some(CheckpointSelection::Ready(request)));
                self.with_c(|c| c.set_checkpoint_confirmable(true));
            }
            (
                Some(CheckpointSelection::Checking(current) | CheckpointSelection::Ready(current)),
                Err(reason),
            ) if current == request => {
                self.clear_checkpoint_request();
                self.log("ERROR", format!("Cannot load checkpoint: {reason}"));
            }
            _ => {}
        }
    }

    pub(super) fn handle_checkpoint_loaded(
        &self,
        request: RunRequest,
        result: Result<PathBuf, String>,
    ) {
        if self.checkpoint.get() != Some(CheckpointSelection::Loading(request)) {
            return;
        }
        self.clear_checkpoint_request();
        match result {
            Ok(path) => {
                self.remember_dir(&path, true);
                self.notify(&format!("Loaded weights from {}.", path.display()), false);
            }
            Err(reason) => self.log("ERROR", format!("Failed to load weights: {reason}")),
        }
    }

    fn hide_checkpoint_selection(&self) {
        self.with_c(|c| {
            c.set_checkpoint_confirmable(false);
            c.set_checkpoint_selection("".into());
        });
    }

    pub(super) fn clear_checkpoint_request(&self) {
        if self.checkpoint.take().is_some() {
            self.hide_checkpoint_selection();
            self.set_file_pending(false);
        }
    }

    pub(super) fn export_run(self: &Rc<Self>) {
        if self.phase.get() != ClosePhase::Open || self.import_export.borrow().is_some() {
            return;
        }
        let imported = self.charts.borrow().imported_run().cloned();
        let name = imported.as_ref().map_or_else(
            || default_run_name(self.live.borrow().snapshot.as_ref()),
            |run| format!("pleochroma-imported-run-iter{}.json", run.total_iterations),
        );
        let dialog = self.dialog("Export Run", false).set_file_name(name);
        self.run_dialog(dialog, true, move |gui, path| {
            let Some(path) = path else { return };
            if gui.phase.get() != ClosePhase::Open {
                return;
            }
            gui.remember_dir(&path, false);
            let path = ensure_json(path);
            if let Some(run) = imported {
                gui.start_import_export(run, path);
            } else {
                gui.send(TrainerCommand::ExportStats(path));
            }
        });
    }

    fn start_import_export(&self, run: Arc<TrainingRunStats>, path: PathBuf) {
        let job = std::thread::Builder::new().spawn(move || {
            run.save_to_path(&path)?;
            Ok(path)
        });
        match job {
            Ok(job) => {
                self.import_export.replace(Some(job));
                self.with_c(|c| c.set_exporting_import(true));
            }
            Err(error) => self.notify(&format!("Export failed: {error}"), true),
        }
    }

    pub(super) fn poll_import_export(&self) {
        let mut export = self.import_export.borrow_mut();
        if !export
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished)
        {
            return;
        }
        let Some(job) = export.take() else { return };
        drop(export);
        self.with_c(|c| c.set_exporting_import(false));
        match job.join() {
            Ok(Ok(path)) => self.notify(&format!("Run exported to {}.", path.display()), false),
            Ok(Err(error)) => self.notify(&format!("Export failed: {error}"), true),
            Err(_) => self.notify("The run export stopped unexpectedly.", true),
        }
    }

    /// Import Run: the file is read on a background thread; the result arrives as a message.
    pub(super) fn import_run(self: &Rc<Self>) {
        let dialog = self.dialog("Import Run", false);
        self.run_dialog(dialog, false, |gui, path| {
            let Some(path) = path else { return };
            gui.remember_dir(&path, false);
            gui.with_c(|c| c.set_busy_text("Reading the run file…".into()));
            let sender = gui.msg_tx.clone();
            std::thread::spawn(move || {
                let result = TrainingRunStats::load_from_file(&path.to_string_lossy())
                    .map(Arc::new)
                    .map_err(|error| error.to_string());
                let _ = sender.send(UiMessage::ImportLoaded { path, result });
            });
        });
    }

    pub(super) fn pick_database(self: &Rc<Self>) {
        if self.database.get().is_some()
            || self.checkpoint.get().is_some()
            || self.phase.get() != ClosePhase::Open
            || self.dialog_busy.get()
        {
            return;
        }
        let request = self.file_request();
        self.database.set(Some(request));
        self.set_file_pending(true);
        let current = self
            .settings
            .snapshot()
            .db_path
            .as_deref()
            .map(PathBuf::from)
            .or_else(|| self.with_c(|c| PathBuf::from(c.get_db_path().as_str())));
        let dialog = AsyncFileDialog::new()
            .set_title("Choose Library Database")
            .add_filter("SQLite database", &["sqlite", "sqlite3", "db"]);
        self.run_dialog(dialog, false, move |gui, path| {
            if gui.database.get() != Some(request) {
                return;
            }
            let Some(path) = path else {
                gui.clear_database_request();
                return;
            };
            let sender = gui.msg_tx.clone();
            std::thread::spawn(move || {
                let unchanged = request.generation.is_some()
                    && current.as_ref().is_some_and(|current| {
                        crate::trainer_worker::same_database(current, &path)
                    });
                let _ = sender.send(UiMessage::DatabaseChosen {
                    request,
                    path,
                    unchanged,
                });
            });
        });
    }

    pub(super) fn request_database(&self, request: RunRequest, path: PathBuf, unchanged: bool) {
        if self.database.get() != Some(request) {
            return;
        }
        if unchanged
            || self.dead.get()
            || self.phase.get() != ClosePhase::Open
            || !self.send_serial(
                TrainerCommand::PrepareDatabase { request, path },
                request.id,
            )
        {
            self.clear_database_request();
        }
    }

    pub(super) fn database_save(self: &Rc<Self>) {
        let Some(request) = self.database.get() else {
            return;
        };
        if self.dialog_busy.get() || !self.with_c(database_prompt).unwrap_or_default() {
            return;
        }
        self.with_c(|c| c.set_database_prompt(false));
        let name = default_weights_name(self.live.borrow().snapshot.as_ref());
        let dialog = self.dialog("Save Weights", true).set_file_name(name);
        self.run_dialog(dialog, true, move |gui, path| {
            if gui.database.get() != Some(request) {
                return;
            }
            if let Some(path) = path {
                gui.decide_database(DatabaseDecision::Save(ensure_json(path)));
            } else {
                gui.with_c(|c| c.set_database_prompt(true));
            }
        });
    }

    pub(super) fn decide_database(&self, decision: DatabaseDecision) {
        let Some(request) = self.database.get() else {
            return;
        };
        self.with_c(|c| c.set_database_prompt(false));
        if !self.send_serial(
            TrainerCommand::ResolveDatabase { request, decision },
            request.id,
        ) {
            self.clear_database_request();
        }
    }

    pub(super) fn clear_database_request(&self) {
        self.database.set(None);
        self.set_file_pending(false);
        self.with_c(|c| c.set_database_prompt(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_name_follows_the_checkpoint_convention() {
        let snapshot = ProgressSnapshot::default();
        let name = default_weights_name(Some(&snapshot));
        assert_eq!(
            name,
            checkpoint_file_name(snapshot.mode, snapshot.tier, snapshot.iteration)
        );
        assert_eq!(default_weights_name(None), "pleochroma-weights.json");
    }

    #[test]
    fn the_run_name_carries_mode_tier_and_iteration() {
        let snapshot = ProgressSnapshot {
            iteration: 12,
            ..ProgressSnapshot::default()
        };
        let name = default_run_name(Some(&snapshot));
        assert!(name.starts_with("pleochroma-run-"));
        assert!(name.ends_with("-m-iter12.json"));
        assert_eq!(default_run_name(None), "pleochroma-run.json");
    }

    #[test]
    fn json_is_added_only_when_no_extension_was_typed() {
        assert_eq!(ensure_json(PathBuf::from("a/b")), PathBuf::from("a/b.json"));
        assert_eq!(
            ensure_json(PathBuf::from("a/b.json")),
            PathBuf::from("a/b.json")
        );
        assert_eq!(
            ensure_json(PathBuf::from("a/b.bak")),
            PathBuf::from("a/b.bak")
        );
    }

    #[test]
    fn the_parent_folder_is_remembered_as_text() {
        let text = parent_dir_text(Path::new("some/dir/file.json")).expect("parent");
        assert!(text.contains("dir"));
        assert_eq!(parent_dir_text(Path::new("file.json")), None);
    }
}
