//! The run thread of Design Paths: a worker that calls the engine and a ticker that reports.
//!
//! It follows the Optimize run (`optimize_solve`): two `std::thread` threads per run, a 250 ms
//! ticker that alone asks the event loop for a redraw, and the result back through
//! `Weak::upgrade_in_event_loop`. The hooks the engine gets are called from its lane threads, so
//! they only write into a mutex-guarded record; they never touch Slint.
//!
//! Every call into `pleochroma_cut_core::explore`'s search is in this file ([`run_engine`]).

use super::state::RunProgress;
use crate::{
    MainWindow,
    gui::{
        batch::pattern_score::RemoteScorer,
        editor::material_lookup::{EditorMaterialLookup, resolved_gem_material},
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, MaterialSelection,
    explore::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult, ExploreRun,
        PathId, SenseResult, explore_design_run, explore_further_run,
        score::{FinalScorer, LocalScorer},
    },
};
use pleochroma_editor::{
    material_lookup::sized_material_for_optimize, solve_policy::design_to_gpu_planes_from_solved,
};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Progress redraw interval, as Optimize's.
const TICK_INTERVAL: Duration = Duration::from_millis(250);

/// A run to start, everything cloned so it can leave the UI thread.
pub(super) struct RunRequest {
    /// The base design: the open design, or the design of the path explored from.
    pub design: Design,
    /// The design's material selection, with the refractive index filled in.
    pub selection: MaterialSelection,
    /// The catalogue's custom materials the selection may name.
    pub custom: Vec<GemMaterial>,
    /// The material of an earlier level of the chain (explore further keeps the first one).
    pub material: Option<GemMaterial>,
    /// The request of the run.
    pub config: ExploreConfig,
    /// What the run may change.
    pub options: ExploreOptions,
    /// The render server as the final scorer, when one is set.
    pub remote: Option<Arc<RemoteScorer>>,
    /// The result and path explored from; `None` for a first-level run.
    pub further: Option<(Arc<ExploreResult>, PathId)>,
}

/// What the ticker reports to the UI thread.
#[derive(Debug, Clone)]
pub(super) struct Tick {
    /// How far the run is.
    pub progress: RunProgress,
    /// The base sensing, once stage 1 ended (delivered once).
    pub base: Option<Arc<SenseResult>>,
    /// The render server gave up: the sentence shows until the run ends.
    pub gave_up: bool,
}

/// What the worker returns.
pub(super) struct Outcome {
    /// The result; `None` for an explore further whose path is not in the earlier result.
    pub result: Option<ExploreResult>,
    /// The material the run rated in.
    pub material: GemMaterial,
    /// The run took this long.
    pub elapsed: Duration,
    /// The render server gave up during the run.
    pub gave_up: bool,
}

/// The record the engine's hooks write.
#[derive(Default)]
struct Shared {
    progress: RunProgress,
    base: Option<Arc<SenseResult>>,
    base_sent: bool,
}

/// Starts the worker and the ticker of `request`; the ticker calls `on_tick` and the worker
/// `on_done`, both on the UI thread, both with `epoch`.
///
/// Returns the run's cancel flag.
pub(super) fn spawn(
    ui_weak: slint::Weak<MainWindow>,
    request: RunRequest,
    epoch: u64,
    on_tick: fn(&MainWindow, u64, Tick),
    on_done: fn(&MainWindow, u64, Outcome),
) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Mutex::new(Shared::default()));
    let done = Arc::new(AtomicBool::new(false));
    let remote = request.remote.clone();
    {
        let (shared, done, remote) = (Arc::clone(&shared), Arc::clone(&done), remote.clone());
        let ticker_ui = ui_weak.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(TICK_INTERVAL);
                if done.load(Ordering::Relaxed) {
                    break;
                }
                let tick = take_tick(&shared, remote.as_deref());
                let _ = ticker_ui.upgrade_in_event_loop(move |ui| on_tick(&ui, epoch, tick));
            }
        });
    }
    let worker_cancel = Arc::clone(&cancel);
    thread::spawn(move || {
        let started = Instant::now();
        let (result, material) = run_engine(&request, &worker_cancel, &shared);
        done.store(true, Ordering::Relaxed);
        let outcome = Outcome {
            result,
            material,
            elapsed: started.elapsed(),
            gave_up: remote.as_deref().is_some_and(RemoteScorer::gave_up_seen),
        };
        let _ = ui_weak.upgrade_in_event_loop(move |ui| on_done(&ui, epoch, outcome));
    });
    cancel
}

/// The ticker's report: the progress, the base once, and whether the server gave up.
fn take_tick(shared: &Mutex<Shared>, remote: Option<&RemoteScorer>) -> Tick {
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    let base = if guard.base_sent {
        None
    } else {
        let base = guard.base.clone();
        guard.base_sent = base.is_some();
        base
    };
    Tick {
        progress: guard.progress,
        base,
        gave_up: remote.is_some_and(RemoteScorer::gave_up_seen),
    }
}

/// The material a run rates in: resolved from the selection and sized by the design's planes, as
/// Optimize's run does (`optimize_solve::prepare_run_inputs`). Solves the design, so a worker calls
/// it.
#[must_use]
pub(super) fn sized_material(
    design: &Design,
    selection: &MaterialSelection,
    custom: &[GemMaterial],
) -> GemMaterial {
    let lookup = EditorMaterialLookup::new(custom);
    let gem = resolved_gem_material(selection, &lookup);
    let planes = design
        .solve()
        .map_or_default(|solved| design_to_gpu_planes_from_solved(design, &solved));
    sized_material_for_optimize(gem, design, &planes)
}

/// The material of `request`: the chain's own when it has one, else sized afresh.
fn run_material(request: &RunRequest) -> GemMaterial {
    request
        .material
        .clone()
        .unwrap_or_else(|| sized_material(&request.design, &request.selection, &request.custom))
}

/// The one place the app calls the engine's entry points: contract 3.6.
///
/// The final scoring goes to the render server when `request.remote` is set (the server's own
/// retry and the search's fall back to this computer are inside the engine), else to
/// [`LocalScorer`].
fn run_engine(
    request: &RunRequest,
    cancel: &AtomicBool,
    shared: &Mutex<Shared>,
) -> (Option<ExploreResult>, GemMaterial) {
    let material = run_material(request);
    let cancelled = || cancel.load(Ordering::Relaxed);
    let on_progress = |event: ExploreProgress| {
        shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .progress
            .apply(event);
    };
    let on_base = |sense: &SenseResult| {
        let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.base = Some(Arc::new(sense.clone()));
    };
    let hooks = ExploreHooks {
        cancel: &cancelled,
        on_progress: &on_progress,
        on_base: &on_base,
    };
    let local = LocalScorer;
    let scorer: &dyn FinalScorer = match &request.remote {
        Some(remote) => &**remote,
        None => &local,
    };
    let run = ExploreRun {
        config: &request.config,
        options: &request.options,
        extra: &[],
        hooks: &hooks,
        scorer,
    };
    let result = match &request.further {
        Some((earlier, from)) => explore_further_run(earlier, *from, &material, &run),
        None => Some(explore_design_run(&request.design, &material, &run)),
    };
    (result, material)
}
