//! The pattern figures of an Optimize result, measured off the UI thread.
//!
//! The four pattern rows under the picked candidate need the starting stone's
//! pattern figures once per run and the shown candidate's once per candidate. Each is a full
//! sensing under the grading tray ([`measure_stone_observed`], which also traces the tilt window), so it
//! never runs on the UI thread: [`begin`] and [`request_candidate`] spawn a worker, and its answer
//! comes back through `Weak::upgrade_in_event_loop` as the ghost solve's does
//! (`view::optimize_apply`).
//!
//! The outcomes are cached by candidate index in a thread-local (every reader and writer runs on
//! the event-loop thread). A run token stamps every job: an answer for an earlier run, or after
//! [`reset`], is dropped. Workers take [`GATE`] one at a time, so quick picks queue their sensings
//! rather than tracing side by side. Until a measurement has landed the rows are absent.

use crate::gui::messages::MessageKind;
use super::show_pattern_rows_note;
use crate::{
    MainWindow, OptimizeModel,
    gui::{
        editor::view::PatternRowFigures,
        show_toast,
        thread_start::{refusal_sentence, start_view_worker},
    },
};
use pleochroma::{
    color::metrics::{PATHS_TILT_RATING_DEFAULT_DEG, PatternFigures},
    geometry::meet_solver::{SolveError, SolveStrategy, SolvedTier},
    observation::{ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    AlignedMasts, Design, OptimizeCandidate, OptimizeResult,
    design::DesignSolveError,
    explore::sense::{SensedStone, measure_stone_observed},
};
use pleochroma_editor::{
    explore_view::observations::observation_status_text,
    material_lookup::design_stone_material,
    optimize_view::{PATTERN_ROWS_NOTE, build_candidate_preview_design},
    solve_policy::design_to_gpu_planes_from_solved,
};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Condvar, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Lets one sensing run at a time.
static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

struct PatternPermit;

impl PatternPermit {
    fn acquire(cancel: &AtomicBool) -> Option<Self> {
        let (held, changed) = &GATE;
        let mut busy = held.lock().unwrap_or_else(PoisonError::into_inner);
        while *busy && !cancel.load(Ordering::Acquire) {
            busy = changed.wait(busy).unwrap_or_else(PoisonError::into_inner);
        }
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        *busy = true;
        Some(Self)
    }
}

impl Drop for PatternPermit {
    fn drop(&mut self) {
        let (held, changed) = &GATE;
        *held.lock().unwrap_or_else(PoisonError::into_inner) = false;
        changed.notify_all();
    }
}

/// What the pattern rows read of one measured stone.
#[derive(Debug, Clone, Copy)]
struct StoneFigures {
    /// The rock stack's figures on the reported grid.
    pattern: PatternFigures,
    /// The face's Contrast (0 to 100) of the table-up pass, when it was traced.
    contrast: Option<f32>,
    /// Whether a geometric fit supplied one of the masts used for the optical measurement.
    estimated_geometry: bool,
}

type Outcome = Result<StoneFigures, ObservationStatus>;

/// What a worker measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// The design the run started from.
    Start,
    /// The candidate at this index of `OptimizeResult::candidates`.
    Candidate(usize),
}

/// Everything a worker needs, owned, so it can leave the UI thread.
struct Context {
    /// The design the run started from.
    design: Design,
    /// The candidates of the run.
    candidates: Vec<OptimizeCandidate>,
    /// The custom materials the run was started with: the measurement rates the stone the
    /// search rated, also after an edit of the material.
    custom: Arc<Vec<GemMaterial>>,
    /// The starting stone's solve, made once for the whole run by whichever job needs it first.
    base: OnceLock<Result<Vec<SolvedTier>, ObservationStatus>>,
    /// The run's sized material, made once from [`Self::base`].
    material: OnceLock<Result<GemMaterial, ObservationStatus>>,
    /// The token of the run this context belongs to (the UI harness counts base solves by it).
    run: u64,
}

impl Context {
    const fn new(
        design: Design,
        candidates: Vec<OptimizeCandidate>,
        custom: Arc<Vec<GemMaterial>>,
    ) -> Self {
        Self {
            design,
            candidates,
            custom,
            base: OnceLock::new(),
            material: OnceLock::new(),
            run: 0,
        }
    }

    /// This context for the run with token `run`.
    const fn for_run(mut self, run: u64) -> Self {
        self.run = run;
        self
    }

