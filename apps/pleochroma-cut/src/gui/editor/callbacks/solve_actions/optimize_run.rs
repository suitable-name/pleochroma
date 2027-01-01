//! "Optimize"'s dispatch: builds the run from the Optimize tab (objective, what may
//! change, angle ranges, budget, seed, candidates), builds its material prelude, and
//! spawns the off-thread search.

use super::{
    OPTIMIZE_RUN, RunProvenance,
    delivery::{Delivery, land},
    optimize_outcome::{cancel_optimize, handle_optimize_outcome},
};
use crate::{
    EditorModel, MainWindow, OptimizeChangeRow, OptimizeModel, OptimizeResultRow, OptimizeRunState,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            finished_stone,
            optimize_panel::{self, WeightBoxes},
            optimize_solve::{self, OptimizeRunRequest},
            stall_guard::stall_guard,
            state::EditorState,
        },
        long_jobs::{self, JobId, JobSpec},
        messages::MessageKind,
        render::render_hold,
        show_toast,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, OptimizeOutcome};
// Shared material resolution and status text.
use pleochroma_editor::{
    ResultBasis,
    long_jobs::LongJob,
    material_lookup::design_stone_material,
    optimize_view::{RunDraft, optimize_start_status},
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Instant,
};

/// "Optimize": the explicit, off-thread, cancellable search over the design's tier angles.
///
/// Threading and progress are described in `optimize_solve`'s module doc. A run that may not
/// start because another job is in the way is refused with the reason.
///
/// Unlike Deep Solve, a completed/cancelled run's result is not merely displayed: its
/// candidates are kept by `optimize_panel` and the picked one is stashed in
/// `EditorState::pending_optimize` (paired with the designs it describes) so
/// [`super::optimize_outcome::setup_optimize_apply_callback`] can commit it later -- this
/// callback itself never touches `design`/`history`.
///
/// The five arguments are the weight boxes, the yield slider and the signed tone slider; the
/// Optimize tab's button passes them, and a preset other than "Custom" ignores them.
///
/// The worker rates the design's own material (`prepare_optimize_material`). A design that names
/// no preset and has no RI override is rated as the built-in its schedule index matches (the
/// start status says so); one that matches nothing, or whose material cannot be traced, is
/// refused with the editor's sentence ([`optimize_solve::OptimizeRunOutcome::Refused`]) and
/// never scored against another material.
pub(in crate::gui::editor) fn setup_optimize_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    // The holds of the live render have no context of their own and use this one.
    render_hold::install(&render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_optimize(
        move |windowing: SharedString,
              extinction: SharedString,
              tilt_brilliance: SharedString,
              yield_weight: f32,
              tone: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            stall_guard("on_optimize", || {
                begin_tier_optimize_run(
                    &ui,
                    &state,
                    &render_ctx,
                    WeightBoxes {
                        windowing: &windowing,
                        extinction: &extinction,
                        tilt_brilliance: &tilt_brilliance,
                        yield_weight,
                        tone,
                    },
                );
            });
        },
    );
}

/// Everything [`begin_tier_optimize_run`] reads from the editor state before it
/// dispatches the worker, beyond the target `design` and the plan itself. It is its
/// own struct, built by [`prepare_optimize_run`], to keep that function under clippy's
/// function-length lint.
struct OptimizeRunPrep {
    /// The shared catalog the worker uses to resolve the design's material.
    custom_materials: Arc<Vec<GemMaterial>>,
    /// How the material was found when the design does not name it (a guess from the
    /// refractive index, or a typed index), for the start status line.
    material_note: Option<String>,
    /// The design the run started against, so the completion handler can tell a stale or
    /// replaced one.
    provenance: RunProvenance,
    /// The slot the outcome waits in until the cutter picks a candidate and applies it.
    pending_optimize: Arc<Mutex<Option<(OptimizeOutcome, ResultBasis)>>>,
}

