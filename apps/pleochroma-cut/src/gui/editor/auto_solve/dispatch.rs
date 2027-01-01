//! The background solve of a `Design` snapshot: its worker, its "Solving..." banner and
//! Cancel. Also re-exports the cancellable-solve and plane-cap helpers.

use super::{
    apply::{BackgroundSolveResult, FrameRadius, UnsolvedTexts, apply_background_solve_result},
    run::{self, Running},
    runtime::{self, RUNTIME},
    scheduling::LiveDesign,
};
use crate::{
    EditorModel, MainWindow, OptimizeModel, SolverState,
    bridge::{render_effects::surface_table, render_thread::RenderContext},
    gui::{
        editor::{
            state::{
                design_to_gpu_planes, status_text_and_is_problem, tier_items, yield_report_texts,
            },
            view::{PanelLook, SolvedPanel, ToolCheck},
        },
        latest_worker::{LatestWorker, Turn},
        long_jobs::{self, JobSpec},
        messages::MessageKind,
        render::fit_view::stone_radius,
        show_toast,
        thread_start::refusal_sentence,
    },
};
use glam::DVec3;
use pleochroma::geometry::{
    GpuFacetPlane, ToolPrimitive,
    meet_solver::{SolveError, SolvedTier},
};
use pleochroma_cut_core::{Design, DesignSolveError};
use pleochroma_editor::{
    cut_sheet::SheetMaterials,
    long_jobs::LongJob,
    optimize_view::{default_vary_anchored, measured_hinges},
    solve_policy::{SOLVE_CANCELLED_TEXT, SOLVING_TICK_INTERVAL as TICK_INTERVAL, solving_label},
    view_model::rows::manufacturability_warnings_counted,
};
use slint::{ComponentHandle, Weak};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

// The cancellable solve, the plane-cap diagnosis and the "Solving..." banner text
// live in `pleochroma_editor::solve_policy`, shared with the web app. `TICK_INTERVAL`
// is the banner's refresh period.
pub(super) use pleochroma_editor::solve_policy::solving_banner;
pub(in crate::gui::editor) use pleochroma_editor::solve_policy::{
    solve_cancellably, too_many_planes_message,
};

/// What Cancel does, for the Solve button and for the chip of the running solve: retires the
/// solve ([`run::retire_solve`]) and says so. With nothing running it changes nothing.
///
/// The worker stops at its next cancel point in `pleochroma::geometry::meet_solver`, or before
/// the next solid of the checks. The design is unchanged, so it reads as "stale".
pub(in crate::gui::editor) fn cancel_solve(ui: &MainWindow) {
    if !run::retire_solve(ui) {
        return;
    }
    let model = ui.global::<EditorModel>();
    model.set_solve_state(SolverState::Stale);
    model.set_status_text(SOLVE_CANCELLED_TEXT.into());
    model.set_status_is_problem(true);
}

/// Everything the worker derives from one solve, so the two branches live in one named
/// place rather than inline in an already-long function.
pub(super) struct PanelInputs {
    /// The panel of a design that solves.
    panel: Option<SolvedPanel>,
    /// The panel texts of a design that does not solve.
    unsolved: Option<UnsolvedTexts>,
    planes: Vec<GpuFacetPlane>,
    /// The frosted planes among `planes` (`Design::frosted_planes_from_solved`); empty for
    /// every design without frosting, and for a design that does not solve.
    frosted: Vec<u32>,
    /// The concave tools and placements that go with `planes`; empty for a planar design.
    tools: Vec<ToolPrimitive>,
    placements: Vec<(usize, usize)>,
    /// See [`BackgroundSolveResult::too_many_planes`]. Computed on the worker thread.
    too_many_planes: bool,
    /// The surface finish of `planes` (see `surface_table`); empty for a design that does
    /// not solve.
    surfaces: Vec<(GpuFacetPlane, u32)>,
}

/// Builds every panel readout from one `Design::solve`, so the helpers are not each
/// solving again.
///
/// `solved` is `None` only when the design does not solve. The helpers' own solving
/// forms then run, and they fail early at the missing anchor, so this costs little.
///
/// `look` is a dispatch-time snapshot of the custom materials and their specific gravities.
/// `Design::effective_refractive_index_with` uses it so a custom material (for example
/// "Garnet 1.74") gives the margin badges its real index; the built-in-only lookup
/// would give the wrong one.
///
/// `stopped` is asked before each part (the plane-cap text, the parts of [`SolvedPanel::of`]
/// or, for a design that does not solve, the status, the warnings, the rows and the yield
/// texts, then the planes and the surface finish) and before each solid of the checks; `None`
/// when it said yes.
pub(super) fn panel_inputs(
    design: &Design,
    solved: Option<&Vec<SolvedTier>>,
    look: &PanelLook,
    stopped: &dyn Fn() -> bool,
) -> Option<PanelInputs> {
    if stopped() {
        return None;
    }
    // The same plane-count check `state::status_text_and_is_problem*` runs internally for
    // its OWN status text, run once more here purely to hand
    // `apply::apply_background_solve_result` a plain `bool` for the once-per-design
    // toast -- see `BackgroundSolveResult::too_many_planes`'s own doc comment.
    // `too_many_planes_message` solves only a design over the cap, and this whole function
    // runs on the background worker thread, never the UI thread.
    let too_many_planes = solved.is_some() && too_many_planes_message(design).is_some();
    let mut inputs = match solved {
        Some(solved) => solved_inputs(design, solved, look, stopped)?,
        None => unsolved_inputs(design, look, stopped)?,
    };
    inputs.too_many_planes = too_many_planes;
    Some(inputs)
}

