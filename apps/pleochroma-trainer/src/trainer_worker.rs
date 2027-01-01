//! The training worker thread of the GUI.
//!
//! The thread owns a [`TrainingRunner`] (see `runner.rs`, shared with the command-line trainer),
//! executes [`TrainerCommand`]s from the UI thread between training iterations, and reports
//! through [`WorkerEvent`]s. Every [`WorkerEvent::Metrics`] is a complete snapshot of the live run
//! state; every finished iteration also sends its [`WorkerEvent::Point`] for the charts.
//!
//! The worker trains with the runner's default algorithm (imitation of the finite-difference
//! teacher). The PPO figures of a snapshot stay at zero in an imitation run; its loss, direction
//! cosine, label count and evaluation rate travel in the metric points and go to the console log
//! (the periodic status line).
//!
//! Start-up: the thread loads the design library itself (the default lookup, see
//! `dataset::find_db_path`) and announces the result with [`WorkerEvent::Dataset`]; the window
//! does not wait for it. When the load fails the worker stays alive and idle, answering a start
//! with one error, until a [`TrainerCommand::PrepareDatabase`] succeeds. The configuration commands
//! that arrive meanwhile (mode, tier, material, toggles, hyperparameters) are replayed in order
//! once the data set is there.
//!
//! Long commands (tier switch, environment rebuilds, device switch, checkpoint and telemetry
//! files, validation) are bracketed by [`WorkerEvent::Busy`] events.
//!
//! A failed iteration (a device error, an update without a single finite mini-batch) pauses
//! training. The GUI keeps no recovery bundle, so the next start or single step first
//! re-synchronises the run (`TrainingRunner::resync_after_failure`: fresh environments, both
//! trainers reloaded from the installed weights); Reset and Load Weights do the same.
//!
//! Lifecycle: the thread ends on [`TrainerCommand::Shutdown`] (clean) or when the UI drops its
//! command sender; an error or panic is caught and reported as [`WorkerEvent::Died`]. To make a
//! shutdown prompt the UI sends a direct stop signal with the command. Rollouts use the current
//! admission epoch, optional validation is skipped at the boundary, and retiring CUDA services
//! release owned work at device-safe checkpoints.

#[path = "trainer_worker_checkpoints.rs"]
mod checkpoints;
#[path = "trainer_worker_commands.rs"]
mod commands;
#[path = "trainer_worker_transactions.rs"]
mod transactions;

pub use transactions::same_database;

use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, Sender, TryRecvError},
    },
    thread,
};

use pleochroma_ai::model::{ModelTier, TrainingMode};

use crate::{
    gui::settings::SettingsStore,
    runner::{self, Algorithm, IterationReport, RunConfig, RunnerError, TrainingRunner},
    stats::{IterationMetricPoint, describe_drops, rfc3339_utc_now},
    ui_state::{DesignInfo, ProgressSnapshot, ValidationSnapshot, WorkerEvent},
};
use checkpoints::PreparedCheckpoint;
use commands::{DatasetLoader, defer_without_dataset, load_dataset};

/// Iterations between two status log lines.
const STATUS_EVERY: usize = 20;
/// Window over which the throughput is measured.
/// Metric points and log lines kept for the stats export.
const HISTORY_CAP: usize = 5000;
static NEXT_RUN_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_run_generation() -> u64 {
    NEXT_RUN_GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// A stop invalidates the epochs of older starts and single steps at admission time.
#[derive(Default)]
pub struct WorkerSignal {
    epoch: AtomicU64,
    shutdown: AtomicBool,
    scopes: Mutex<Vec<Weak<AtomicBool>>>,
    pub(super) settings: Option<SettingsStore>,
}

pub struct QueuedCommand {
    pub(crate) command: TrainerCommand,
    epoch: u64,
    serial: u64,
}

impl WorkerSignal {
    pub(super) fn with_settings(settings: SettingsStore) -> Self {
        Self {
            settings: Some(settings),
            ..Self::default()
        }
    }

    pub fn enqueue(
        &self,
        sender: &Sender<QueuedCommand>,
        command: TrainerCommand,
        serial: u64,
    ) -> bool {
        if matches!(command, TrainerCommand::Shutdown) {
            self.request_shutdown();
        }
        let epoch = if matches!(
            command,
            TrainerCommand::Pause | TrainerCommand::Shutdown | TrainerCommand::SaveAndClose { .. }
        ) {
            self.epoch.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
        } else {
            self.epoch.load(Ordering::SeqCst)
        };
        sender
            .send(QueuedCommand {
                command,
                epoch,
                serial,
            })
            .is_ok()
    }

    fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let scopes = self
            .scopes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for scope in scopes.iter().filter_map(Weak::upgrade) {
            scope.store(true, Ordering::SeqCst);
        }
    }

    fn new_scope(&self) -> Arc<AtomicBool> {
        let mut scopes = self
            .scopes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        scopes.retain(|scope| scope.strong_count() > 0);
        let scope = Arc::new(AtomicBool::new(self.is_shutdown()));
        scopes.push(Arc::downgrade(&scope));
        scope
    }

    fn admits(&self, epoch: u64) -> bool {
        self.epoch.load(Ordering::SeqCst) == epoch && !self.is_shutdown()
    }

    fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }
}

