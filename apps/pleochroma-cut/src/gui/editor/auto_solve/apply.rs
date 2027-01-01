//! Applying a completed background solve's result back onto the UI.
//!
//! This covers the two staleness checks, the panel/proportions/schedule pushes and the
//! plane-cap toast.

use crate::gui::messages::MessageKind;
use super::{
    dispatch::dispatch_with,
    run,
    runtime::RUNTIME,
    scheduling::{LiveDesign, live_request},
};
use crate::{
    EditorModel, EditorTierItem, MainWindow, SolidPreviewModel, SolverState, TiltModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{
            state::should_open_anchor_explainer,
            optimize_panel::Hinges,
            view::{
                ReplanSource, RowMarks, SolvedPanel, planned_frame_size, publish_stone_fields,
                push_marked_rows, push_not_solved, push_solved_panel, push_trace_staleness_of,
                push_unsolved_fields, submit_preview_replan_for, sync_stone_from_design,
            },
        },
        render::{
            camera_lighting::{publish_caption_inset, view_mode_index},
            fit_view,
            picture_stone::design_redraw,
            stone_effects,
        },
        show_toast,
        solid_preview::{
            cut_slider,
            preview_state::{LastSolved, StoneRedraw},
        },
    },
};
use glam::DVec3;
use pleochroma::geometry::{GpuFacetPlane, ToolPrimitive, meet_solver::SolvedTier};
use pleochroma_cut_core::Design;
use pleochroma_editor::view_model::rows::WarningCounts;
use pleochroma_solid::preview::{GearWheel, StoneGeometryBuf};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// The result of measuring the finished stone for framing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum FrameRadius {
    Unmeasured,
    NoSolid,
    Measured(f64),
}

/// A completed background solve's results, bundled into one struct to keep
/// [`apply_background_solve_result`]'s argument count within clippy's limit.
pub(super) struct BackgroundSolveResult {
    /// The time of the solve; `None` when the masts were known, which measures no solve.
    pub(super) elapsed: Option<Duration>,
    /// The panel of a design that solves.
    pub(super) panel: Option<SolvedPanel>,
    /// The panel texts of a design that does not solve.
    pub(super) unsolved: Option<UnsolvedTexts>,
    pub(super) planes: Vec<GpuFacetPlane>,
    /// The frosted planes among `planes`; empty when the design has no frosting.
    pub(super) frosted: Vec<u32>,
    /// The concave tools cut out of `planes`, and each tool's `(concave tier,
    /// placement)`; both empty for a planar design.
    pub(super) tools: Vec<ToolPrimitive>,
    pub(super) placements: Vec<(usize, usize)>,
    pub(super) solved: Option<Vec<SolvedTier>>,
    /// `true` iff the status text is the plane-cap sentence from
    /// `super::dispatch::too_many_planes_message`. Drives the once-per-design warning
    /// toast; see `super::runtime::OfDesign::too_many_planes_toasted`.
    pub(super) too_many_planes: bool,
    /// The cutter asked for this solve and the design has no scale anchor: the card about
    /// anchors may open.
    pub(super) explain_anchor: bool,
    /// Index-wheel tooth count and index offset in teeth, for the diagram view's wheel.
    pub(super) gear: (u32, f64),
    /// The design's effective refractive index, the same value used for the tier
    /// table's critical-angle margin column. Also used for the proportion-verdict chips.
    pub(super) n_d: f64,
    /// The `Design` snapshot that was solved. Used to build the panel fields that
    /// depend on the design itself.
    pub(super) design: Arc<Design>,
    /// The surface finish of the planes; empty when the design did not solve.
    pub(super) surfaces: Vec<(GpuFacetPlane, u32)>,
    /// The finished stone's framing measurement.
    pub(super) radius: FrameRadius,
    /// The hinges of the anchored tiers, when the worker measured them.
    pub(super) hinges: Option<BTreeMap<usize, DVec3>>,
}

/// What the panel shows of a design that does not solve.
pub(super) struct UnsolvedTexts {
    pub(super) tiers: Vec<EditorTierItem>,
    pub(super) status_text: String,
    pub(super) status_is_problem: bool,
    /// `(tier index, warning text)` pairs, so the warnings can be tied to their rows.
    pub(super) warnings: Vec<(usize, String)>,
    /// The counts of the same pass, for the status strip.
    pub(super) warning_counts: WarningCounts,
    pub(super) yield_texts: (String, String, String, String),
}