/// [`begin_tier_optimize_run`]'s prelude -- see [`OptimizeRunPrep`]'s own doc
/// comment. `st` is the already-borrowed `EditorState`; nothing here mutates it.
fn prepare_optimize_run(
    render_ctx: &Arc<Mutex<RenderContext>>,
    st: &EditorState,
    run: JobId,
) -> OptimizeRunPrep {
    let custom_materials = RenderContext::custom_catalog(render_ctx);
    let material_note = optimize_material_note(&st.design, &custom_materials);
    #[cfg(feature = "ui-harness")]
    crate::harness_support::OPTIMIZE_LANDINGS.opened(run.number());
    // Only the harness numbers the landings.
    #[cfg(not(feature = "ui-harness"))]
    let _ = run;
    OptimizeRunPrep {
        custom_materials,
        material_note,
        provenance: RunProvenance::capture(st),
        pending_optimize: Arc::clone(&st.pending_optimize),
    }
}

/// The start status's note on where the material came from, when the design does not name it.
/// `None` for a named material and when the selection resolves to nothing (the worker refuses
/// that run with the editor's own sentence).
fn optimize_material_note(design: &Design, custom: &[GemMaterial]) -> Option<String> {
    design_stone_material(design, custom)
        .ok()
        .and_then(|material| material.source_note())
}

/// The share of the search's evaluation budget done, `0.0` to `1.0`, for the progress bar.
fn progress_fraction(progress: &optimize_solve::OptimizeSolveProgress) -> f32 {
    (progress.evaluations as f32 / progress.max_evaluations.max(1) as f32).clamp(0.0, 1.0)
}

/// The panel the moment a run starts: busy, the start status, and nothing left of the
/// previous run -- its candidates may not be applied or compared while the search is
/// going, and its pending outcome is dropped with them.
pub(super) fn mark_run_started(ui: &MainWindow, st: &EditorState, material_note: Option<&str>) {
    let editor = ui.global::<EditorModel>();
    editor.set_optimize_cancelling(false);
    optimize_panel::set_run_status(
        ui,
        OptimizeRunState::Running,
        &optimize_start_status(material_note),
    );
    editor.set_optimize_result_rows(ModelRc::new(
        VecModel::from(Vec::<OptimizeResultRow>::new()),
    ));
    editor.set_optimize_change_rows(ModelRc::new(
        VecModel::from(Vec::<OptimizeChangeRow>::new()),
    ));
    ui.global::<OptimizeModel>().set_change_note("".into());
    optimize_panel::clear_results(ui);
    *st.pending_optimize
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    optimize_panel::push_result_state(ui, st);
}

/// Asks for the Optimize job of the window: the ticket holds the busy flag, the render hold and
/// the status-strip chip. `None` when it may not start, with the reason told.
fn begin_optimize_job(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) -> Option<long_jobs::JobTicket> {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    let cancel = Box::new(move || {
        if let Some(ui) = ui_weak.upgrade() {
            cancel_optimize(&ui, &state);
        }
    });
    long_jobs::begin_or_tell(
        ui,
        JobSpec::with_chip(LongJob::Optimize, "Optimize", cancel),
    )
}