/// A file operation is bound to the generation visible when its dialog opened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunRequest {
    pub id: u64,
    pub generation: Option<u64>,
}

#[derive(Debug)]
pub enum DatabaseDecision {
    Save(PathBuf),
    Discard,
    Cancel,
}

#[derive(Debug)]
pub enum DatabaseOutcome {
    NeedsDecision,
    Unchanged,
    Cancelled,
    Replaced {
        info: crate::ui_state::DatasetInfo,
        snapshot: Box<ProgressSnapshot>,
        selected: Option<usize>,
        device: String,
    },
}

/// Command messages sent from the UI thread to the training worker thread.
#[derive(Debug)]
pub enum TrainerCommand {
    /// Resume / start continuous training.
    Start,
    /// Pause continuous training (takes effect between environment steps).
    Pause,
    /// Execute a single training iteration then halt.
    StepOnce,
    /// Reset the environments and statistics; the weights are kept.
    Reset,
    /// Save the network weights as a checkpoint at this path (answered by
    /// [`WorkerEvent::WeightsSaved`]; an existing file is replaced, the UI asks first).
    SaveWeights { request: RunRequest, path: PathBuf },
    /// Read and validate a candidate for the selected run before enabling Load.
    PrepareWeights { request: RunRequest, path: PathBuf },
    /// Discard the candidate or load the exact checkpoint that was approved.
    ResolveWeights { request: RunRequest, load: bool },
    /// Write the full run telemetry (`TrainingRunStats`) to this path (answered by
    /// [`WorkerEvent::StatsExported`]).
    ExportStats(PathBuf),
    /// Switch between Optimizer (0) and Retarget (1).
    SwitchMode(usize),
    /// Select the design with this index in the record list of the loaded data set.
    SelectDbDesign(usize),
    /// Move the model between GPU and CPU, keeping the weights. Answered by
    /// [`WorkerEvent::DeviceChanged`].
    ToggleDevice,
    /// Set the fixed target material by name (used when the universal spectrum is off).
    SetTargetMaterial(String),
    /// Toggle between the full train split and single-stone focus.
    ToggleCorpusMode,
    /// Toggle between the universal material spectrum and the fixed target material.
    ToggleSpectrumMode,
    /// Switch the model size tier ("S", "M", "L", "XL", "XXL"); the model is re-initialised.
    SwitchTier(String),
    /// Replace the hyperparameters; validated as a whole, refused with a warning when invalid.
    SetHyperparams {
        /// Parallel environments (1..=[`runner::MAX_WORKERS`]).
        workers: usize,
        /// Environment steps per update.
        rollout_size: usize,
        /// Mini-batch size (imitation or PPO, whichever the run trains with).
        mini_batch: usize,
        /// Epochs per update (per round for imitation).
        ppo_epochs: usize,
        /// Imitation mini-batches trained per round; 0 trains `ppo_epochs` full epochs over the
        /// whole aggregate instead. No effect in a PPO run.
        updates_per_round: usize,
        /// Adam learning rate.
        learning_rate: f32,
        /// PPO clipping threshold (no effect in an imitation run).
        clip_epsilon: f32,
        /// GAE lambda (no effect in an imitation run).
        gae_lambda: f32,
    },
    /// Quiesce and check the current weights before replacing the library.
    PrepareDatabase { request: RunRequest, path: PathBuf },
    /// Complete a prepared replacement with an explicit user decision.
    ResolveDatabase {
        request: RunRequest,
        decision: DatabaseDecision,
    },
    /// Stop admission and save the named generation as one command.
    SaveAndClose { request: RunRequest, path: PathBuf },
    /// End the worker thread.
    Shutdown,
}