impl BackgroundSolveResult {
    /// The status line of the result; empty when it has none.
    pub(super) fn status_text(&self) -> &str {
        self.panel
            .as_ref()
            .map(|panel| panel.status_text.as_str())
            .or_else(|| {
                self.unsolved
                    .as_ref()
                    .map(|texts| texts.status_text.as_str())
            })
            .unwrap_or_default()
    }

    /// Whether the status line tells of a problem.
    #[cfg(test)]
    pub(super) fn status_is_problem(&self) -> bool {
        self.panel.as_ref().map_or_else(
            || {
                self.unsolved
                    .as_ref()
                    .is_some_and(|texts| texts.status_is_problem)
            },
            |panel| panel.status_is_problem,
        )
    }
}

/// Where the Optimize tab takes the hinges of the anchored tiers from after a solve: the ones
/// the worker measured, else the masts (the box may have been ticked while the solve ran),
/// else nowhere.
pub(super) fn hinges_for<'a>(
    measured: Option<&'a BTreeMap<usize, DVec3>>,
    solved: Option<&'a [SolvedTier]>,
) -> Hinges<'a> {
    measured.map_or_else(
        || solved.map_or(Hinges::Unknown, Hinges::Solve),
        Hinges::Measured,
    )
}

/// The number a solve was started with, and the one the live design has for the same stone.
#[derive(Clone, Copy)]
pub(super) struct SolveGenerations {
    dispatched: u64,
    now: u64,
}

impl SolveGenerations {
    /// The two numbers of a solve started at `dispatched`, as they stand when it is called.
    #[must_use]
    pub(super) fn of(dispatched: u64) -> Self {
        Self {
            dispatched,
            now: super::carry::generation_now(dispatched),
        }
    }

    /// Whether the design at generation `live` is the stone that was solved.
    #[must_use]
    pub(super) const fn describes(self, live: u64) -> bool {
        live == self.now
    }
}

/// Shows one warning toast for a design stuck over `MAX_PLANES`. The status strip
/// already repeats the sentence on every refresh, so the toast is not repeated.
/// See `super::runtime::OfDesign::too_many_planes_toasted`.
pub(super) fn maybe_toast_too_many_planes(ui: &MainWindow, result: &BackgroundSolveResult) {
    let already_toasted = RUNTIME.with_mut(|rt| {
        std::mem::replace(
            &mut rt.of_design.too_many_planes_toasted,
            result.too_many_planes,
        )
    });
    if result.too_many_planes && !already_toasted {
        show_toast(ui, result.status_text(), MessageKind::Warning);
    }
}