    /// The starting stone's solve. Every pick of the run shares it: a rapid series of picks
    /// solves the original once, not once per pick.
    fn base_solve(&self, cancel: &AtomicBool) -> Result<&[SolvedTier], ObservationStatus> {
        self.base
            .get_or_init(|| {
                #[cfg(feature = "ui-harness")]
                crate::harness_support::count_pattern_base_solve(self.run);
                solve_for_measurement(&self.design, cancel)
            })
            .as_deref()
            .map_err(|status| *status)
    }

    /// The run's material as the search rated with it: the design's selection resolved against
    /// the run's list of materials (no index is filled in; a design naming nothing usable is unavailable) and
    /// rated on the starting stone's planes.
    fn sized_material(&self, cancel: &AtomicBool) -> Result<&GemMaterial, ObservationStatus> {
        self.material
            .get_or_init(|| {
                let solved = self.base_solve(cancel)?;
                let planes = design_to_gpu_planes_from_solved(&self.design, solved);
                let material = design_stone_material(&self.design, &self.custom)
                    .map_err(|_| ObservationStatus::Failed(ObservationReason::MissingReference))?;
                Ok(material.rated(&self.design, &planes))
            })
            .as_ref()
            .map_err(|status| *status)
    }
}

/// The cache of the current run.
struct Run {
    /// The token of this run; a job answers for exactly one.
    id: u64,
    /// Stops this run's jobs when it is replaced or dropped.
    cancel: Arc<AtomicBool>,
    /// What the jobs measure from.
    context: Arc<Context>,
    /// The starting stone's completed observation.
    start: Option<Outcome>,
    /// The candidates' completed observations, by index.
    outcomes: BTreeMap<usize, Outcome>,
    /// The candidate indices a job was started for, so a repeated pick starts none.
    asked: BTreeSet<usize>,
    /// The starting stone's job could not start; the next pick asks for it again.
    start_unasked: bool,
}

impl Drop for Run {
    fn drop(&mut self) {
        let (held, changed) = &GATE;
        let _busy = held.lock().unwrap_or_else(PoisonError::into_inner);
        self.cancel.store(true, Ordering::Release);
        changed.notify_all();
    }
}

crate::gui::window_local::window_local! {
    static RUN: Option<Run>, holds: |_| false;

    static PATTERN_CLOSED: bool, holds: |_| false;
}

thread_local! {
    static NEXT_RUN: Cell<u64> = const { Cell::new(0) };
}