/// Starts one Optimize run from the Optimize tab: applies what is typed, reads the tab, asks for
/// the job and spawns the off-thread search. The run's outcome goes to
/// [`handle_optimize_outcome`].
fn begin_tier_optimize_run(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    boxes: WeightBoxes<'_>,
) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let st = state.borrow();
    // The tab's whole state in one read: objective, what may change, the ranges, budget,
    // seed, candidates. A field that cannot be read is refused by name before anything runs.
    // Nothing here solves: the worker completes the draft with its one solve.
    let draft = match optimize_panel::draft_from_ui(ui, &st, boxes) {
        Ok(draft) => draft,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return;
        }
    };
    if let Some(reason) = optimize_panel::refusal_before_solve(&st.design, &draft) {
        show_toast(ui, &reason, MessageKind::Error);
        return;
    }
    // The request, the landing record and the stored run share this one copy. The worker
    // restricts the independent variables through `OptimizeOptions`, rather than pinning the
    // unselected meet-derived depths.
    let design = finished_stone::shared_design(&st);
    drop(st);

    let Some(ticket) = begin_optimize_job(ui, state) else {
        return;
    };
    let run = OPTIMIZE_RUN.with_mut(|slot| slot.hold(ticket));
    let st = state.borrow();
    let OptimizeRunPrep {
        custom_materials,
        material_note,
        provenance,
        pending_optimize,
    } = prepare_optimize_run(render_ctx, &st, run);
    mark_run_started(ui, &st, material_note.as_deref());
    drop(st);

    let started = Instant::now();
    let ui_weak = ui.as_weak();
    // Read before the draft moves into the request.
    let start = RunStart::of(&design, &draft, &custom_materials);
    let handle = optimize_solve::spawn_optimize_run(
        ui_weak,
        run_request(
            &design,
            custom_materials,
            draft,
            std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
        ),
        move |ui: &MainWindow, progress: optimize_solve::OptimizeSolveProgress| {
            // A tick of a run nobody waits for any more belongs to nothing on screen.
            if !OPTIMIZE_RUN.with(|slot| slot.awaits(run)) {
                return;
            }
            optimize_panel::set_run_status(
                ui,
                OptimizeRunState::Running,
                &optimize_progress_status(&progress),
            );
            ui.global::<OptimizeModel>()
                .set_progress(progress_fraction(&progress));
        },
        move |ui: &MainWindow, outcome: optimize_solve::OptimizeRunOutcome| {
            deliver_landing(
                ui,
                OptimizeLanding {
                    outcome,
                    run,
                    landed: landed_record(
                        start,
                        provenance,
                        pending_optimize,
                        started.elapsed().as_secs_f32(),
                    ),
                },
            );
        },
    );
    state.borrow_mut().optimize = Some(handle);
}

/// What the worker of one run gets. It holds the run's one copy of the design.
fn run_request(
    design: &Arc<Design>,
    custom_materials: Arc<Vec<GemMaterial>>,
    draft: RunDraft,
    available_threads: usize,
) -> OptimizeRunRequest {
    OptimizeRunRequest {
        design: Arc::clone(design),
        custom_materials,
        draft,
        available_threads,
    }
}

/// What the landing of one run reads besides its outcome.
const fn landed_record(
    start: RunStart,
    provenance: RunProvenance,
    pending_optimize: Arc<Mutex<Option<(OptimizeOutcome, ResultBasis)>>>,
    elapsed_secs: f32,
) -> LandedOptimize {
    LandedOptimize {
        provenance,
        pending_optimize,
        start,
        elapsed_secs,
    }
}

/// What a run started from, kept until its result lands.
pub(super) struct RunStart {
    /// The design the run started from; it names the tiers of the change table.
    pub(super) design: Arc<Design>,
    /// Whether every try carried the pattern term.
    pub(super) pattern_term: bool,
    /// The custom materials the search rated with; the pattern measurement uses the same list.
    pub(super) custom_materials: Arc<Vec<GemMaterial>>,
}

impl RunStart {
    /// Reads the facts off the draft: the tiles of the tab may change while the run searches.
    pub(super) fn of(
        design: &Arc<Design>,
        draft: &RunDraft,
        custom: &Arc<Vec<GemMaterial>>,
    ) -> Self {
        Self {
            design: Arc::clone(design),
            pattern_term: draft.options.pattern_term.is_some(),
            custom_materials: Arc::clone(custom),
        }
    }
}

/// Everything a finished Optimize run's landing needs, taken from the worker's completion
/// closure so the landing can be held back by the UI harness and run later.
struct OptimizeLanding {
    outcome: optimize_solve::OptimizeRunOutcome,
    /// The number of the run's job.
    run: JobId,
    landed: LandedOptimize,
}