/// [`panel_inputs`] of a design that solves: the panel, the planes and the surface finish.
fn solved_inputs(
    design: &Design,
    solved: &[SolvedTier],
    look: &PanelLook,
    stopped: &dyn Fn() -> bool,
) -> Option<PanelInputs> {
    let panel = SolvedPanel::of(design, solved, look, ToolCheck::Now, stopped)?;
    if stopped() {
        return None;
    }
    let (tools, placements) =
        super::replan::design_to_gpu_tools_from_solved(design, Some(solved));
    let planes = super::replan::design_to_gpu_planes_from_solved(design, solved);
    let frosted = design.frosted_planes_from_solved(solved);
    if stopped() {
        return None;
    }
    Some(PanelInputs {
        panel: Some(panel),
        unsolved: None,
        planes,
        frosted,
        tools,
        placements,
        too_many_planes: false,
        surfaces: surface_table(design, Some(solved)),
    })
}

/// [`panel_inputs`] of a design that does not solve.
fn unsolved_inputs(
    design: &Design,
    look: &PanelLook,
    stopped: &dyn Fn() -> bool,
) -> Option<PanelInputs> {
    let materials = SheetMaterials {
        custom: &look.custom,
        specific_gravity: &look.custom_sg,
    };
    let n_d = design.effective_refractive_index_with(&look.custom);
    if stopped() {
        return None;
    }
    let (status_text, status_is_problem) = status_text_and_is_problem(design);
    if stopped() {
        return None;
    }
    let (warnings, warning_counts) = manufacturability_warnings_counted(design, None);
    if stopped() {
        return None;
    }
    let tiers = tier_items(design, n_d);
    if stopped() {
        return None;
    }
    let yield_texts = yield_report_texts(design, materials);
    if stopped() {
        return None;
    }
    let (tools, placements) = super::replan::design_to_gpu_tools_from_solved(design, None);
    Some(PanelInputs {
        panel: None,
        unsolved: Some(UnsolvedTexts {
            tiers,
            status_text,
            status_is_problem,
            warnings,
            warning_counts,
            yield_texts,
        }),
        planes: design_to_gpu_planes(design),
        frosted: Vec::new(),
        tools,
        placements,
        too_many_planes: false,
        surfaces: Vec::new(),
    })
}

/// Shows the elapsed time of the solve `seq` until the returned timer is dropped. It fires on
/// the window thread, so it cannot write after the solve has ended.
pub(super) fn banner_timer(ui: &MainWindow, seq: u64, tier_count: usize) -> slint::Timer {
    let start = Instant::now();
    let ui_weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, TICK_INTERVAL, move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let current = run::is_current(seq);
        #[cfg(feature = "ui-harness")]
        crate::harness_support::SOLVING_TICKS.note(current);
        if current {
            ui.global::<EditorModel>()
                .set_status_text(solving_banner(tier_count, start.elapsed()).into());
        }
    });
    timer
}

/// What tells one dispatch from another: its number, and the design generation it was
/// snapshotted at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SolveKey {
    pub(super) seq: u64,
    pub(super) started_generation: u64,
}

/// What a dispatch hands the worker.
pub(super) struct SolveRequest {
    pub(super) key: SolveKey,
    pub(super) design: Arc<Design>,
    /// The cutter asked for this solve (see `LiveDesign::asked_for`).
    pub(super) asked_for: bool,
    /// The materials the panel is worked out with.
    pub(super) look: PanelLook,
    /// The masts of this design when they are known already; then only the panel is built.
    pub(super) known_masts: Option<Vec<SolvedTier>>,
    pub(super) ui: Weak<MainWindow>,
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) generation: Arc<AtomicU64>,
    /// The first result of a new design frames the stone, so measure its radius.
    pub(super) measure_frame: bool,
    /// "Vary anchored tiers" was on at the dispatch.
    pub(super) vary_anchored: bool,
}

/// What the window says when the solve of the worker panicked.
pub(super) const SOLVE_BROKE: &str =
    "Solve failed unexpectedly (internal error) -- try again or simplify the design.";

