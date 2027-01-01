//! Launching the real app on Slint's testing backend and tearing it down.
//!
//! The backend itself (mock time, [`wait_until`], [`settle`]) is `uiprobe`'s `backend` module,
//! re-exported here; [`pump`] advances it in small steps. Timers and animations advance only through [`pump`],
//! while work done by the app's own threads (library load, solves, searches) runs in real time
//! and hands its results back through the event queue, which [`pump`] drains.
//!
//! The launch and shutdown sequence stays Pleochroma's own (the generic `Ctx::launch` pumps less
//! and only hides windows): 80 ms of launch pumping, a close through
//! `harness_support::close_all_windows`, and the wait for the design library handle to be let go.

use super::{
    profile::{Profile, ProfileExt, SettingsSeed},
    query::WindowView,
    waits::WORKER,
};
use crate::{
    EditorModel, MainWindow,
    bridge::remote::hdr_asset::{reopen_hdr_queue, require_hdr_queue_drained, stop_hdr_queue},
    gui::MainWindowHandle,
    harness_effects::{
        left_open_problem,
        relaunch::{Data, Relaunch, relaunch},
        window_work::window_work_finding,
    },
    harness_privacy,
    harness_support::{
        self,
        view_workers::{MetricsDrain, MetricsRetirement, PendingWorkers, ViewWorkers},
    },
};
use slint::ComponentHandle;
use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use uiprobe::{backend::wait_until_labeled, timing};

pub use uiprobe::backend::{drain_events, settle, wait_until};

/// The longest step [`pump`] advances the mock time by.
const PUMP_STEP_MS: u64 = 50;

/// Advances mock time by `ms` and runs what the app's threads have queued.
///
/// In steps, as time passes in the app: one jump would fire a repeating timer once, before the
/// window has dropped what a callback just closed, and the watcher of the keyboard would miss it.
pub fn pump(ms: u64) {
    let mut left = ms;
    loop {
        let step = left.min(PUMP_STEP_MS);
        uiprobe::backend::pump(step);
        left -= step;
        if left == 0 {
            return;
        }
    }
}

/// Window size used by default (a common laptop screen).
pub const DEFAULT_SIZE: (u32, u32) = (1366, 768);
/// The main window's declared minimum size.
pub const MINIMUM_SIZE: (u32, u32) = (720, 480);

/// How long a shutdown waits for the last holder of the design library handle to let go.
const DATABASE_RELEASE_WAIT: Duration = Duration::from_secs(10);
const VIEW_WORKERS_WAIT: Duration = Duration::from_secs(10);

/// How long a launch waits for the look for a design to offer.
const STARTUP_LOOK_WAIT: Duration = Duration::from_secs(10);

fn finish_metrics_drain(
    workers: &ViewWorkers,
    ticket: &MetricsRetirement,
    pending: PendingWorkers,
) -> Option<bool> {
    let remaining = ticket.admit(pending, Instant::now(), WORKER, VIEW_WORKERS_WAIT)?;
    let mut progress = MetricsDrain::Waiting;
    let stopped = wait_until_labeled("view-metrics-release", remaining, || {
        let pending = workers.pending_for_shutdown(Some(ticket));
        progress = ticket.progress(pending, Instant::now(), WORKER, VIEW_WORKERS_WAIT);
        progress != MetricsDrain::Waiting
    });
    Some(stopped && progress == MetricsDrain::Drained)
}

/// The running application: the real [`MainWindowHandle`] built by the real wiring.
pub struct HarnessApp {
    handle: Option<MainWindowHandle>,
    view_workers: Option<ViewWorkers>,
    /// Which launch of the run this is (1, 2, ...); 0 for an app that never started.
    launch_id: usize,
    /// What the last shutdown found wrong: a window that stayed open, a database handle
    /// that was not let go. [`HarnessApp::take_shutdown_problems`] hands them to the report.
    shutdown_problems: Vec<String>,
}

/// How many apps the run has launched (per-launch diagnostics are keyed by it).
static LAUNCHES: AtomicUsize = AtomicUsize::new(0);

