//! The GPU shader cache, built in the background as soon as the app starts.
//!
//! Path-Traced and Ray-Traced render on the graphics card, whose kernels must compile before the
//! first picture: one Ray-Traced kernel, and a set of Path-Traced kernels per material type.
//! Without this job the first render of each waits for that compile. This job compiles them up
//! front: Ray-Traced first, because its one kernel is quick, then Path-Traced.
//!
//! The live viewport renders on the backends this job warms ([`take_ray_backend`],
//! [`path_backend`]) instead of acquiring its own. On that shared device the job builds only what
//! the live view needs: the open stone's material type, in the variant its scene uses first (with
//! or without the tray), and only the kernel families of the viewport's own routes. The live view
//! finds them built, or waits at most one step behind the job.
//!
//! Every other kernel only fills the disk cache; [`job`] says how. Nothing runs while the
//! processor alone renders (Local Compute set to the CPU).
//!
//! The card (`ShaderCacheModel`) and a status-strip activity show the progress. While the job
//! runs, the picture's render stage names its step too ([`waiting_stage`]).
//!
//! This file holds the state both threads share and what the rest of the app calls. The parts:
//! [`progress`] (how far the build is), [`plan`] (what is built), [`job`] (the build itself) and
//! [`card`] (the card and its timer).

mod card;
#[cfg(feature = "ui-harness")]
mod harness;
mod job;
mod plan;
mod progress;

#[cfg(feature = "ui-harness")]
pub use harness::{ReportedBuild, report_a_build};
pub use progress::{Bar, BarState, Progress};

use crate::{
    MainWindow, bridge::render_thread::RenderContext, gui::thread_start::start_thread,
    settings::model::LocalComputeTarget,
};
use card::watch;
use plan::Plan;
use pleochroma::renderer::gpu_backend::{GpuBackend, whitted::WhittedGpuBackend};
use std::{
    io,
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// The job's state and the backends it hands to the live viewport.
#[derive(Default)]
struct Handoff {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    progress: Progress,
    /// The Ray-Traced backend is being acquired; its kernel compiles inside the acquisition.
    ray_pending: bool,
    /// The warmed Ray-Traced backend, until the viewport takes it.
    ray: Option<WhittedGpuBackend>,
    /// The Path-Traced device is being acquired.
    path_pending: bool,
    /// The Path-Traced backend the job warms, shared with the viewport.
    path: Option<Arc<GpuBackend>>,
}

impl Handoff {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state and wakes every waiter.
    fn update(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.changed.notify_all();
    }

    /// Waits while `pending` holds, then reads or takes with `then`.
    fn after<T>(&self, pending: impl Fn(&State) -> bool, then: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        while pending(&state) {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let value = then(&mut state);
        drop(state);
        value
    }

    fn progress(&self) -> Progress {
        self.lock().progress
    }
}

/// Clears what the job left pending, also when it unwinds, so no viewport waits forever.
struct Finish<'a>(&'a Handoff);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.update(|state| {
            state.ray_pending = false;
            state.path_pending = false;
            state.progress.running = false;
        });
    }
}

static HANDOFF: LazyLock<Handoff> = LazyLock::new(Handoff::default);
/// Set when the main window closes: the job stops after its current step.
static CANCEL: AtomicBool = AtomicBool::new(false);

/// The warmed Ray-Traced backend, once. Waits while the job is still acquiring it. `None` when
/// the job did not start, its device failed, or the backend was taken before.
#[must_use]
pub fn take_ray_backend() -> Option<WhittedGpuBackend> {
    HANDOFF.after(|state| state.ray_pending, |state| state.ray.take())
}

/// The Path-Traced backend the job warms, shared. Waits while the job is still acquiring it.
/// `None` when the job did not start or its device failed.
#[must_use]
pub fn path_backend() -> Option<Arc<GpuBackend>> {
    HANDOFF.after(|state| state.path_pending, |state| state.path.clone())
}

/// The render stage while no sample has landed and the job builds: its step. `None` once it
/// is done (or when it never ran).
#[must_use]
pub fn waiting_stage() -> Option<String> {
    HANDOFF.progress().stage_text()
}

/// Stops the job after its current step. Called when the main window has closed; a compile
/// already in the driver runs to its end.
pub fn cancel() {
    CANCEL.store(true, Ordering::Release);
}

/// Starts the job in the background, and the UI that reports it. Once per process, from the
/// main window's setup. A build without the `gpu` feature has no kernels to build, and with Local
/// Compute set to the CPU no device is opened.
pub fn start(ui: &MainWindow, ctx: &Arc<Mutex<RenderContext>>) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !cfg!(feature = "gpu") {
        return;
    }
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    // The UI harness drives the window itself: a background compile would make its timings and
    // pictures depend on the driver's cache. A harness build started as the app builds it.
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::seams_armed()
        || crate::harness_support::viewport_rendering_disabled()
    {
        return;
    }
    let plan = {
        let ctx = ctx.lock().unwrap_or_else(PoisonError::into_inner);
        if ctx.local_compute_target == LocalComputeTarget::Cpu {
            return;
        }
        let plan = Plan::from_context(&ctx);
        drop(ctx);
        plan
    };
    // Pending from the start: a viewport that asks before the job reaches a renderer waits for
    // the job's device instead of compiling the same kernels on a second one.
    HANDOFF.update(|state| {
        state.progress.running = true;
        state.ray_pending = true;
        state.path_pending = true;
    });
    let baseline = GpuBackend::fresh_pipeline_compiles();
    if let Err(error) = spawn_build(&HANDOFF, plan) {
        tracing::warn!(
            %error,
            "could not start the shader cache build; the renderers build their kernels on first use"
        );
        drop(Finish(&HANDOFF));
        return;
    }
    watch(ui, baseline);
}

/// Starts the thread that builds the cache and hands its backends over through `handoff`.
fn spawn_build(handoff: &'static Handoff, plan: Plan) -> io::Result<()> {
    start_thread("shader-cache", move || job::run(handoff, &plan, &CANCEL)).map(drop)
}

#[cfg(test)]
mod tests;