/// Ends the solve of `key` as failed with `sentence`; nothing when it is not the running one.
/// The panel keeps the rows it shows.
pub(super) fn report_failed(ui: &MainWindow, key: SolveKey, sentence: &str) {
    if !run::is_current(key.seq) {
        return;
    }
    run::end(ui);
    let model = ui.global::<EditorModel>();
    model.set_status_text(sentence.into());
    model.set_status_is_problem(true);
    model.set_solve_state(SolverState::Failed);
    show_toast(ui, sentence, MessageKind::Error);
}

/// The worker of the background solve; `ui` is told when a solve panics.
fn new_worker(ui: Weak<MainWindow>) -> LatestWorker<SolveRequest> {
    LatestWorker::new(
        "solve-background",
        |request: &SolveRequest| request.key,
        solve_request,
        move |key: SolveKey, _: &str| {
            let _ = ui.upgrade_in_event_loop(move |ui| report_failed(&ui, key, SOLVE_BROKE));
        },
    )
}

/// The worker's turn: solves `request` and posts the result, unless it was overtaken.
fn solve_request(request: SolveRequest, turn: &Turn) {
    // Harness seam: a dispatched worker waits here while its gate is blocked.
    #[cfg(feature = "ui-harness")]
    crate::harness_support::AUTO_SOLVE_WORKERS.wait();
    let start = Instant::now();
    let Some(result) = solve_and_build_result(&request, turn.flag(), start) else {
        return;
    };
    if turn.superseded() {
        return;
    }
    let SolveRequest {
        key,
        ui,
        render_ctx,
        generation,
        ..
    } = request;
    let _ = ui.upgrade_in_event_loop(move |ui| {
        apply_background_solve_result(
            &ui,
            &render_ctx,
            key.seq,
            key.started_generation,
            &generation,
            result,
        );
    });
}

/// Solves the design of `request` once and builds the panel inputs from that solve. `None`
/// when `cancel` was raised.
pub(super) fn solve_and_build_result(
    request: &SolveRequest,
    cancel: &AtomicBool,
    start: Instant,
) -> Option<BackgroundSolveResult> {
    let SolveRequest { design, look, .. } = request;
    // `design` is solved once here. Every other value is built from that `solved`
    // list through its `_from_solved` helper, so no helper solves again.
    //
    // `solve_cancellably` checks `cancel` during the solve, so Cancel stops the work
    // instead of only discarding its result.
    let solved_result = request.known_masts.as_ref().map_or_else(
        || solve_cancellably(design, cancel),
        |masts| Ok(masts.clone()),
    );
    // A cancel that arrives after `solve_cancellably` returned still ends the work here.
    let stopped = || cancel.load(Ordering::Relaxed);
    if matches!(
        solved_result,
        Err(DesignSolveError::Solve(SolveError::Cancelled))
    ) || stopped()
    {
        return None;
    }
    // The same effective RI `panel_inputs` uses; kept on the result for the
    // proportion-verdict chips.
    let n_d = design.effective_refractive_index_with(&look.custom);
    let PanelInputs {
        panel,
        unsolved,
        planes,
        frosted,
        tools,
        placements,
        too_many_planes,
        surfaces,
    } = panel_inputs(design, solved_result.as_ref().ok(), look, &stopped)?;
    if stopped() {
        return None;
    }
    let (radius, hinges) = measurements(request, solved_result.as_deref().ok(), &planes);
    let explain_anchor = request.asked_for
        && matches!(solved_result, Err(DesignSolveError::MissingAnchor(_)));
    Some(BackgroundSolveResult {
        explain_anchor,
        // The time of a request with known masts measures no solve.
        elapsed: request.known_masts.is_none().then(|| start.elapsed()),
        panel,
        unsolved,
        planes,
        frosted,
        tools,
        placements,
        solved: solved_result.ok(),
        too_many_planes,
        gear: (design.meta.gear_teeth_abs(), design.meta.gear_index_offset),
        n_d,
        design: Arc::clone(design),
        surfaces,
        radius,
        hinges,
    })
}

/// Whether a solve measures the hinges of the anchored tiers: the box is ticked, or the
/// default rule ticks it for this design.
pub(super) fn wants_hinges(vary_anchored: bool, design: &Design) -> bool {
    vary_anchored || default_vary_anchored(design)
}

/// What the worker measures for the window beside the panel texts: the radius of the stone to
/// frame and the hinges of the anchored tiers. A design that does not solve is left unmeasured.
fn measurements(
    request: &SolveRequest,
    solved: Option<&[SolvedTier]>,
    planes: &[GpuFacetPlane],
) -> (FrameRadius, Option<BTreeMap<usize, DVec3>>) {
    let Some(solved) = solved else {
        return (FrameRadius::Unmeasured, None);
    };
    let radius = if request.measure_frame {
        stone_radius(planes).map_or(FrameRadius::NoSolid, FrameRadius::Measured)
    } else {
        FrameRadius::Unmeasured
    };
    let hinges = wants_hinges(request.vary_anchored, &request.design)
        .then(|| measured_hinges(&request.design, solved).ok())
        .flatten();
    (radius, hinges)
}

