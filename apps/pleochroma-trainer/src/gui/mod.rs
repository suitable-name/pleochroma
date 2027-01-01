//! The GUI controller: everything between the Slint window and the training worker.
//!
//! The UI thread owns all Slint state and the [`Gui`] object. The worker runs on its own thread
//! and talks through channels; a 33 ms timer drains its events (see `events.rs`). The status
//! pill, the buttons and the setup controls follow the worker's snapshots, so a worker that
//! pauses itself after an error is shown as paused.
//!
//! Closing never blocks: the window stays up in the "Stopping" state while the worker finishes
//! its update (`close.rs`). File dialogs are `rfd` async dialogs awaited on the Slint event loop
//! (`dialogs.rs`), one at a time.

mod actions;
mod apply;
mod callbacks;
mod chart_plot;
mod charts;
mod close;
mod dialogs;
mod events;
mod hyperparams;
mod import;
mod logs;
mod models;
pub mod settings;
mod update;
mod worker_handle;

#[cfg(test)]
mod protocol_tests;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
};

use slint::{ComponentHandle, LogicalSize, Model, ModelRc, VecModel, Weak};

use self::{
    charts::{ChartKind, ChartStore, ChartView},
    dialogs::CheckpointSelection,
    logs::{ERROR, LogStore, utc_time_of_day},
    settings::{MIN_WINDOW, Settings, SettingsStore},
    worker_handle::{ClosePhase, WorkerHandle},
};
use crate::{
    AppWindow, ChartData, TrainingController,
    runner::MAX_WORKERS,
    stats::{IterationMetricPoint, TrainingRunStats},
    trainer_worker::{RunRequest, TrainerCommand},
    ui_state::{DesignInfo, ProgressSnapshot, spectrum_text, split_text},
};

/// Results of background work, delivered to the UI thread through the timer.
enum UiMessage {
    DatabaseChosen {
        request: RunRequest,
        path: PathBuf,
        unchanged: bool,
    },
    /// A run file was read (or failed to).
    ImportLoaded {
        path: PathBuf,
        result: Result<Arc<TrainingRunStats>, String>,
    },
    /// A new-version check finished (`manual`: the user pressed Check Now).
    UpdateChecked {
        manual: bool,
        result: Result<Option<pleochroma_update::Release>, pleochroma_update::CheckError>,
    },
}

/// The latest live data, kept so that leaving an import view can restore it.
#[derive(Default)]
struct Live {
    snapshot: Option<ProgressSnapshot>,
    point: Option<IterationMetricPoint>,
    update_loss: Option<crate::stats::observations::LossAvailability>,
}

/// The canned outcome a test injects for the next file dialog.
#[cfg(test)]
#[derive(Default)]
enum DialogResult {
    /// No canned result: the real dialog runs.
    #[default]
    Missing,
    /// The dialog was dismissed without a path.
    Cleared,
    /// The dialog chose this path.
    Value(PathBuf),
}

/// The controller. Cheap to share: every callback holds an `Rc<Gui>`.
pub struct Gui {
    window: Weak<AppWindow>,
    worker: RefCell<WorkerHandle>,
    logs: RefCell<LogStore>,
    charts: RefCell<ChartStore>,
    settings: SettingsStore,
    designs: RefCell<Vec<DesignInfo>>,
    live: RefCell<Live>,
    phase: Cell<ClosePhase>,
    database: Cell<Option<RunRequest>>,
    checkpoint: Cell<Option<CheckpointSelection>>,
    run_pending: Cell<Option<u64>>,
    serial: Cell<u64>,
    dead: Cell<bool>,
    dialog_busy: Cell<bool>,
    #[cfg(test)]
    dialog_result: RefCell<DialogResult>,
    chart_sizes: Cell<[LogicalSize; 7]>,
    chart_grid: Rc<VecModel<ChartData>>,
    import_export: RefCell<Option<JoinHandle<std::io::Result<PathBuf>>>>,
    logs_dirty: Cell<bool>,
    /// The newer release the notice announces.
    update_release: RefCell<Option<pleochroma_update::Release>>,
    /// A new-version check is running on its background thread.
    update_in_flight: Cell<bool>,
    /// "Check Now" was pressed while an automatic check ran: that one reports as manual.
    update_manual_wanted: Cell<bool>,
    msg_tx: Sender<UiMessage>,
    msg_rx: Receiver<UiMessage>,
}