impl HarnessApp {
    /// An app that is not running yet; [`HarnessApp::relaunch`] starts it.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            handle: None,
            view_workers: None,
            launch_id: 0,
            shutdown_problems: Vec::new(),
        }
    }

    /// What the shutdowns since the last call found wrong, each as one sentence; empty when every
    /// close and release finished in time.
    pub fn take_shutdown_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.shutdown_problems)
    }

    /// Which launch of the run this app is; a later launch has a later id.
    #[must_use]
    pub const fn launch_id(&self) -> usize {
        self.launch_id
    }

    /// Whether there is no main window (never launched, shut down, or the last launch failed).
    #[must_use]
    pub const fn is_shut_down(&self) -> bool {
        self.handle.is_none()
    }

    /// Builds and shows the main window at [`DEFAULT_SIZE`], running `observe` after the window is
    /// built and shown and before the first event-loop turn (nothing has been pumped yet).
    fn launch_observed(&mut self, observe: impl FnOnce(&MainWindow)) -> Result<(), String> {
        self.require_workers_drained_for_relaunch()?;
        reopen_hdr_queue().map_err(str::to_owned)?;
        self.view_workers = Some(ViewWorkers::begin());
        let launched = catch_unwind(AssertUnwindSafe(|| {
            timing::time("launch", || {
                let handle = crate::gui::build_main_window().map_err(|e| format!("{e:#}"))?;
                self.handle = Some(handle);
                self.ui().show().map_err(|e| e.to_string())?;
                self.launch_id = LAUNCHES.fetch_add(1, Ordering::Relaxed) + 1;
                observe(self.ui());
                self.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
                pump(50);
                self.wait_for_the_startup_look();
                Ok(())
            })
        }));
        match launched {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => {
                self.abandon_launch();
                Err(error)
            }
            Err(panic) => {
                self.abandon_launch();
                resume_unwind(panic)
            }
        }
    }

    fn abandon_launch(&mut self) {
        if self.handle.is_none()
            && self
                .view_workers
                .as_ref()
                .is_some_and(|workers| !workers.started().is_empty())
        {
            // A panic inside window construction can leave workers behind before
            // build_main_window gives the harness its handle.
            harness_support::stop_registered_viewport();
            harness_support::release_window_state();
            pump(20);
        }
        self.shutdown();
    }

    /// The viewport and Solid worker roles started by this launch.
    #[must_use]
    pub fn view_worker_roles(&self) -> Vec<&'static str> {
        self.view_workers.as_ref().map_or_else(Vec::new, ViewWorkers::started)
    }

    /// Whether this launch's viewport and Solid workers finished during shutdown.
    #[must_use]
    pub const fn view_workers_drained(&self) -> bool {
        self.view_workers.is_none()
    }

    /// Waits until the look for a design to offer has ended, which the welcome dialog and the
    /// start-up questions wait for too.
    ///
    /// Not while a scenario holds the look. An app that never ends it shows neither, which is
    /// what the scenarios of those dialogs report.
    fn wait_for_the_startup_look(&self) {
        let editor = self.ui().global::<EditorModel>();
        wait_until_labeled("startup-look", STARTUP_LOOK_WAIT, || {
            !editor.get_startup_restore_pending() || harness_support::STARTUP_SCANS.is_closed()
        });
        pump(PUMP_STEP_MS);
    }

    /// The main window.
    ///
    /// # Panics
    ///
    /// When the app was shut down.
    #[must_use]
    pub const fn ui(&self) -> &MainWindow {
        &self.handle.as_ref().expect("the app is shut down").ui
    }

    /// The main window as a queryable view with its current size.
    #[must_use]
    pub fn main_view(&self) -> WindowView {
        WindowView::of("MainWindow", self.ui())
    }

    /// Resizes the main window (logical pixels) and lets the layout settle.
    pub fn set_size(&self, width: u32, height: u32) {
        self.ui()
            .window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        pump(30);
    }

    /// Requests the normal Close, retires the window, and waits for its view threads and HDR decoder.
    /// An incomplete view-worker drain gets another ordinary wait. A failed HDR drain blocks relaunch.
    pub fn shutdown(&mut self) {
        let metrics = self
            .view_workers
            .as_ref()
            .and_then(ViewWorkers::retire_metrics);
        if let Some(handle) = self.handle.take() {
            timing::time("shutdown", || self.retire(handle));
        }
        self.drain_view_workers(metrics.as_ref());
        if let Err(problem) = timing::time("hdr-decode-drain", stop_hdr_queue)
            && !self.shutdown_problems.iter().any(|known| known == problem)
        {
            self.shutdown_problems.push(problem.to_owned());
        }
    }

    fn retire(&mut self, handle: MainWindowHandle) {
        // A pass that pressed "Optimize" leaves its search running: the worker thread owns
        // its copy of the design and stops only when asked, so it outlives the window, and
        // it takes every core of the machine from the pieces that run beside and after it.
        // The Cancel button's callback asks it to stop at its next checkpoint; with no
        // search running the call only sets a status text on a window about to close.
        handle.ui.global::<EditorModel>().invoke_optimize_cancel();
        // Presses Discard when the close question opens, so a dirty design cannot keep the
        // window (and its render thread) alive. A close the app refused is a problem of its
        // own.
        self.shutdown_problems.extend(
            harness_support::close_all_windows(&handle)
                .into_iter()
                .map(left_open_problem),
        );
        self.shutdown_problems.extend(window_work_finding(
            &harness_support::take_window_thread_work(),
        ));
        harness_support::retire_main_window(&handle);
        drop(handle);
        pump(20);
        // The thread-locals of the app still hold this window's database, editor state and
        // settings writer: let them go before the profile is wiped.
        harness_support::release_window_state();
        pump(20);
        // Background threads (the thumbnail decoder, a finishing library load) drop their
        // clone of the database handle some milliseconds after they are told to stop; the
        // file is only closed, and deletable on Windows, once the last one is gone. Wait
        // for that instead of racing it. The wait stays the same after a shutdown that had
        // survivors: a rare slow release in one scenario must not shorten the patience of
        // every later scenario in the same worker.
        if !wait_until_labeled(
            "db-release-wait",
            DATABASE_RELEASE_WAIT,
            harness_support::database_released,
        ) {
            self.shutdown_problems.push(format!(
                "the design library handle was still held {} ms after the close",
                DATABASE_RELEASE_WAIT.as_millis()
            ));
        }
        if harness_support::report_shutdown_leftovers() {
            self.shutdown_problems
                .push("the window or the database handle survived the shutdown".to_string());
        }
    }

    fn drain_view_workers(&mut self, metrics: Option<&MetricsRetirement>) {
        let Some(workers) = &self.view_workers else {
            return;
        };
        workers.end();
        let mut pending = PendingWorkers::Other;
        let mut released = wait_until_labeled("view-workers-release", VIEW_WORKERS_WAIT, || {
            pending = workers.pending_for_shutdown(metrics);
            pending == PendingWorkers::Drained
        });
        if !released
            && let Some(metrics_released) =
                metrics.and_then(|ticket| finish_metrics_drain(workers, ticket, pending))
        {
            released = metrics_released;
            if !released {
                self.shutdown_problems.push(
                    "the closing window's metrics evaluation or worker did not drain within its own budget"
                        .to_string(),
                );
            }
        }
        self.shutdown_problems.extend(
            workers
                .take_panicked()
                .into_iter()
                .map(|name| format!("the {name} worker panicked before exiting")),
        );
        if released {
            self.view_workers = None;
        } else if let Err(problem) = self.require_view_workers_drained()
            && !self.shutdown_problems.contains(&problem)
        {
            self.shutdown_problems.push(problem);
        }
    }

    fn require_view_workers_drained(&self) -> Result<(), String> {
        if let Some(workers) = &self.view_workers {
            let pending = workers.remaining();
            if !pending.is_empty() {
                return Err(format!(
                    "the window's view workers are still running: {}",
                    pending.join(", ")
                ));
            }
        }
        Ok(())
    }

    fn require_workers_drained_for_relaunch(&self) -> Result<(), String> {
        self.require_view_workers_drained()?;
        require_hdr_queue_drained().map_err(str::to_owned)
    }

    /// Shuts down the app, wipes its persisted data, seeds the settings and starts it.
    ///
    /// # Errors
    ///
    /// The launch error.
    pub fn relaunch(&mut self, profile: &Profile, seed: &SettingsSeed) -> Result<(), String> {
        self.relaunch_with(profile, seed, |_| Ok(()))
    }

    /// Relaunches with fresh settings and installs fixtures before starting the new app.
    ///
    /// # Errors
    ///
    /// The installation or launch error.
    pub fn relaunch_with(
        &mut self,
        profile: &Profile,
        seed: &SettingsSeed,
        install: impl FnOnce(&Profile) -> Result<(), String>,
    ) -> Result<(), String> {
        self.relaunch_observed(profile, seed, install, |_| ())
    }

    /// Relaunches with fixtures and an observation before the first event-loop turn.
    ///
    /// # Errors
    ///
    /// The installation or launch error.
    pub fn relaunch_observed(
        &mut self,
        profile: &Profile,
        seed: &SettingsSeed,
        install: impl FnOnce(&Profile) -> Result<(), String>,
        observe: impl FnOnce(&MainWindow),
    ) -> Result<(), String> {
        timing::time("relaunch", || {
            relaunch(
                Data::Fresh(seed),
                &mut Relauncher {
                    app: self,
                    profile: Some(profile),
                    prepare: Some(|| install(profile)),
                    observe: Some(observe),
                },
            )
        })
    }

    /// Restarts the app with its persisted data and runs `between` while it is closed.
    ///
    /// # Errors
    ///
    /// The error from `between` or from the launch.
    pub fn restart(&mut self, between: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        timing::time("relaunch", || {
            relaunch(
                Data::Kept,
                &mut Relauncher {
                    app: self,
                    profile: None,
                    prepare: Some(between),
                    observe: Some(|_: &MainWindow| ()),
                },
            )
        })
    }

    /// The wipe step of a relaunch: shuts the app down and wipes everything it persisted.
    ///
    /// Returns what the shutdowns found wrong; [`Self::start_wiped`] moves it on to the new
    /// launch.
    ///
    /// # Errors
    ///
    /// Returns a shutdown error before wiping if view workers are still running or HDR did not drain.
    pub fn wipe_for_relaunch(&mut self, profile: &Profile) -> Result<Vec<String>, String> {
        self.shutdown();
        self.require_workers_drained_for_relaunch()?;
        let problems = self.take_shutdown_problems();
        profile.wipe_app_data();
        Ok(problems)
    }

    /// The reseed step of a relaunch: writes the settings of `seed` and drops queued picker
    /// answers, so a stale one cannot answer the next launch's dialog. Faults and holds are not
    /// reset here: each is a guard of its scenario.
    pub fn reseed(profile: &Profile, seed: &SettingsSeed) {
        profile.seed_settings(seed);
        harness_support::clear_picker_answers();
    }

    /// The launch step of a relaunch. `problems` of the shutdown before it move on to the new
    /// launch, where `check_health` reports them; a failed launch names them in its error.
    ///
    /// # Errors
    ///
    /// The launch error.
    pub fn start_wiped(
        &mut self,
        problems: Vec<String>,
        observe: impl FnOnce(&MainWindow),
    ) -> Result<(), String> {
        self.shutdown_problems.extend(problems);
        match self.launch_observed(observe) {
            Ok(()) => Ok(()),
            Err(e) if self.shutdown_problems.is_empty() => Err(e),
            Err(e) => Err(format!(
                "{e} (the shutdown before it: {})",
                self.shutdown_problems.join("; ")
            )),
        }
    }

    /// Reads the newest warning or error, then the main window's latest message; a text that
    /// holds one of `words` is replaced by the privacy finding.
    #[must_use]
    pub fn error_notice(&self, words: &[String]) -> Option<(String, String)> {
        let (kind, text) = harness_support::message_seams::read_notice(&self.handle.as_ref()?.ui)?;
        Some((kind, harness_privacy::safe_text(words, &text, "a toast")))
    }

    /// Dismisses the notice that [`Self::error_notice`] would return.
    pub fn clear_notice(&self) {
        if let Some(handle) = self.handle.as_ref() {
            harness_support::message_seams::clear_notice(&handle.ui);
        }
    }

    /// Whether the main window is still alive and shown.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|h| h.ui.window().is_visible())
    }
}