/// Starts the measurement of a run that has just finished: the starting stone and the candidate
/// at `first` (the one shown first).
///
/// A stale run starts no jobs. `custom` is the list the run was started with.
pub(super) fn begin(
    ui: &MainWindow,
    result: &OptimizeResult,
    design: &Design,
    custom: &Arc<Vec<GemMaterial>>,
    first: Option<usize>,
    stale: bool,
) {
    reset();
    if stale || result.candidates.is_empty() || PATTERN_CLOSED.peek(|closed| *closed) {
        return;
    }
    let id = NEXT_RUN.with(|cell| {
        let next = cell.get().wrapping_add(1);
        cell.set(next);
        next
    });
    let context = Arc::new(
        Context::new(design.clone(), result.candidates.clone(), Arc::clone(custom)).for_run(id),
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let mut targets = vec![Target::Start];
    let mut asked = BTreeSet::new();
    if let Some(index) = first.filter(|index| *index < result.candidates.len()) {
        targets.push(Target::Candidate(index));
        asked.insert(index);
    }
    RUN.set(Some(Run {
        id,
        cancel: Arc::clone(&cancel),
        context: Arc::clone(&context),
        start: None,
        outcomes: BTreeMap::new(),
        asked,
        start_unasked: false,
    }));
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_pattern_run(id);
    if spawn(ui, id, &context, &cancel, targets) {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::PATTERN_LANDINGS.opened(id);
    }
}

/// Starts the measurement of the candidate at `index`, unless it is measured or already asked for.
pub(super) fn request_candidate(ui: &MainWindow, index: usize) {
    let wanted = RUN.with_mut(|slot| {
        let run = slot.as_mut()?;
        let context = &run.context;
        if run.cancel.load(Ordering::Relaxed)
            || index >= context.candidates.len()
            || !run.asked.insert(index)
        {
            return None;
        }
        let mut targets = vec![Target::Candidate(index)];
        if std::mem::take(&mut run.start_unasked) {
            targets.insert(0, Target::Start);
        }
        Some((
            run.id,
            Arc::clone(context),
            Arc::clone(&run.cancel),
            targets,
        ))
    });
    if let Some((id, context, cancel, targets)) = wanted {
        spawn(ui, id, &context, &cancel, targets);
    }
}

/// Forgets that `targets` were asked for, after their job could not start.
fn unask(id: u64, targets: &[Target]) {
    RUN.with_mut(|slot| {
        let Some(run) = slot.as_mut().filter(|run| run.id == id) else {
            return;
        };
        for target in targets {
            match target {
                Target::Start => run.start_unasked = true,
                Target::Candidate(index) => {
                    run.asked.remove(index);
                }
            }
        }
    });
}

/// The figures of the starting stone and of the candidate at `selected`, once both have landed.
pub(super) fn figures_for(selected: Option<usize>) -> Option<PatternRowFigures> {
    let index = selected?;
    RUN.with(|slot| {
        let run = slot.as_ref()?;
        let start = run.start?.ok()?;
        let after = run.outcomes.get(&index)?.as_ref().ok()?;
        Some(PatternRowFigures {
            before: start.pattern,
            after: after.pattern,
            contrast: start.contrast.zip(after.contrast),
        })
    })
}

/// Shows the measurement conditions and any observation or geometry status for this pick.
pub(super) fn show_note(ui: &MainWindow, rows_shown: bool, selected: Option<usize>) {
    let details = note_for(selected);
    if details.is_empty() {
        show_pattern_rows_note(ui, rows_shown);
        return;
    }
    let note = if rows_shown {
        format!("{PATTERN_ROWS_NOTE} {details}")
    } else {
        details
    };
    ui.global::<OptimizeModel>().set_result_note(note.into());
}

fn note_for(selected: Option<usize>) -> String {
    let Some(index) = selected else {
        return String::new();
    };
    RUN.with(|slot| {
        let Some(run) = slot.as_ref() else {
            return String::new();
        };
        [
            ("Starting stone", run.start),
            ("Candidate", run.outcomes.get(&index).copied()),
        ]
        .into_iter()
        .filter_map(|(stone, outcome)| match outcome? {
            Ok(figures) if figures.estimated_geometry => {
                let status = ObservationStatus::Estimated(ObservationReason::FitFallback);
                Some(format!(
                    "{stone} geometry {}.",
                    observation_status_text(status)
                ))
            }
            Err(status) => Some(format!(
                "{stone} pattern observation {}.",
                observation_status_text(status)
            )),
            Ok(_) => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
    })
}

/// Forgets the cached outcomes and stops the jobs still running: a new run starts, the design was
/// replaced or the result went stale.
pub(super) fn reset() {
    RUN.set(None);
}

/// Stops every pattern job and refuses new jobs from late results after accepted close.
pub(in crate::gui::editor) fn stop_for_close() {
    PATTERN_CLOSED.set(true);
    reset();
}

/// Starts a worker for `targets`, in order.
fn spawn(
    ui: &MainWindow,
    id: u64,
    context: &Arc<Context>,
    cancel: &Arc<AtomicBool>,
    targets: Vec<Target>,
) -> bool {
    let ui_weak = ui.as_weak();
    let context = Arc::clone(context);
    let cancel = Arc::clone(cancel);
    let asked = targets.clone();
    // Replaced runs only raise their cancel flag. Keep the worker in its original window's
    // drain until it actually exits, even when the run itself is already gone.
    let started = start_view_worker("optimize-pattern", move || {
        measure_all(&context, &cancel, &targets, |target, outcome| {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                #[cfg(feature = "ui-harness")]
                crate::harness_support::PATTERN_LANDINGS
                    .deliver(id, &ui, move |ui| land(ui, id, target, outcome));
                #[cfg(not(feature = "ui-harness"))]
                let _ = land(&ui, id, target, outcome);
            });
        });
    });
    if let Err(error) = started {
        unask(id, &asked);
        let what = "The pattern of the candidate could not be measured";
        show_toast(ui, &refusal_sentence(what, &error), MessageKind::Error);
        return false;
    }
    true
}

/// Measures every target, one sensing at a time, and hands each answer to `deliver`.
///
/// Stops at the first target after `cancel` was raised.
fn measure_all(
    context: &Context,
    cancel: &AtomicBool,
    targets: &[Target],
    deliver: impl Fn(Target, Outcome),
) {
    let Some(_permit) = PatternPermit::acquire(cancel) else {
        return;
    };
    let material = context.sized_material(cancel);
    for &target in targets {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let outcome = match material {
            Ok(material) => measure_target(context, material, target, cancel),
            Err(status) => Err(status),
        };
        if cancel.load(Ordering::Acquire) {
            return;
        }
        deliver(target, outcome);
    }
}

fn solve_for_measurement(
    design: &Design,
    cancel: &AtomicBool,
) -> Result<Vec<SolvedTier>, ObservationStatus> {
    let solved = design.solve_while(cancel).map_err(|error| match error {
        DesignSolveError::MissingAnchor(_) => {
            ObservationStatus::Failed(ObservationReason::MissingReference)
        }
        DesignSolveError::Solve(SolveError::NonFiniteInput { .. }) => {
            ObservationStatus::Failed(ObservationReason::NonFinite)
        }
        DesignSolveError::Solve(SolveError::InvalidGear { .. }) => {
            ObservationStatus::Failed(ObservationReason::InvalidInput)
        }
        DesignSolveError::Solve(SolveError::Cancelled) => {
            ObservationStatus::Cancelled(ObservationReason::CallerStopped)
        }
        _ => ObservationStatus::Failed(ObservationReason::SolverFailed),
    })?;
    if solved
        .iter()
        .any(|tier| tier.strategy == SolveStrategy::Failed)
    {
        return Err(ObservationStatus::Failed(ObservationReason::SolverFailed));
    }
    Ok(solved)
}

/// The pattern figures of one stone and its geometry provenance, or the reason they are absent.
fn measure_target(
    context: &Context,
    material: &GemMaterial,
    target: Target,
    cancel: &AtomicBool,
) -> Outcome {
    let invalid = ObservationStatus::Failed(ObservationReason::InvalidInput);
    let built;
    let candidate_solve;
    let (design, solved) = match target {
        // The starting stone was solved once for the run.
        Target::Start => (&context.design, context.base_solve(cancel)?),
        Target::Candidate(index) => {
            let candidate = context.candidates.get(index).ok_or(invalid)?;
            built =
                build_candidate_preview_design(&context.design, candidate).map_err(|_| invalid)?;
            candidate_solve = solve_for_measurement(&built, cancel)?;
            (&built, candidate_solve.as_slice())
        }
    };
    let masts = AlignedMasts::try_new(design, solved).map_err(|_| invalid)?;
    let planes = design.planes_from_aligned(&masts);
    let stone = SensedStone::of(design, masts.as_slice(), &planes);
    let cancelled = || cancel.load(Ordering::Relaxed);
    let measured = measure_stone_observed(
        stone.finished(),
        material,
        PATHS_TILT_RATING_DEFAULT_DEG,
        None,
        &cancelled,
    )?;
    Ok(StoneFigures {
        pattern: measured.pattern,
        contrast: measured.table_up.aset.map(|aset| aset.contrast),
        estimated_geometry: solved
            .iter()
            .any(|tier| tier.strategy == SolveStrategy::LeastSquaresFallback),
    })
}

/// A worker's answer on the UI thread: caches it when it answers the current run, then redraws the
/// result table if the answer belongs to this pick. Returns whether it was cached.
fn land(ui: &MainWindow, id: u64, target: Target, outcome: Outcome) -> bool {
    let selected = ui.global::<OptimizeModel>().get_selected_candidate();
    let kept = keep_outcome(id, target, outcome);
    if kept
        && match target {
            Target::Start => true,
            Target::Candidate(index) => usize::try_from(selected).ok() == Some(index),
        }
    {
        super::refresh_pattern_rows(ui);
    }
    kept
}

fn keep_outcome(id: u64, target: Target, outcome: Outcome) -> bool {
    RUN.with_mut(|slot| {
        let Some(run) = slot.as_mut() else {
            return false;
        };
        if run.id != id || run.cancel.load(Ordering::Relaxed) {
            return false;
        }
        match target {
            Target::Start => run.start = Some(outcome),
            Target::Candidate(index) => {
                run.outcomes.insert(index, outcome);
            }
        }
        true
    })
}

#[cfg(test)]
mod tests;