/// Whether a dispatch snapshotted at `started_generation` is already behind the live
/// `generation` counter, so running it could only end in a discarded result.
pub(super) fn dispatch_is_obsolete(generation: &AtomicU64, started_generation: u64) -> bool {
    generation.load(Ordering::Relaxed) != started_generation
}

/// Hands `live` (the open design as it was when this is called) to the solve worker and starts
/// its "Solving..." banner. Called by `view::refresh_all` and by the auto-solve debounce.
/// The solve that runs is retired first.
///
/// The request holds no ticks: the completion marks the rows from the state of its own moment.
pub(in crate::gui::editor) fn dispatch_background_solve(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    live: LiveDesign,
) {
    dispatch_with(ui, render_ctx, live, None);
}

#[cfg(test)]
std::thread_local! {
    /// The known masts of the newest dispatch of this thread.
    static LAST_KNOWN_MASTS: std::cell::RefCell<Option<Vec<SolvedTier>>> =
        const { std::cell::RefCell::new(None) };
}

/// The masts the newest dispatch of this thread handed to the worker.
#[cfg(test)]
pub(in crate::gui::editor) fn last_known_masts() -> Option<Vec<SolvedTier>> {
    LAST_KNOWN_MASTS.with_borrow(Clone::clone)
}

/// [`dispatch_background_solve`] with the masts of the design at hand when they are known: then
/// the worker skips the solver and builds the panel.
pub(super) fn dispatch_with(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    live: LiveDesign,
    known_masts: Option<Vec<SolvedTier>>,
) {
    let LiveDesign {
        design,
        generation,
        started_generation,
        asked_for,
    } = live;
    // A snapshot older than the live design never starts: its completion would be thrown away
    // by `apply_background_solve_result`, after this call had put "Solving..." over the banner
    // the newer edit painted.
    if dispatch_is_obsolete(&generation, started_generation) {
        return;
    }
    // Only the newest request matters. This also drops a debounce that would start this
    // solve a second time.
    run::retire_solve(ui);

    let tier_count = design.tiers.len();
    let seq = runtime::next_seq();

    ui.global::<EditorModel>().set_solve_state(SolverState::Solving);
    ui.global::<EditorModel>()
        .set_status_text(solving_banner(tier_count, Duration::ZERO).into());
    ui.global::<EditorModel>().set_status_is_problem(false);
    // The chip appends its own live elapsed time, so the label has none.
    let ui_weak = ui.as_weak();
    let ticket = long_jobs::enter(
        ui,
        JobSpec::with_chip(
            LongJob::Solve,
            solving_label(tier_count),
            Box::new(move || {
                if let Some(ui) = ui_weak.upgrade() {
                    run::cancel_this_solve(&ui, seq);
                }
            }),
        ),
    );
    // Made before the borrow: starting a timer is Slint code.
    let banner = banner_timer(ui, seq, tier_count);
    RUNTIME.with_mut(|rt| {
        rt.ticket = Some(ticket);
        rt.running = Some(Running {
            seq,
            started_generation,
            _banner: banner,
        });
    });

    // Snapshotted here on the UI thread, so the lock is not held across the solve.
    // `Arc` clones are cheap.
    let look = PanelLook::of(&render_ctx.lock().unwrap_or_else(PoisonError::into_inner));
    #[cfg(test)]
    LAST_KNOWN_MASTS.with_borrow_mut(|held| held.clone_from(&known_masts));

    let key = SolveKey {
        seq,
        started_generation,
    };
    let request = SolveRequest {
        key,
        design,
        asked_for,
        look,
        known_masts,
        ui: ui.as_weak(),
        render_ctx: Arc::clone(render_ctx),
        generation,
        measure_frame: super::scheduling::frame_pending(),
        vary_anchored: ui.global::<OptimizeModel>().get_vary_anchored(),
    };
    let submitted = RUNTIME.with_mut(|rt| {
        rt.worker
            .get_or_insert_with(|| new_worker(ui.as_weak()))
            .submit(request)
    });
    match submitted {
        Ok(_) => {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::note_solve_entry(
                crate::harness_support::SolveEntry::Background,
            );
        }
        Err(refused) => {
            let sentence = refusal_sentence("The design could not be solved", &refused.error);
            // Posted like a finished solve, so the caller is never re-entered.
            let _ = ui
                .as_weak()
                .upgrade_in_event_loop(move |ui| report_failed(&ui, key, &sentence));
        }
    }
}