/// Applies a completed background solve's result, after the two staleness checks in the
/// parent module doc. The planes were computed on the worker thread.
pub(super) fn apply_background_solve_result(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    seq: u64,
    started_generation: u64,
    generation: &Arc<AtomicU64>,
    mut result: BackgroundSolveResult,
) {
    // Whoever retired this solve has ended it, and a newer one may own the strip: nothing is
    // touched, no status and no measured time, since a superseded solve's time says nothing
    // about the design on screen.
    if !run::is_current(seq) {
        return;
    }
    run::end(ui);
    if let Some(elapsed) = result.elapsed {
        super::scheduling::record_solve_duration(elapsed);
    }
    let generations = SolveGenerations::of(started_generation);
    let live = generation.load(Ordering::Relaxed);
    match landing(
        generations,
        live,
        super::carry::masts_now(generations.dispatched),
        super::carry::masts_now(live),
    ) {
        Landing::Apply => {}
        // The design changed after this solve was dispatched and no edit retired it: the
        // edit that changed it already repainted the banner via
        // `refresh_editor_panel_stale`. Only the running state needed ending.
        Landing::Drop => return,
        Landing::MastsOnly => {
            // The design will read "solved" by this solve.
            if let Some(elapsed) = result.elapsed {
                set_solve_duration(ui, elapsed);
            }
            let request = super::editor_state().and_then(|state| live_request(&state));
            rebuild_for_the_look(ui, render_ctx, request, result.solved);
            return;
        }
    }

    // Counted only for a result that is applied: a late result of an earlier design is not one
    // a wait may take for its own.
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_solve_landed();
    maybe_toast_too_many_planes(ui, &result);
    // Feeds the Baseline strip with the masts just solved (it scores them, never solves).
    if let Some(solved) = result.solved.as_deref() {
        crate::gui::editor::baseline::on_solved(&result.design, solved, generations.now);
    }

    // Both runs before any field of `result` is moved out below.
    if let Some(solved) = result.solved.as_deref()
        && let Some(panel) = result.panel.take()
    {
        push_solved_panel(ui, &result.design, solved, panel, generations.now);
    } else if let Some(texts) = result.unsolved.take() {
        push_unsolved_panel(ui, &result.design, result.n_d, texts);
    }
    if should_open_anchor_explainer(result.explain_anchor) {
        ui.global::<EditorModel>().set_anchor_explainer_open(true);
    }
    if let Some(elapsed) = result.elapsed {
        set_solve_duration(ui, elapsed);
    }
    // Deep Solve's availability depends only on state a solve cannot change. Optimize's does
    // too for a design with free tiers, but a pinned design's anchored hinges are measured from
    // this solve, so the Optimize tab is refreshed with the masts it just produced.
    if let Some(state) = super::editor_state()
        && let Ok(st) = state.try_borrow()
    {
        let hinges = hinges_for(result.hinges.as_ref(), result.solved.as_deref());
        crate::gui::editor::optimize_panel::refresh(ui, &st, hinges);
    }

    push_viewport_after_background_solve(
        ui,
        render_ctx,
        generations,
        StoneGeometryBuf {
            planes: result.planes,
            tools: result.tools,
            placements: result.placements,
            frosted: result.frosted,
            preform_plane_count: result.design.preform.plane_count(),
        },
        result.solved,
        &result.design,
        Measured {
            gear: result.gear,
            surfaces: result.surfaces,
            radius: result.radius,
        },
    );
}

/// The time the strip shows beside "Solved".
fn set_solve_duration(ui: &MainWindow, elapsed: Duration) {
    ui.global::<EditorModel>()
        .set_last_solve_duration_ms(i32::try_from(elapsed.as_millis()).unwrap_or(i32::MAX));
}

/// The panel of a design that does not solve: no masts, so dashes, no millimeters, no facets,
/// no schedule and no verdict. An Adopt's notice rides on this completion.
fn push_unsolved_panel(ui: &MainWindow, design: &Design, n_d: f64, texts: UnsolvedTexts) {
    push_unsolved_fields(ui, design, &texts.status_text, n_d);
    push_marked_rows(ui, &RowMarks::live(ui), texts.tiers);
    let model = ui.global::<EditorModel>();
    model.set_status_text(texts.status_text.into());
    model.set_status_is_problem(texts.status_is_problem);
    model.set_solve_state(if texts.status_is_problem {
        SolverState::Failed
    } else {
        SolverState::Solved
    });
    // The rows show no solve.
    super::forget_panel();
    // The worked-example guide's "Solve and check" step may complete here.
    crate::gui::editor::guide::check_design_progress(ui, design);
    push_warnings_and_yield(ui, texts.warning_counts, texts.warnings, texts.yield_texts);
}

/// The warning list with the tier row of each entry, the warning counts and the four yield
/// texts of a landed solve. `warnings` is `(tier index, text)` pairs.
fn push_warnings_and_yield(
    ui: &MainWindow,
    counts: WarningCounts,
    warnings: Vec<(usize, String)>,
    yield_texts: (String, String, String, String),
) {
    crate::gui::editor::view::push_warning_counts(ui, counts);
    let warning_tiers: Vec<i32> = warnings
        .iter()
        .map(|(index, _)| pleochroma_editor::view_model::rows::log_row_index(*index))
        .collect();
    let model = ui.global::<EditorModel>();
    model.set_manufacturability_warnings(ModelRc::new(VecModel::from(
        warnings
            .into_iter()
            .map(|(_, text)| SharedString::from(text))
            .collect::<Vec<_>>(),
    )));
    model.set_manufacturability_warning_tiers(ModelRc::new(VecModel::from(warning_tiers)));
    let (vol_yield_text, carat_text, sg_used_text, fit_text) = yield_texts;
    model.set_volumetric_yield_text(vol_yield_text.into());
    model.set_carat_weight_text(carat_text.into());
    model.set_specific_gravity_used_text(sg_used_text.into());
    model.set_preform_fit_warning(fit_text.into());
}