/// What the showing of a finished run reads besides its outcome.
pub(super) struct LandedOptimize {
    /// The design the run started against.
    pub(super) provenance: RunProvenance,
    /// The slot the picked outcome waits in until Apply.
    pub(super) pending_optimize: Arc<Mutex<Option<(OptimizeOutcome, ResultBasis)>>>,
    /// What the run started from, a snapshot (this runs from a `Send` closure).
    pub(super) start: RunStart,
    /// Wall time of the run, for the next run's time estimate.
    pub(super) elapsed_secs: f32,
}

/// Lands `landing`. Under the UI harness a scenario can hold it, and the event loop goes on
/// meanwhile.
fn deliver_landing(ui: &MainWindow, landing: OptimizeLanding) {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::OPTIMIZE_LANDINGS.deliver(landing.run.number(), ui, move |ui| {
        let before = crate::harness_support::landing_probe(ui);
        if let optimize_solve::OptimizeRunOutcome::Completed { run } = &landing.outcome {
            crate::harness_support::note_optimize_finish(
                landing.run.number(),
                &run.result,
                landing.landed.elapsed_secs,
            );
        }
        let kept = land_optimize_run(ui, landing);
        crate::harness_support::note_optimize_landing(
            before,
            crate::harness_support::landing_probe(ui),
        );
        kept
    });
    #[cfg(not(feature = "ui-harness"))]
    land_optimize_run(ui, landing);
}

/// The landing of one Optimize run: ends its job and hands the outcome to
/// [`handle_optimize_outcome`]. Returns whether it was shown (`false`: nobody waits for the run
/// any more, or its design was replaced).
fn land_optimize_run(ui: &MainWindow, landing: OptimizeLanding) -> bool {
    let OptimizeLanding {
        outcome,
        run,
        landed,
    } = landing;
    let delivery = land(
        ui,
        OPTIMIZE_RUN.with_mut(|slot| slot.take_run(run)),
        &landed.provenance,
    );
    if matches!(delivery, Delivery::NotAwaited | Delivery::DesignReplaced) {
        return false;
    }
    handle_optimize_outcome(ui, outcome, delivery, &landed);
    true
}