impl Gui {
    /// Builds the controller, seeds the window, starts the worker and wires every callback.
    pub fn install(window: &AppWindow) -> Rc<Self> {
        let settings = SettingsStore::new(Settings::load(), settings::settings_path());
        let worker = WorkerHandle::spawn(settings.clone());
        let gui = Self::attach(window, settings, worker);
        gui.send_startup_commands();
        gui.init_update_check();
        gui
    }

    fn attach(window: &AppWindow, settings: SettingsStore, worker: WorkerHandle) -> Rc<Self> {
        let (msg_tx, msg_rx) = channel();
        let log_filter = settings.snapshot().log_filter;
        let gui = Rc::new(Self {
            window: window.as_weak(),
            worker: RefCell::new(worker),
            logs: RefCell::new(LogStore::new(log_filter)),
            charts: RefCell::new(ChartStore::default()),
            settings,
            designs: RefCell::new(Vec::new()),
            live: RefCell::new(Live::default()),
            phase: Cell::new(ClosePhase::Open),
            database: Cell::new(None),
            checkpoint: Cell::new(None),
            run_pending: Cell::new(None),
            serial: Cell::new(0),
            dead: Cell::new(false),
            dialog_busy: Cell::new(false),
            #[cfg(test)]
            dialog_result: RefCell::new(DialogResult::Missing),
            chart_sizes: Cell::new([LogicalSize::default(); 7]),
            chart_grid: Rc::new(VecModel::from(vec![
                ChartData::default();
                ChartKind::GRID.len()
            ])),
            import_export: RefCell::new(None),
            logs_dirty: Cell::new(true),
            update_release: RefCell::new(None),
            update_in_flight: Cell::new(false),
            update_manual_wanted: Cell::new(false),
            msg_tx,
            msg_rx,
        });
        gui.seed_window(window);
        gui.log("INIT", "Pleochroma Trainer started");
        gui.wire(window);
        gui.install_close_handler(window);
        gui
    }

    /// Runs `f` with the controller global; `None` when the window is gone.
    fn with_c<R>(&self, f: impl FnOnce(&TrainingController<'_>) -> R) -> Option<R> {
        let window = self.window.upgrade()?;
        let c = window.global::<TrainingController>();
        Some(f(&c))
    }

    /// Fills the static models and the remembered state before the first frame.
    fn seed_window(&self, window: &AppWindow) {
        let settings = self.settings.snapshot();
        if let Some([width, height]) = settings.window_size {
            window.window().set_size(slint::LogicalSize::new(
                width.max(MIN_WINDOW.0),
                height.max(MIN_WINDOW.1),
            ));
        }
        let c = window.global::<TrainingController>();
        apply::apply_constants(&c);
        c.set_tiers(ModelRc::new(VecModel::from(models::tiers())));
        c.set_materials(ModelRc::new(VecModel::from(models::materials())));
        c.set_spectrum_text(spectrum_text().into());
        c.set_split_text(split_text().into());
        c.set_max_workers(i32::try_from(MAX_WORKERS).unwrap_or(i32::MAX));
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        c.set_core_count(apply::clamp_i32(cores));
        c.set_logs(self.logs.borrow().model());
        c.set_log_filter(self.logs.borrow().filter());
        c.set_designs(ModelRc::new(VecModel::from(Vec::new())));
        c.set_charts(self.chart_grid.clone().into());
        if let Some(mode) = settings.mode {
            c.set_model_mode(mode);
        }
        if let Some(tier) = &settings.tier {
            c.set_model_tier_name(tier.as_str().into());
        }
        if let Some(name) = &settings.target_material {
            c.set_target_material(name.as_str().into());
        }
        if let Some(universal) = settings.universal_spectrum {
            c.set_is_universal_spectrum(universal);
        }
        if let Some(corpus) = settings.corpus_mode {
            c.set_is_corpus_mode(corpus);
        }
        if let Some(path) = &settings.db_path {
            c.set_db_path(path.as_str().into());
        }
    }

    /// Brings a fresh worker to the remembered configuration.
    fn send_startup_commands(&self) {
        let commands = self.settings.snapshot().startup_commands();
        let worker = self.worker.borrow();
        for command in commands {
            let _ = worker.send(command, self.next_serial());
        }
    }

    fn next_serial(&self) -> u64 {
        let serial = self.serial.get().wrapping_add(1);
        self.serial.set(serial);
        serial
    }

    fn file_request(&self) -> RunRequest {
        RunRequest {
            id: self.next_serial(),
            generation: self
                .live
                .borrow()
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.run_generation),
        }
    }

