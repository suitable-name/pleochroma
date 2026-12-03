//! The pattern figures of an Optimize result, measured off the UI thread.
//!
//! The four pattern rows under the picked candidate (blueprint 2.8) need the starting stone's
//! pattern figures once per run and the shown candidate's once per candidate. Each is a full
//! sensing under the grading tray ([`measure_stone`], which also traces the tilt window), so it
//! never runs on the UI thread: [`begin`] and [`request_candidate`] spawn a worker, and its answer
//! comes back through `Weak::upgrade_in_event_loop` as the ghost solve's does
//! (`view::optimize_apply`).
//!
//! The figures are cached by candidate index in a thread-local (every reader and writer runs on
//! the event-loop thread). A run token stamps every job: an answer for an earlier run, or after
//! [`reset`], is dropped. Workers take [`GATE`] one at a time, so quick picks queue their sensings
//! rather than tracing side by side. Until a measurement has landed the rows are absent.

use super::names_unknown_custom_material;
use crate::{
    MainWindow,
    gui::editor::{
        material_lookup::{EditorMaterialLookup, resolved_gem_material},
        view::PatternRowFigures,
    },
};
use pleochroma::{
    color::metrics::{PATHS_TILT_RATING_DEFAULT_DEG, PatternFigures},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, MaterialSelection, OptimizeCandidate, OptimizeResult,
    explore::sense::{SensedStone, measure_stone},
};
use pleochroma_editor::{
    material_lookup::sized_material_for_optimize,
    optimize_view::{default_optimize_material_ri, try_build_candidate_preview_design},
    solve_policy::design_to_gpu_planes_from_solved,
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

/// Lets one sensing run at a time.
static GATE: Mutex<()> = Mutex::new(());

/// What the pattern rows read of one measured stone.
#[derive(Debug, Clone, Copy)]
struct StoneFigures {
    /// The rock stack's figures on the reported grid.
    pattern: PatternFigures,
    /// The face's Contrast (0 to 100) of the table-up pass, when it was traced.
    contrast: Option<f32>,
}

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
    /// The design's material with the refractive index filled in as the run filled it.
    selection: MaterialSelection,
    /// The candidates of the run.
    candidates: Vec<OptimizeCandidate>,
}

/// The cache of the current run.
struct Run {
    /// The token of this run; a job answers for exactly one.
    id: u64,
    /// Stops this run's jobs when it is replaced or dropped.
    cancel: Arc<AtomicBool>,
    /// What the jobs measure from.
    context: Arc<Context>,
    /// The starting stone, once measured.
    start: Option<StoneFigures>,
    /// The candidates measured so far, by index.
    measured: BTreeMap<usize, StoneFigures>,
    /// The candidate indices a job was started for, so a repeated pick starts none.
    asked: BTreeSet<usize>,
}

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
    static NEXT_RUN: Cell<u64> = const { Cell::new(0) };
    static LAST_RUN_HAD_TERM: Cell<bool> = const { Cell::new(false) };
}