/// Spawns the dedicated training thread. It loads the design library itself.
pub fn spawn_trainer_worker(
    cmd_rx: Receiver<QueuedCommand>,
    event_tx: Sender<WorkerEvent>,
    signal: Arc<WorkerSignal>,
    startup_path: Option<PathBuf>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            run_worker(
                &cmd_rx,
                &event_tx,
                &signal,
                startup_path,
                load_dataset,
                &RunConfig::new(TrainingMode::Retarget, ModelTier::Medium),
            )
        }));
        let death = match outcome {
            Ok(Ok(())) => None,
            Ok(Err(message)) => Some(message),
            Err(payload) => Some(format!("panic: {}", panic_text(payload.as_ref()))),
        };
        if let Some(message) = death {
            let _ = event_tx.send(WorkerEvent::Died(message));
        }
    })
}

/// The periodic status line: smoothed step reward, throughput, evaluation rate and the share of
/// proposals that changed the design, then the figures of the update from the iteration's metric
/// `point`. An `imitation` run shows the loss, the cosine between the composed direction and the
/// measured one, the labels of the round, the aggregate size and the label support of each of
/// the seven components; a PPO run the KL of the update and the critic's explained variance
/// (`-` when undefined).
fn status_line(
    iteration: usize,
    smoothed_reward: f32,
    steps_per_sec: f32,
    point: &IterationMetricPoint,
    imitation: bool,
) -> String {
    let rate = point
        .evaluations_per_sec()
        .map_or_else(String::new, |evals| format!(", {evals:.0} evals/s"));
    let accepted = point.accepted_frac * 100.0;
    if imitation {
        let cosine = point
            .train_cosine
            .map_or_else(|| "-".to_owned(), |c| format!("{c:+.2}"));
        let measured = point.measured_imitation_loss();
        let loss = measured.map_or_else(|| "-".to_owned(), |loss| format!("{loss:.3}"));
        let zero = if measured.is_some() {
            format!("{:.3}", point.zero_loss)
        } else {
            "-".to_owned()
        };
        let component_support = point
            .component_support
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join("/");
        return format!(
            "Iter #{iteration}: step reward {smoothed_reward:+.3}, \
             {steps_per_sec:.0} steps/s{rate}, loss {loss} (zero {zero}), cosine {cosine}, \
             {} labels this round ({} in the aggregate; support {component_support}), host ms pack/update/export/fwd {:.0}/{:.0}/{:.0}/{:.0}, accepted {accepted:.0}%",
            point.labels_this_round,
            point.labelled_samples,
            point.packing_ms,
            point.training_host_ms,
            point.weight_export_ms,
            point.rollout_forward_ms
        );
    }
    let explained = point
        .explained_variance
        .map_or_else(|| "-".to_owned(), |ev| format!("{ev:+.2}"));
    format!(
        "Iter #{iteration}: step reward {smoothed_reward:+.3}, {steps_per_sec:.0} steps/s{rate}, \
         KL {:.4}{}, accepted {accepted:.0}%, explained variance {explained}",
        point.approx_kl,
        if point.early_stopped {
            " (stopped early)"
        } else {
            ""
        }
    )
}

/// The tail of the status line: which update the loss figures belong to, and its timing.
///
/// In an imitation run the update installed in an iteration was trained on the previous
/// iteration's rollout, so that iteration number is named. `waited` is how long the worker stood
/// still for it: near 0 the rollout is the bottleneck, large the update is. Empty when no update
/// was installed yet.
fn update_note(report: &IterationReport) -> String {
    report.update_of_iteration.map_or_else(String::new, |of| {
        format!(
            ", update of iteration #{} took {:.1}s (waited {:.1}s)",
            crate::stats::observations::display_rollout(of),
            report.update_secs,
            report.update_wait_secs,
        )
    })
}