/// What goes with the planes of a landed solve: the index wheel and what the worker measured.
struct Measured {
    /// Index-wheel tooth count and index offset in teeth.
    gear: (u32, f64),
    surfaces: Vec<(GpuFacetPlane, u32)>,
    radius: FrameRadius,
}

/// The redraw of a landed solve, read from the render context after it claimed the planes:
/// the camera of `ctx` (a Stone Pose turns it) and the whole index wheel of `design`, its
/// symmetry included.
pub(in crate::gui::editor) fn landed_redraw(
    ctx: &RenderContext,
    design: &Design,
    size: (u32, u32),
    view_mode: u8,
) -> StoneRedraw {
    let meta = &design.meta;
    StoneRedraw {
        // A new stone, not a moved view of the one published last.
        echo: false,
        wheel: Some(GearWheel::whole(
            meta.gear_teeth_abs(),
            meta.gear_index_offset,
            meta.symmetry_order,
            meta.mirror,
        )),
        ..design_redraw(ctx, size, view_mode)
    }
}

/// The viewport, solid-preview redraw and tilt-staleness tail of
/// [`apply_background_solve_result`]. Stops early when the solve no longer owns
/// `render_ctx`'s shared plane slot.
///
/// `stone` is the finished design's geometry. While the Cut slider has the design cut
/// back, the stone at that cut is pushed instead ([`cut_slider::stone_at_cut`]), to the
/// path tracer and the solid raster alike.
fn push_viewport_after_background_solve(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    generations: SolveGenerations,
    stone: StoneGeometryBuf,
    solved: Option<Vec<SolvedTier>>,
    design: &Arc<Design>,
    measured: Measured,
) {
    let cut = cut_slider::sync_model(ui, design);
    let stone = cut_slider::stone_at_cut(stone, design, solved.as_deref(), cut);
    let planes = Arc::new(stone.planes);
    // The first result after a New/Load/Open frames the stone unless the cutter has
    // zoomed. The worker measures the finished stone. A cut-back or unmeasured stone
    // needs its own measurement here, before the lock.
    let framing = super::scheduling::frame_pending()
        .then(|| match (cut, measured.radius) {
            (None, FrameRadius::Measured(radius)) => fit_view::framing_of(ui, render_ctx, radius),
            (None, FrameRadius::NoSolid) => None,
            _ => fit_view::auto_frame_distance(ui, render_ctx, &planes),
        })
        .flatten();
    // Asked before the context is locked: a preview keeps the picture through this redraw.
    let kept = crate::gui::editor::stone_preview::keeps_the_stone(ui);
    let pending_effect_edit = stone_effects::live_edit_pending(ui);
    let mut ctx = RenderContext::lock(render_ctx);
    // A Library pick or a job view made while this solve ran keeps the viewport. The
    // editor's next load or edit claims it back, so this claim must not override it.
    // The number of the start: an edit that left the stone as it is takes nothing back from a
    // library design.
    if ctx.library_took_over_since(generations.dispatched) {
        return;
    }
    let reclaiming = matches!(ctx.planes_owner, PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. });
    // The solved stone's number, not the live counter: a result for an older design must not
    // outrank a newer edit's claim (`may_claim_active_planes` compares them).
    if !ctx.claim_active_geometry(
        planes,
        Arc::new(stone.tools),
        stone.placements,
        stone.preform_plane_count,
        Some(measured.gear),
        PlanesOwner::Editor {
            generation: generations.now,
        },
    ) {
        return;
    }
    ctx.claim_active_frosted(stone.frosted);
    ctx.claim_active_surfaces(measured.surfaces);
    // The panel refresh left a library or job stone's width and effects alone. The claimed
    // editor stone needs its own look before the render sees its planes.
    let reclaimed = reclaiming.then(|| sync_stone_from_design(&mut ctx, design, pending_effect_edit));
    // Re-checked under the lock: the cutter may have zoomed while the stone was measured.
    if let Some(framing) = framing
        && fit_view::is_unzoomed(ctx.distance)
    {
        ctx.distance = framing.distance;
        ctx.frame_shift = framing.shift;
        fit_view::note_auto_framed(framing.distance);
    }
    super::scheduling::clear_frame_pending();
    ctx.dirty = true;
    let owner = ctx.planes_owner;
    let view_mode = view_mode_index(ui.global::<SolidPreviewModel>().get_view_mode());
    // The redraw must use the letterboxed size for the Path-traced/Both views, as
    // `camera_lighting::contained_request_size` describes. A raw viewport size here
    // would misregister picking after every background solve.
    let size = planned_frame_size(ui, view_mode, (ctx.width, ctx.height));
    let redraw = landed_redraw(&ctx, design, size, view_mode);
    drop(ctx);
    // The Design picture shows a "Cut: ..." pill only while the picture is the editor's design.
    crate::gui::editor::push_viewport_owner(ui, owner);
    if let Some(stone) = reclaimed {
        publish_stone_fields(ui, render_ctx, design, pending_effect_edit, stone);
    }
    // The tracer's planes carry the solved stone's number, so the marker "out of date" clears.
    push_trace_staleness_of(ui, render_ctx, generations.now);
    let (preview_state, solid_last_solved) =
        RUNTIME.with(|rt| (rt.preview_state.clone(), rt.solid_last_solved.clone()));
    if let Some(preview_state) = &preview_state {
        publish_caption_inset(ui, preview_state);
        if !kept {
            preview_state.request_redraw(redraw);
        }
    }
    let solved_fresh = solved.is_some();
    if let (Some(solved), Some(cache)) = (solved, solid_last_solved.clone()) {
        // Stamped with the solved stone's number: the check above confirmed that the live
        // design is the one this solve ran against.
        *cache.lock().unwrap_or_else(PoisonError::into_inner) = Some(LastSolved::for_design(
            generations.now,
            solved,
            Arc::clone(design),
        ));
    }
    // The redraw above is a `Reproject`, which carries no `Design` and clears the
    // hover/label tables. Plan this design too, after the cache write so the fresh masts
    // chain; a full solve runs only when this solve left none.
    if let (Some(preview_state), Some(cache)) = (preview_state, solid_last_solved) {
        submit_preview_replan_for(
            ui,
            render_ctx,
            &preview_state,
            &cache,
            ReplanSource {
                design,
                generation: generations.now,
            },
            BTreeSet::new(),
            !solved_fresh,
        );
    }

    // If the tilt dialog is open, request a fresh sweep. `AxesCacheKey` hashes the
    // planes, so this does nothing when the planes did not change.
    if ui.global::<TiltModel>().get_dialog_open() {
        ui.global::<TiltModel>().invoke_request_tilt_profile_axes();
    }
}