    fn set_file_pending(&self, pending: bool) {
        self.with_c(|c| c.set_file_pending(pending));
    }

    fn set_run_pending(&self, pending: Option<u64>) {
        self.run_pending.set(pending);
        self.with_c(|c| c.set_run_pending(pending.is_some()));
    }

    fn send(&self, command: TrainerCommand) -> bool {
        if self.phase.get() != ClosePhase::Open || self.database.get().is_some() {
            return false;
        }
        self.send_serial(command, self.next_serial())
    }

    /// Sends a command; reports through the banner when the worker has ended.
    fn send_serial(&self, command: TrainerCommand, serial: u64) -> bool {
        let sent = self.worker.borrow().send(command, serial);
        if !sent {
            self.notify("The trainer is not running. Use Restart Worker.", true);
        }
        sent
    }

    /// Shows the banner above the panels.
    fn notify(&self, text: &str, is_error: bool) {
        self.with_c(|c| {
            c.set_notice(text.into());
            c.set_notice_is_error(is_error);
        });
    }

    /// Appends a console line; an error line also raises the error banner.
    fn log(&self, level: &str, message: impl Into<String>) {
        let message = message.into();
        let severity = self
            .logs
            .borrow_mut()
            .push(&utc_time_of_day(), level, message.clone());
        self.logs_dirty.set(true);
        if severity == ERROR {
            self.notify(&message, true);
        }
    }

    /// Changes the remembered settings and saves them when something changed.
    fn update_settings(&self, change: impl FnOnce(&mut Settings)) {
        if let Err(error) = self.settings.set(change) {
            self.log("WARN", format!("Could not save the settings: {error}"));
        }
    }

    /// Writes the current window size into the settings.
    fn remember_window_size(&self) {
        let size = self.window.upgrade().map(|w| {
            let window = w.window();
            let logical = window.size().to_logical(window.scale_factor());
            [logical.width, logical.height]
        });
        if let Some(size) = size {
            self.update_settings(|s| s.window_size = Some(size));
        }
    }

    /// Rebuilds the design picker for the current filter.
    fn refresh_designs(&self) {
        let filter = self
            .with_c(|c| c.get_design_filter().to_string())
            .unwrap_or_default();
        let items = models::filter_designs(&self.designs.borrow(), &filter);
        self.with_c(|c| c.set_designs(ModelRc::new(VecModel::from(items))));
    }

    fn set_chart_size(&self, index: i32, width: f32, height: f32) {
        if let Some(kind) = ChartKind::from_index(index) {
            let mut sizes = self.chart_sizes.get();
            sizes[kind.index()] = LogicalSize::new(width, height);
            self.chart_sizes.set(sizes);
        }
    }

    /// The timer coalesces layout and worker changes before touching the visible Slint rows.
    fn refresh_charts(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let visible = match window.get_chart_tab() {
            0 => &[ChartKind::Reward][..],
            1 => &ChartKind::GRID[..],
            _ => return,
        };
        let scale = window.window().scale_factor();
        let c = window.global::<TrainingController>();
        let recent = c.get_chart_recent();
        let sizes = self.chart_sizes.get();
        for &kind in visible {
            let size = sizes[kind.index()];
            let physical = size.to_physical(scale);
            if physical.width == 0 || physical.height == 0 {
                continue;
            }
            let view = ChartView {
                logical: (size.width.to_bits(), size.height.to_bits()),
                physical: (physical.width, physical.height),
                scale_bits: scale.to_bits(),
                recent,
            };
            let chart = self.charts.borrow_mut().refresh(kind, view);
            if let Some(chart) = chart {
                if kind == ChartKind::Reward {
                    c.set_reward_chart(chart);
                } else {
                    self.chart_grid.set_row_data(kind.index() - 1, chart);
                }
            }
        }
    }

    /// Pushes the warning and error counts of the console.
    fn sync_log_counts(&self) {
        let (warnings, errors) = self.logs.borrow().counts();
        self.with_c(|c| {
            c.set_warning_count(apply::clamp_i32(warnings));
            c.set_error_count(apply::clamp_i32(errors));
        });
        self.logs_dirty.set(false);
    }

    /// Whether an imported run is on screen.
    fn viewing_import(&self) -> bool {
        self.with_c(viewing_import).unwrap_or(false)
    }
}

// Each adapter accepts the controller borrowed from the current window upgrade.
fn viewing_import(controller: &TrainingController<'_>) -> bool {
    controller.get_viewing_import()
}