/// Starts the measurement of a run that has just finished: the starting stone and the candidate
/// at `first` (the one shown first).
///
/// `stale` (the design changed during the run) and a design that names a custom catalogue material
/// (those live on the render context, which the panel does not hold) start nothing, so the rows
/// stay absent. `had_term` says whether the run scored a pattern term; the next time estimate reads
/// it.
pub(super) fn begin(
    ui: &MainWindow,
    result: &OptimizeResult,
    design: &Design,
    first: Option<usize>,
    stale: bool,
    had_term: bool,
) {
    reset();
    LAST_RUN_HAD_TERM.with(|cell| cell.set(had_term));
    if stale || result.candidates.is_empty() || names_unknown_custom_material(design) {
        return;
    }
    let mut selection = design.material.clone();
    let _ = default_optimize_material_ri(design, &mut selection, &[]);
    let context = Arc::new(Context {
        design: design.clone(),
        selection,
        candidates: result.candidates.clone(),
    });
    let id = NEXT_RUN.with(|cell| {
        let next = cell.get().wrapping_add(1);
        cell.set(next);
        next
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let mut targets = vec![Target::Start];
    let mut asked = BTreeSet::new();
    if let Some(index) = first.filter(|index| *index < result.candidates.len()) {
        targets.push(Target::Candidate(index));
        asked.insert(index);
    }
    RUN.with(|cell| {
        *cell.borrow_mut() = Some(Run {
            id,
            cancel: Arc::clone(&cancel),
            context: Arc::clone(&context),
            start: None,
            measured: BTreeMap::new(),
            asked,
        });
    });
    spawn(ui, id, &context, &cancel, targets);
}

/// Starts the measurement of the candidate at `index`, unless it is measured or already asked for.
pub(super) fn request_candidate(ui: &MainWindow, index: usize) {
    let wanted = RUN.with(|cell| {
        let mut slot = cell.borrow_mut();
        let run = slot.as_mut()?;
        if run.cancel.load(Ordering::Relaxed)
            || index >= run.context.candidates.len()
            || !run.asked.insert(index)
        {
            return None;
        }
        Some((run.id, Arc::clone(&run.context), Arc::clone(&run.cancel)))
    });
    if let Some((id, context, cancel)) = wanted {
        spawn(ui, id, &context, &cancel, vec![Target::Candidate(index)]);
    }
}

/// The figures of the starting stone and of the candidate at `selected`, once both have landed.
pub(super) fn figures_for(selected: Option<usize>) -> Option<PatternRowFigures> {
    let index = selected?;
    RUN.with(|cell| {
        let slot = cell.borrow();
        let run = slot.as_ref()?;
        let start = run.start?;
        let after = run.measured.get(&index)?;
        Some(PatternRowFigures {
            before: start.pattern,
            after: after.pattern,
            contrast: start.contrast.zip(after.contrast),
        })
    })
}

/// Forgets the cached figures and stops the jobs still running: a new run starts, the design was
/// replaced or the result went stale.
pub(super) fn reset() {
    RUN.with(|cell| {
        if let Some(run) = cell.borrow_mut().take() {
            run.cancel.store(true, Ordering::Relaxed);
        }
    });
}

/// Whether the last finished run scored a pattern term, for the next time estimate.
pub(super) fn last_run_had_term() -> bool {
    LAST_RUN_HAD_TERM.with(Cell::get)
}

/// Starts a worker for `targets`, in order.
fn spawn(
    ui: &MainWindow,
    id: u64,
    context: &Arc<Context>,
    cancel: &Arc<AtomicBool>,
    targets: Vec<Target>,
) {
    let ui_weak = ui.as_weak();
    let context = Arc::clone(context);
    let cancel = Arc::clone(cancel);
    thread::spawn(move || {
        measure_all(&context, &cancel, &targets, |target, figures| {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| land(&ui, id, target, figures));
        });
    });
}

/// Measures every target, one sensing at a time, and hands each answer to `deliver`.
///
/// Stops at the first target after `cancel` was raised. A stone that does not solve answers `None`.
fn measure_all(
    context: &Context,
    cancel: &AtomicBool,
    targets: &[Target],
    deliver: impl Fn(Target, Option<StoneFigures>),
) {
    let _gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(material) = sized_material(context) else {
        return;
    };
    for &target in targets {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        deliver(target, measure_target(context, &material, target, cancel));
    }
}

/// The run's material as the search rated with it: resolved from the design's selection and sized
/// by the starting stone's planes (see `optimize_solve::prepare_run_inputs`).
fn sized_material(context: &Context) -> Option<GemMaterial> {
    let solved = context.design.solve().ok()?;
    let planes = design_to_gpu_planes_from_solved(&context.design, &solved);
    let gem = resolved_gem_material(&context.selection, &EditorMaterialLookup::new(&[]));
    Some(sized_material_for_optimize(gem, &context.design, &planes))
}

/// The pattern figures of one stone, `None` when it does not solve or the run was cancelled.
fn measure_target(
    context: &Context,
    material: &GemMaterial,
    target: Target,
    cancel: &AtomicBool,
) -> Option<StoneFigures> {
    let built;
    let design = match target {
        Target::Start => &context.design,
        Target::Candidate(index) => {
            let candidate = context.candidates.get(index)?;
            built = try_build_candidate_preview_design(&context.design, candidate).ok()?;
            &built
        }
    };
    let solved = design.solve().ok()?;
    let planes = design.planes_from_solved(&solved);
    let stone = SensedStone::of(design, &solved, &planes);
    let cancelled = || cancel.load(Ordering::Relaxed);
    let measured = measure_stone(
        stone.finished(),
        material,
        PATHS_TILT_RATING_DEFAULT_DEG,
        None,
        &cancelled,
    )?;
    Some(StoneFigures {
        pattern: measured.pattern,
        contrast: measured.table_up.aset.map(|aset| aset.contrast),
    })
}

/// A worker's answer on the UI thread: caches it when it answers the current run, then redraws the
/// result table.
fn land(ui: &MainWindow, id: u64, target: Target, figures: Option<StoneFigures>) {
    let kept = RUN.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(run) = slot.as_mut().filter(|run| run.id == id) else {
            return false;
        };
        let Some(figures) = figures else {
            return false;
        };
        match target {
            Target::Start => run.start = Some(figures),
            Target::Candidate(index) => {
                run.measured.insert(index, figures);
            }
        }
        true
    });
    if kept {
        super::refresh_pattern_rows(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design() -> Design {
        pleochroma_editor::EditorSession::fresh().design
    }

    fn install(start: Option<StoneFigures>, measured: BTreeMap<usize, StoneFigures>) {
        RUN.with(|cell| {
            *cell.borrow_mut() = Some(Run {
                id: 1,
                cancel: Arc::new(AtomicBool::new(false)),
                context: Arc::new(Context {
                    design: design(),
                    selection: MaterialSelection::none(),
                    candidates: Vec::new(),
                }),
                start,
                measured,
                asked: BTreeSet::new(),
            });
        });
    }

    fn figures(contrast: Option<f32>) -> StoneFigures {
        StoneFigures {
            pattern: PatternFigures::default(),
            contrast,
        }
    }

    #[test]
    fn the_rows_wait_for_both_stones_and_carry_both_contrasts() {
        install(None, BTreeMap::from([(0, figures(Some(40.0)))]));
        assert!(figures_for(Some(0)).is_none(), "the start is missing");

        install(Some(figures(Some(41.0))), BTreeMap::new());
        assert!(figures_for(Some(0)).is_none(), "the candidate is missing");

        install(
            Some(figures(Some(41.0))),
            BTreeMap::from([(0, figures(Some(37.0)))]),
        );
        let shown = figures_for(Some(0)).expect("both landed");
        assert_eq!(shown.contrast, Some((41.0, 37.0)));
        assert!(figures_for(Some(1)).is_none(), "another candidate");
        assert!(figures_for(None).is_none(), "nothing picked");

        install(
            Some(figures(None)),
            BTreeMap::from([(0, figures(Some(37.0)))]),
        );
        assert_eq!(figures_for(Some(0)).expect("landed").contrast, None);
        reset();
    }

    #[test]
    fn a_reset_forgets_the_figures_and_raises_the_cancel_flag() {
        install(Some(figures(None)), BTreeMap::from([(0, figures(None))]));
        let cancel = RUN.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|run| Arc::clone(&run.cancel))
                .expect("installed")
        });
        reset();
        assert!(cancel.load(Ordering::Relaxed));
        assert!(figures_for(Some(0)).is_none());
    }

    #[test]
    fn a_worker_delivers_in_order_and_stops_once_cancelled() {
        let context = Context {
            design: design(),
            selection: MaterialSelection::none(),
            candidates: Vec::new(),
        };
        let cancel = AtomicBool::new(true);
        let delivered = RefCell::new(Vec::new());
        measure_all(
            &context,
            &cancel,
            &[Target::Start, Target::Candidate(0)],
            |target, _| delivered.borrow_mut().push(target),
        );
        assert_eq!(
            *delivered.borrow(),
            [] as [Target; 0],
            "nothing after the cancel"
        );
    }
}