/// What a finished solve is worth for the design that is open now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Landing {
    /// The result describes the open design.
    Apply,
    /// The masts are those of the open design, the look of the panel is not.
    MastsOnly,
    /// The result describes another design.
    Drop,
}

/// `live` is the generation of the open design. `masts` and `live_masts` are the newest
/// generations with the same masts as the design that was solved and as the open one.
const fn landing(generations: SolveGenerations, live: u64, masts: u64, live_masts: u64) -> Landing {
    if generations.describes(live) {
        Landing::Apply
    } else if masts == live_masts {
        Landing::MastsOnly
    } else {
        Landing::Drop
    }
}

/// Builds the panel anew for the open design from masts that are still right. `solved` is
/// `None` for a design that has none: then it is solved again, so the reason is told in the
/// words of now.
///
/// `live` is `None` while a callback holds the editor's state: then the strip says "Not
/// solved", so that it never says "Solving..." with nothing running.
pub(in crate::gui::editor) fn rebuild_for_the_look(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    live: Option<LiveDesign>,
    solved: Option<Vec<SolvedTier>>,
) {
    match live {
        Some(live) => dispatch_with(ui, render_ctx, live, solved),
        None => push_not_solved(ui),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, EditorModel, FrameRadius, Landing, MainWindow, Measured, Mutex, PlanesOwner,
        RenderContext, SolveGenerations, StoneGeometryBuf, landing,
        push_viewport_after_background_solve, stone_effects,
    };
    use crate::{SettingsModel, gui::editor::{auto_solve::carry_over, state::EditorState}};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle as _;

    #[test]
    fn a_finished_solve_is_applied_rebuilt_or_dropped() {
        let answer = |now, live, masts, live_masts| {
            let generations = SolveGenerations { dispatched: 5, now };
            landing(generations, live, masts, live_masts)
        };
        assert_eq!(answer(6, 6, 6, 6), Landing::Apply, "a range choice");
        assert_eq!(answer(5, 7, 7, 7), Landing::MastsOnly, "a look");
        assert_eq!(answer(5, 7, 6, 7), Landing::Drop, "a look, then a tier edit");
        assert_eq!(answer(5, 6, 5, 6), Landing::Drop, "a tier edit");
    }

    fn land_14_mm_stone(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
        let mut design = EditorState::fresh().design.clone();
        design.girdle_diameter_mm = Some(14.0);
        design.render_effects.girdle_frosted = true;
        push_viewport_after_background_solve(
            ui, render_ctx,
            SolveGenerations { dispatched: 5, now: 5 },
            StoneGeometryBuf {
                planes: Vec::new(), tools: Vec::new(), placements: Vec::new(),
                frosted: Vec::new(), preform_plane_count: 0,
            },
            None,
            &Arc::new(design),
            Measured {
                gear: (96, 0.0),
                surfaces: Vec::new(),
                radius: FrameRadius::Unmeasured,
            },
        );
    }

    fn stone_state(render_ctx: &Arc<Mutex<RenderContext>>) -> (PlanesOwner, u32, bool) {
        let ctx = RenderContext::lock(render_ctx);
        (ctx.planes_owner, ctx.stone_width_mm.to_bits(), ctx.switches.girdle_frosted)
    }

    #[test]
    fn an_editor_claim_restores_its_size_without_taking_back_pending_effects() {
        on_ui_thread(|| {
            for held in [PlanesOwner::Catalogue { entry_id: 7 }, PlanesOwner::Job { job_id: 9 }] {
                for pending in [false, true] {
                    let ui = MainWindow::new().expect("the window is built");
                    let ctx = Arc::new(Mutex::new(RenderContext {
                        planes_owner: held,
                        stone_width_mm: 6.0,
                        ..RenderContext::default()
                    }));
                    if pending {
                        stone_effects::mark_live_edit_pending(&ui);
                    }
                    land_14_mm_stone(&ui, &ctx);
                    assert_eq!(
                        stone_state(&ctx),
                        (PlanesOwner::Editor { generation: 5 }, 14.0_f32.to_bits(), !pending),
                        "{held:?}, pending effect edit {pending}",
                    );
                    assert_eq!(ui.global::<EditorModel>().get_stone_width_pulse(), 1);
                    assert_eq!(ui.global::<SettingsModel>().get_girdle_frosted(), !pending);
                }
            }
        });
    }

    #[test]
    fn a_solve_that_cannot_claim_the_picture_does_not_change_its_size_or_effects() {
        on_ui_thread(|| {
            for (held, takeover) in [
                (PlanesOwner::Catalogue { entry_id: 7 }, Some(5)),
                (PlanesOwner::Job { job_id: 9 }, Some(5)),
                (PlanesOwner::Editor { generation: 6 }, None),
            ] {
                let ui = MainWindow::new().expect("the window is built");
                let ctx = Arc::new(Mutex::new(RenderContext {
                    planes_owner: held,
                    catalogue_over_generation: takeover,
                    stone_width_mm: 6.0,
                    ..RenderContext::default()
                }));
                let original = stone_state(&ctx);
                land_14_mm_stone(&ui, &ctx);
                assert_eq!(stone_state(&ctx), original, "{held:?}");
                assert_eq!(ui.global::<EditorModel>().get_stone_width_pulse(), 0);
                assert!(!ui.global::<SettingsModel>().get_girdle_frosted());
            }
        });
    }

    #[test]
    fn a_solve_started_before_the_choice_still_describes_the_design() {
        carry_over(5, 6);
        let solve = SolveGenerations::of(5);
        assert_eq!((solve.dispatched, solve.now), (5, 6));
        assert!(solve.describes(6));
        assert!(!solve.describes(5));
        assert!(!solve.describes(7));
    }
}