struct Relauncher<'a, P, O> {
    app: &'a mut HarnessApp,
    profile: Option<&'a Profile>,
    prepare: Option<P>,
    observe: Option<O>,
}

impl<P, O> Relaunch<&SettingsSeed> for Relauncher<'_, P, O>
where
    P: FnOnce() -> Result<(), String>,
    O: FnOnce(&MainWindow),
{
    fn problems(&mut self) -> &mut Vec<String> {
        &mut self.app.shutdown_problems
    }

    fn shut_down(&mut self) -> Result<(), String> {
        self.app.shutdown();
        self.app.require_workers_drained_for_relaunch()
    }

    fn wipe(&mut self) {
        if let Some(profile) = self.profile {
            profile.wipe_app_data();
        }
    }

    fn seed(&mut self, seed: &SettingsSeed) {
        if let Some(profile) = self.profile {
            profile.seed_settings(seed);
        }
    }

    fn clear_answers(&mut self) {
        harness_support::clear_picker_answers();
    }

    fn prepare(&mut self) -> Result<(), String> {
        self.prepare.take().map_or(Ok(()), |prepare| prepare())
    }

    fn launch(&mut self) -> Result<(), String> {
        let observe = self.observe.take();
        self.app.launch_observed(|ui| {
            if let Some(observe) = observe {
                observe(ui);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::HarnessApp;

    #[test]
    fn a_closed_app_has_no_message() {
        let app = HarnessApp::empty();
        assert_eq!(app.error_notice(&[]), None);
        app.clear_notice();
        assert!(!app.is_open());
    }
}