const fn status_due(iteration: usize) -> bool {
    iteration != 0 && iteration.is_multiple_of(STATUS_EVERY)
}

fn panic_text(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "unknown panic payload".to_owned())
}

/// Whether the worker loop goes on.
#[derive(PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

struct Worker<'a> {
    runner: TrainingRunner,
    events: &'a Sender<WorkerEvent>,
    signal: &'a WorkerSignal,
    active: bool,
    admission_epoch: u64,
    database_path: PathBuf,
    database_pending: Option<(RunRequest, PathBuf)>,
    checkpoint_pending: Option<PreparedCheckpoint>,
    close_saved: bool,
    /// Where `LoadDatabase` gets its data set from.
    loader: DatasetLoader,
    step_once: Option<u64>,
    /// Data-set entry of the design the user selected in the library.
    selected_entry: Option<usize>,
    /// Every record of the loaded library with its split (the design picker's rows).
    designs: Vec<DesignInfo>,
    steps_per_sec: f32,
    history: Vec<IterationMetricPoint>,
    published_updates: usize,
    logs: Vec<(String, String, String)>,
    /// An update changed the weights since the last save, load or re-initialisation.
    weights_dirty: bool,
    /// Incremented whenever the run statistics start over.
    run_generation: u64,
}

fn run_worker(
    cmd_rx: &Receiver<QueuedCommand>,
    events: &Sender<WorkerEvent>,
    signal: &WorkerSignal,
    startup_path: Option<PathBuf>,
    loader: DatasetLoader,
    config: &RunConfig,
) -> Result<(), String> {
    // Without a data set the worker only waits for `LoadDatabase`; configuration commands wait
    // in `pending` and run once the data set is there.
    let mut pending = Vec::new();
    let mut worker = commands::open_worker(startup_path, events, signal, loader, config, None);
    while worker.is_none() && !signal.is_shutdown() {
        let Ok(queued) = cmd_rx.recv() else {
            return Ok(());
        };
        match queued.command {
            TrainerCommand::PrepareDatabase { request, path } if request.generation.is_none() => {
                worker = commands::open_worker(
                    Some(path),
                    events,
                    signal,
                    loader,
                    config,
                    Some(request),
                );
            }
            TrainerCommand::Shutdown => return Ok(()),
            _ => defer_without_dataset(queued, &mut pending, events),
        }
    }
    let Some(mut worker) = worker else {
        return Ok(());
    };
    for command in pending {
        if worker.handle(command) == Flow::Stop {
            return Ok(());
        }
    }

    loop {
        while !(worker.step_once.is_some() && worker.signal.admits(worker.admission_epoch)) {
            match cmd_rx.try_recv() {
                Ok(command) => {
                    if worker.handle(command) == Flow::Stop {
                        return Ok(());
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        if (worker.active || worker.step_once.is_some())
            && worker.signal.admits(worker.admission_epoch)
        {
            worker.run_iteration();
        } else {
            let Ok(command) = cmd_rx.recv() else {
                return Ok(());
            };
            if worker.handle(command) == Flow::Stop {
                return Ok(());
            }
        }
    }
}

impl Worker<'_> {
    fn log(&mut self, level: &str, message: impl Into<String>) {
        let message = message.into();
        if self.logs.len() >= HISTORY_CAP {
            self.logs.remove(0);
        }
        self.logs
            .push((rfc3339_utc_now(), level.to_owned(), message.clone()));
        let _ = self.events.send(WorkerEvent::log(level, message));
    }

    fn flush_warnings(&mut self) {
        for warning in self.runner.take_warnings() {
            self.log("WARN", warning);
        }
    }

    fn report_error(&mut self, what: &str, error: &RunnerError) {
        self.active = false;
        self.log("ERROR", format!("{what}: {error}"));
    }

    /// Runs `work` between a `Busy(Some(text))` and a `Busy(None)` event.
    fn busy<T>(&mut self, text: impl Into<String>, work: impl FnOnce(&mut Self) -> T) -> T {
        let _ = self.events.send(WorkerEvent::Busy(Some(text.into())));
        let result = work(self);
        let _ = self.events.send(WorkerEvent::Busy(None));
        result
    }

    fn snapshot(&self) -> ProgressSnapshot {
        let runner = &self.runner;
        let stats = runner.stats();
        let config = runner.config();
        let hp = runner.hyperparams();
        let split = runner.split();
        let optics = stats.current.unwrap_or_default();
        let baseline = stats.baseline.unwrap_or_default();
        let gap = runner.generalization_gap();
        let validation = stats
            .last_validation
            .as_ref()
            .filter(|v| v.designs > 0)
            .map(|v| ValidationSnapshot {
                score: v.mean_final_score,
                deployed_score: v.mean_deployed_score,
                brilliance: v.final_optics.brilliance,
                windowing: v.final_optics.windowing,
                gap,
            });
        let (src, tgt) = runner.display_materials().unzip();
        let src_n_d = src
            .map(|m| m.n_d)
            .filter(|&value| valid_refractive_index(value));
        let tgt_n_d = tgt
            .map(|m| m.n_d)
            .filter(|&value| valid_refractive_index(value));
        let tier_count = self
            .selected_entry
            .or_else(|| runner.display_entry())
            .map_or(0, |e| split.entries[e].design.tiers.len());
        let display_design_title = runner
            .display_entry()
            .map(|e| split.entries[e].title.clone())
            .unwrap_or_default();
        ProgressSnapshot {
            running: self.active,
            mode: config.mode,
            tier: config.tier,
            iteration: stats.iteration,
            episode: stats.episodes,
            total_steps: stats.total_steps,
            steps_per_sec: self.steps_per_sec,
            mean_return: stats.mean_step_reward,
            best_score: stats.best.as_ref().map(|b| b.final_score),
            solid_closed: stats.solid_closed,
            brilliance: optics.brilliance,
            windowing: optics.windowing,
            extinction: optics.extinction,
            yield_pct: optics.yield_pct,
            baseline_brilliance: baseline.brilliance,
            baseline_windowing: baseline.windowing,
            baseline_extinction: baseline.extinction,
            baseline_yield_pct: baseline.yield_pct,
            validation,
            corpus_scope: config.corpus_mode.into(),
            material_scope: config.universal_spectrum.into(),
            train_count: split.train.len(),
            val_count: split.val.len(),
            test_count: split.test.len(),
            tier_count,
            display_design_title,
            training_focus_title: split.entries[runner.training_focus()].title.clone(),
            src_material_name: src.map(|m| m.name.clone()).unwrap_or_default(),
            src_n_d,
            tgt_material_name: tgt.map(|m| m.name.clone()).unwrap_or_default(),
            tgt_n_d,
            learning_rate: hp.learning_rate,
            ppo_clip: hp.clip_epsilon,
            gae_lambda: hp.gae_lambda,
            rollout_size: hp.rollout_size,
            batch_size: hp.mini_batch,
            ppo_epochs: hp.ppo_epochs,
            updates_per_round: config.imitation.updates_per_round,
            worker_count: hp.workers,
            weights_dirty: self.weights_dirty || self.runner.has_pending_update(),
            run_generation: self.run_generation,
        }
    }

    fn send_snapshot(&self) {
        let _ = self
            .events
            .send(WorkerEvent::Metrics(Box::new(self.snapshot())));
    }

    fn restart_bookkeeping(&mut self) {
        self.invalidate_checkpoint();
        self.history.clear();
        self.published_updates = 0;
        self.steps_per_sec = 0.0;
        self.run_generation = next_run_generation();
    }

    fn run_iteration(&mut self) {
        let step = self.step_once.take();
        self.active &= step.is_none();
        let signal = self.signal;
        let epoch = self.admission_epoch;
        let mut keep_going = || {
            #[cfg(test)]
            pause_hooks::rollout_wait_point();
            signal.admits(epoch)
        };
        match self.runner.iterate(&mut keep_going) {
            Ok(Some(report)) => {
                self.publish_updates();
                let mut point = self.runner.metric_point(0.0);
                self.steps_per_sec = point.steps_per_sec;
                self.flush_warnings();

                let iteration = self.runner.stats().iteration;
                // Report the largest score drop: the lowest final score mostly reflects which
                // design started lowest.
                if let Some(best) = &report.new_best_improvement {
                    let title = self.runner.split().entries[best.entry].title.clone();
                    self.log(
                        "BEST",
                        format!(
                            "New largest score drop {:.2} (from {:.2} to {:.2}) on '{title}'",
                            best.improvement(),
                            best.base_score,
                            best.final_score
                        ),
                    );
                }
                if iteration.is_multiple_of(self.runner.config().validation_every) {
                    #[cfg(test)]
                    pause_hooks::validation_pause_point();
                    // A pass that would only delay a pause or a close is left for the next
                    // interval; a single step validates as asked.
                    if signal.admits(epoch) {
                        self.busy("Validating…", Self::validate);
                        self.publish_updates();
                        let fresh = self.runner.metric_point(self.steps_per_sec);
                        if fresh
                            .validation_identity
                            .as_ref()
                            .is_some_and(|id| id.iteration == iteration)
                        {
                            point.attach_validation(&fresh);
                        }
                    }
                }
                if self.history.len() >= HISTORY_CAP {
                    self.history.remove(0);
                }
                self.history.push(point.clone());
                if status_due(iteration) {
                    let reward = self.runner.stats().mean_step_reward;
                    let line = status_line(
                        iteration,
                        reward,
                        self.steps_per_sec,
                        &point,
                        self.runner.config().algo == Algorithm::Imitation,
                    );
                    let counts = point
                        .update_counts
                        .map_or_else(String::new, |counts| format!(", {}", counts.describe()));
                    self.log("OPT", format!("{line}{}{counts}", update_note(&report)));
                }
                self.send_snapshot();
                let _ = self.events.send(WorkerEvent::Point(Box::new(point)));
            }
            Ok(None) => {
                self.publish_updates();
                self.send_snapshot();
            }
            Err(RunnerError::Env(pleochroma_ai::env::EnvError::Cancelled)) => return,
            Err(error) => {
                self.report_error("Training iteration failed, training paused", &error);
                if self.runner.needs_resync() {
                    self.log(
                        "INFO",
                        "Start or Step rebuilds the environments and continues from the last \
                         installed weights",
                    );
                }
                self.send_snapshot();
            }
        }
        if let Some(serial) = step {
            if let Err(error) = self.quiesce() {
                self.log(
                    "ERROR",
                    format!("The single step finished with an update failure: {error}"),
                );
            }
            self.acknowledge_control(serial);
        }
    }

    fn publish_updates(&mut self) {
        let updates = &self.runner.stats().telemetry.updates;
        for update in &updates[self.published_updates.min(updates.len())..] {
            self.weights_dirty |= update.applied() > 0;
            let _ = self.events.send(WorkerEvent::Update {
                rollout: update.display_rollout(),
                loss: update.imitation_loss(),
            });
        }
        self.published_updates = updates.len();
    }

    fn validate(&mut self) {
        let designs = self.runner.config().validation_designs;
        match self.runner.validate(designs) {
            Ok(Some(report)) if report.designs > 0 => {
                let gap = self.runner.generalization_gap().map_or_else(
                    || format!("n/a ({})", self.runner.generalization_gap_reason()),
                    |g| format!("{g:+.2}"),
                );
                let drops = describe_drops(
                    report.mean_improvement,
                    report.mean_improvement_oracle,
                    report.mean_improvement_sampled,
                );
                self.log(
                    "VAL",
                    format!(
                        "Validation cohort: {} attempted ({} evaluated, {} failed), deployed Full {}, rollout {:.2}, {drops}, {:.2} evals/step, \
                         brilliance {:.1}%, windowing {:.1}%, generalization gap {gap}",
                        report.cases.len(),
                        report.designs,
                        report.failed,
                        report.mean_deployed_score.map_or_else(|| "n/a".to_owned(), |s| format!("{s:.3}")),
                        report.mean_final_score,
                        report.mean_evaluations_per_step,
                        report.final_optics.brilliance,
                        report.final_optics.windowing,
                    ),
                );
                if let Some(reason) = &report.first_failure {
                    self.log("WARN", format!("validation skipped a design: {reason}"));
                }
            }
            Ok(Some(report)) => {
                self.log(
                    "WARN",
                    format!(
                        "validation could not evaluate any design ({})",
                        report.first_failure.as_deref().unwrap_or_default()
                    ),
                );
            }
            // An empty split is reported once when the data set loads.
            Ok(None) | Err(RunnerError::Env(pleochroma_ai::env::EnvError::Cancelled)) => {}
            Err(error) => self.report_error("Validation failed", &error),
        }
    }
}

const fn valid_refractive_index(value: f64) -> bool {
    value.is_finite() && value >= 1.0
}

/// Test-only rendezvous gates that hold the worker at a deterministic point while a test
/// enqueues a real pause command. They are never armed outside the tests that use them.
#[cfg(test)]
mod pause_hooks {
    use std::{
        sync::{
            Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    const WAIT: Duration = Duration::from_secs(300);

    #[derive(Default)]
    struct Gate {
        armed: bool,
        reached: bool,
        released: bool,
    }

    struct Rendezvous {
        armed: AtomicBool,
        state: Mutex<Gate>,
        ready: Condvar,
    }

    impl Rendezvous {
        fn new() -> Self {
            Self {
                armed: AtomicBool::new(false),
                state: Mutex::new(Gate::default()),
                ready: Condvar::new(),
            }
        }

        fn locked(&self) -> MutexGuard<'_, Gate> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn arm(&self) {
            {
                let mut gate = self.locked();
                *gate = Gate {
                    armed: true,
                    reached: false,
                    released: false,
                };
            }
            self.armed.store(true, Ordering::SeqCst);
            self.ready.notify_all();
        }

        fn wait_until_reached(&self) {
            let gate = self.locked();
            let deadline = Instant::now() + WAIT;
            self.wait_reached(gate, deadline);
        }

        fn wait_reached(&self, mut gate: MutexGuard<'_, Gate>, deadline: Instant) {
            while !gate.reached {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(
                    !remaining.is_zero(),
                    "the worker never reached the test gate"
                );
                let (next, _) = self
                    .ready
                    .wait_timeout(gate, remaining)
                    .unwrap_or_else(PoisonError::into_inner);
                gate = next;
            }
        }

        fn release(&self) {
            {
                let mut gate = self.locked();
                gate.released = true;
            }
            self.ready.notify_all();
        }

        fn pause_point(&self) {
            if !self.armed.load(Ordering::SeqCst) {
                return;
            }
            let mut gate = self.locked();
            if !gate.armed {
                return;
            }
            gate.armed = false;
            gate.reached = true;
            self.armed.store(false, Ordering::SeqCst);
            self.ready.notify_all();
            self.wait_released(gate);
        }

        fn wait_released(&self, mut gate: MutexGuard<'_, Gate>) {
            while !gate.released {
                gate = self
                    .ready
                    .wait(gate)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    static VALIDATION_GATE: OnceLock<Rendezvous> = OnceLock::new();
    static ROLLOUT_GATE: OnceLock<Rendezvous> = OnceLock::new();

    fn validation() -> &'static Rendezvous {
        VALIDATION_GATE.get_or_init(Rendezvous::new)
    }

    fn rollout() -> &'static Rendezvous {
        ROLLOUT_GATE.get_or_init(Rendezvous::new)
    }

    pub(super) fn arm_validation() {
        validation().arm();
    }

    pub(super) fn wait_until_validation_reached() {
        validation().wait_until_reached();
    }

    pub(super) fn release_validation() {
        validation().release();
    }

    pub(super) fn validation_pause_point() {
        validation().pause_point();
    }

    pub(super) fn arm_rollout() {
        rollout().arm();
    }

    pub(super) fn wait_until_rollout_reached() {
        rollout().wait_until_reached();
    }

    pub(super) fn release_rollout() {
        rollout().release();
    }

    pub(super) fn rollout_wait_point() {
        rollout().pause_point();
    }
}

#[cfg(test)]
#[path = "trainer_worker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "trainer_worker_protocol_tests.rs"]
mod protocol_tests;