/// The running "Optimizing..." status line for each progress tick -- the wording lives in
/// `pleochroma_editor::optimize_view::optimize_progress_status` (shared with the web
/// Optimize tab); this only unpacks the desktop's progress struct.
fn optimize_progress_status(progress: &optimize_solve::OptimizeSolveProgress) -> String {
    pleochroma_editor::optimize_view::optimize_progress_status(
        progress.stage,
        progress.evaluations,
        progress.max_evaluations,
        progress.start,
        progress.elapsed.as_secs_f32(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        editor::{
            auto_solve,
            callbacks::test_window::TestWindow,
            optimize_panel::{
                tests::{fixture, stored},
                with_panel,
            },
        },
        long_jobs::JobTicket,
    };
    use pleochroma_cut_core::{Edit, optimize::SearchStage};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::optimize_view::{
        CUSTOM_PRESET_INDEX, LIVELY_PRESET_INDEX, RunForm, Toggles, read_run_form,
    };
    use std::time::Duration;

    /// The tab's form with `preset_index` and the Lively weight `weight_lively`.
    fn form(preset_index: usize, weight_lively: f32) -> RunForm<'static> {
        RunForm {
            preset_index,
            weight_windowing: "1.0",
            weight_extinction: "1.0",
            weight_tilt_brilliance: "1.0",
            yield_weight: 0.0,
            tone: 0.0,
            weight_lively,
            toggles: Toggles::NONE,
            budget_text: "200",
            starts: 1,
            seed_text: "0",
            candidates: 1,
            ranges: &[],
        }
    }

    #[test]
    fn a_run_remembers_the_aim_it_was_started_with() {
        let design = Arc::new(fixture_design());
        let rows = [
            (LIVELY_PRESET_INDEX, 0.0, true),
            (0, 0.0, false),
            (CUSTOM_PRESET_INDEX, 0.0, false),
            (CUSTOM_PRESET_INDEX, 12.5, true),
        ];
        for (preset, lively, expected) in rows {
            let draft =
                read_run_form(&design, &form(preset, lively), None).expect("the form reads");
            let start = RunStart::of(&design, &draft, &Arc::default());
            assert_eq!(start.pattern_term, expected, "preset {preset}, {lively}");
            assert!(Arc::ptr_eq(&start.design, &design));
        }
    }

    #[test]
    fn an_optimize_run_holds_one_copy_of_its_design() {
        on_ui_thread(|| {
            let (mut session, _, candidate) = fixture();
            // A material nobody can resolve: the pattern measurement traces nothing.
            session.design.material.name = Some("Not in the Catalog".to_owned());
            let window = TestWindow::on(session.design);
            auto_solve::stash_editor_state(&window.state);
            let (design, request, landed, result) = {
                let st = window.state.borrow();
                let design = finished_stone::shared_design(&st);
                let draft = read_run_form(&design, &form(0, 0.0), None).expect("the form reads");
                let start = RunStart::of(&design, &draft, &Arc::default());
                let request = run_request(&design, Arc::default(), draft, 1);
                let landed = landed_record(
                    start,
                    RunProvenance::capture(&st),
                    Arc::clone(&st.pending_optimize),
                    1.0,
                );
                let result = stored(&st.session, vec![candidate]).result;
                (design, request, landed, result)
            };
            assert!(Arc::ptr_eq(&design, &request.design));
            assert!(Arc::ptr_eq(&design, &landed.start.design));

            handle_optimize_outcome(
                &window.ui,
                optimize_solve::OptimizeRunOutcome::Completed {
                    run: optimize_solve::SearchedRun { result, lanes: 1 },
                },
                Delivery::Current,
                &landed,
            );
            let shared = with_panel(|panel| {
                panel
                    .run
                    .as_ref()
                    .map(|run| Arc::ptr_eq(&design, &run.design))
            });
            assert_eq!(shared, Some(true), "the stored run holds the same copy");
            assert_eq!(*design, window.state.borrow().design);

            let before = design.as_ref().clone();
            window
                .state
                .borrow_mut()
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(8.0),
                })
                .expect("the edit applies");
            assert!(*design == before, "an edit leaves the copy as it was");
            assert_ne!(window.state.borrow().design, before);
        });
    }

    #[test]
    fn an_optimize_run_holds_the_shared_list() {
        let ctx = Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(vec![GemMaterial::new_custom(
                "My Garnet", 1.74, 0.02, 0.0, [0.0; 3],
            )]),
            ..RenderContext::default()
        }));
        let prepared = prepare_optimize_run(&ctx, &EditorState::fresh(), JobTicket::for_test(1).id());
        assert!(Arc::ptr_eq(&prepared.custom_materials, &RenderContext::custom_catalog(&ctx)));
    }

    // --- progress_fraction ---

    fn progress(
        evaluations: usize,
        max_evaluations: usize,
    ) -> optimize_solve::OptimizeSolveProgress {
        optimize_solve::OptimizeSolveProgress {
            evaluations,
            max_evaluations,
            stage: SearchStage::Coordinate,
            start: None,
            elapsed: Duration::from_secs(1),
        }
    }

    #[test]
    fn the_progress_bar_is_the_share_of_the_budget_done() {
        assert!((progress_fraction(&progress(50, 200)) - 0.25).abs() < 1e-6);
        assert_eq!(progress_fraction(&progress(0, 200)), 0.0);
    }

    #[test]
    fn the_progress_bar_never_leaves_zero_to_one() {
        assert_eq!(progress_fraction(&progress(300, 200)), 1.0);
        assert_eq!(
            progress_fraction(&progress(5, 0)),
            1.0,
            "no budget known yet"
        );
        assert_eq!(progress_fraction(&progress(0, 0)), 0.0);
    }

    // --- land_optimize_run ---

    fn landing(window: &TestWindow, run: JobId) -> OptimizeLanding {
        let st = window.state.borrow();
        OptimizeLanding {
            outcome: optimize_solve::OptimizeRunOutcome::CancelledBeforeResult,
            run,
            landed: LandedOptimize {
                provenance: RunProvenance::capture(&st),
                pending_optimize: Arc::clone(&st.pending_optimize),
                start: RunStart {
                    design: Arc::new(st.design.clone()),
                    pattern_term: false,
                    custom_materials: Arc::default(),
                },
                elapsed_secs: 0.0,
            },
        }
    }

    #[test]
    fn a_report_nobody_waits_for_paints_nothing() {
        on_ui_thread(|| {
            let window = TestWindow::on(fixture_design());
            let model = window.ui.global::<EditorModel>();
            model.set_deep_solve_status("live".into());
            model.set_optimize_status("live".into());
            let can_apply = model.get_optimize_can_apply();

            let run = JobTicket::for_test(5).id();
            assert!(!land_optimize_run(&window.ui, landing(&window, run)));
            let run = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(6)));
            let held = landing(&window, run);
            window
                .state
                .borrow_mut()
                .replace_wholesale(EditorState::fresh());
            assert!(!land_optimize_run(&window.ui, held));

            assert_eq!(model.get_deep_solve_status(), "live");
            assert_eq!(model.get_optimize_status(), "live");
            assert_eq!(model.get_optimize_can_apply(), can_apply);
        });
    }

    // --- optimize_material_note (the start status says how an unnamed material was found) ---

    fn fixture_design() -> Design {
        let preform = pleochroma_cut_core::PreformSpec::cylinder(96, 1.5, 1.0, 1.5);
        Design::fresh(preform, 96, 8, 1.54)
    }

    /// A named material needs no note in the start status.
    #[test]
    fn the_material_note_is_empty_for_an_already_named_selection() {
        let mut design = fixture_design();
        design.material = pleochroma_cut_core::MaterialSelection {
            name: Some("Diamond".to_string()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        };
        assert_eq!(optimize_material_note(&design, &[]), None);
    }

    /// An unnamed design is rated as the material its schedule index matches, and the status
    /// line says so; the design's own selection is not rewritten.
    #[test]
    fn the_material_note_names_a_material_guessed_from_the_schedule_index() {
        let mut design = fixture_design();
        design.material = pleochroma_cut_core::MaterialSelection::none();
        let note = optimize_material_note(&design, &[]).expect("a guessed material is noted");
        assert!(note.contains("guessed"), "{note}");
        assert_eq!(
            design.material,
            pleochroma_cut_core::MaterialSelection::none()
        );
    }

    /// Regression guard: a design naming a CUSTOM catalog material resolves to that
    /// material (named, so no guess is noted), not to the legacy schedule value.
    #[test]
    fn the_material_note_resolves_a_custom_material_by_name_without_a_guess() {
        let mut design = fixture_design();
        design.material.name = Some("My Custom Garnet".to_string());
        // A legacy schedule RI that must NOT be the value picked, proving this
        // reads the custom material rather than falling through past it.
        design.meta.refractive_index = 1.54;
        let mut custom = GemMaterial::diamond();
        custom.name = "My Custom Garnet".to_string();
        custom.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
            a: 1.74,
            b: 0.0,
            c: 0.0,
        };
        assert_eq!(optimize_material_note(&design, &[custom]), None);
        let resolved = design_stone_material(&design, &[GemMaterial::diamond()]);
        assert!(
            resolved.is_err(),
            "without the catalog entry the name is refused"
        );
    }
}
