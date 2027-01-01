//! The replan-on-edit request path of the shared viewport.
//!
//! [`submit_preview_replan`] and its
//! variants hand an edit to the solid preview's worker thread, which also builds the panel of
//! a plan that needs one; [`push_late_findings`] adds the findings that follow its frame.

use super::{
    super::{
        solved_panel::PanelLook,
        tier_rows::{RowMarks, push_marked_rows},
    },
    planned_frame_size,
};
use crate::{
    EditorModel, MainWindow, SolidPreviewModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{
            auto_solve, frame_updates_mast_cache,
            manipulate::note_committed_replan_submitted,
            stone_preview,
            state::{EditorState, tier_items_from_solved_with_warnings},
        },
        render::{camera_lighting::view_mode_index, pose_camera::solid_camera},
        solid_preview::{
            cut_slider,
            preview_state::{
                CameraPose, LastSolved, ReplanRequest, SolidLastSolved, SolidPreviewState,
            },
        },
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use pleochroma_editor::view_model::rows::manufacturability_warnings_counted_with;
use pleochroma_solid::preview::view::ReplanBasis;
use slint::{ComponentHandle, SharedString};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering as AtomicOrdering},
};

/// Submits a replan-on-edit request to the Solid preview's worker thread. The solve
/// (`resolve_dirty` or `Design::solve`) never runs on the UI thread.
///
/// `dirty` names the tiers the edit touched; it may be empty for an edit outside the tiers
/// (material, preform, girdle width): such an edit still solves, because it can move masts
/// of tiers it did not touch ([`replan_basis_for_cache`]). Pass `force_full_solve: true` for
/// an edit whose blast radius is not tracked (undo/redo, a gear remap, a symmetry change).
/// A full `solve()` is always correct, while a chained `resolve_dirty` is only correct when
/// `dirty` is exact.
///
/// The request carries `state.generation`. A matching `Design` snapshot is stashed by
/// `auto_solve::stash_current_design`, and taken back by
/// `auto_solve::take_matching_design` when the frame reaches
/// `gui::solid_sink::SlintSolidSink::apply`.
pub(in crate::gui::editor) fn submit_preview_replan(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    state: &EditorState,
    dirty: BTreeSet<usize>,
    force_full_solve: bool,
) {
    submit_preview_replan_for(
        ui,
        render_ctx,
        preview_state,
        solid_last_solved,
        ReplanSource {
            design: &Arc::new(state.design.clone()),
            generation: state.generation.load(AtomicOrdering::Relaxed),
        },
        dirty,
        force_full_solve,
    );
}

/// The `design` and `generation` of a replan, bundled so that
/// [`submit_preview_replan_for`] stays under clippy's argument-count limit.
#[derive(Clone, Copy)]
pub(in crate::gui::editor) struct ReplanSource<'a> {
    /// Shared with the stash and the replan request, so a submission copies nothing.
    pub(in crate::gui::editor) design: &'a Arc<Design>,
    pub(in crate::gui::editor) generation: u64,
}

/// What a replan of `design` (at `generation`) starts from, read off the mast cache
/// ([`LastSolved`]: the masts, the generation and the design they were solved for).
///
/// - a forced full solve, or no usable cache: [`ReplanBasis::FullSolve`];
/// - masts of THIS generation (a finished auto-solve files its masts under its own
///   generation; a tier click replans the same design): [`ReplanBasis::Current`], drawn with
///   no solve;
/// - masts of a design that solves like this one (`Design::solves_like`: every input of the
///   solve is equal, as after an edit of the material or a finish): [`ReplanBasis::Current`]
///   whatever the generation gap, drawn with no solve;
/// - masts of the generation before, of a design that does not solve like this one (or whose
///   design the cache does not know): [`ReplanBasis::Chain`] with `dirty`. A chain always
///   solves, also with an empty `dirty`, because an edit outside the tiers (the girdle
///   width, a tier target, the preform) moves masts of tiers it did not touch;
/// - older masts are likely misaligned with `dirty`'s tier indices: a full solve.
///
/// The planner falls back to a full solve on a length mismatch, which `Current` also checks
/// here: masts that do not fit the design's tiers are never claimed to be its solve.
#[must_use]
pub(in crate::gui::editor) fn replan_basis_for_cache(
    cache: Option<&LastSolved>,
    design: &Design,
    generation: u64,
    dirty: &BTreeSet<usize>,
    force_full_solve: bool,
) -> ReplanBasis {
    if force_full_solve {
        return ReplanBasis::FullSolve;
    }
    let Some(held) = cache else {
        return ReplanBasis::FullSolve;
    };
    let solves_alike = held.masts.len() == design.tiers.len()
        && held
            .design
            .as_ref()
            .is_some_and(|solved_for| solved_for.solves_like(design));
    if held.generation == generation || solves_alike {
        ReplanBasis::Current {
            masts: held.masts.clone(),
        }
    } else if held.generation + 1 == generation {
        ReplanBasis::Chain {
            last_solved: held.masts.clone(),
            dirty: dirty.clone(),
        }
    } else {
        ReplanBasis::FullSolve
    }
}

/// Whether a selection change (a tier click) forces a full solve: never. It replans the same
/// design at the same generation with no tier dirty, so the cached masts chain and the
/// planner draws them without a solver.
pub(in crate::gui::editor) const SELECTION_FORCES_FULL_SOLVE: bool = false;

/// The basis a tier click's replan starts from ([`replan_basis_for_cache`] with no tier
/// dirty and [`SELECTION_FORCES_FULL_SOLVE`]): the one [`submit_selection_replan`] submits.
#[must_use]
pub(in crate::gui::editor) fn selection_replan_basis(
    cache: Option<&LastSolved>,
    design: &Design,
    generation: u64,
) -> ReplanBasis {
    replan_basis_for_cache(
        cache,
        design,
        generation,
        &BTreeSet::new(),
        SELECTION_FORCES_FULL_SOLVE,
    )
}

/// The replan a tier click submits: the same design at the same generation, so the masts
/// the auto-solve filed are the current ones and the planner adds no solve
/// ([`selection_replan_basis`]).
pub(in crate::gui::editor) fn submit_selection_replan(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    state: &EditorState,
) {
    let generation = state.generation.load(AtomicOrdering::Relaxed);
    let basis = selection_replan_basis(
        solid_last_solved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref(),
        &state.design,
        generation,
    );
    let source = ReplanSource {
        design: &Arc::new(state.design.clone()),
        generation,
    };
    submit_preview_replan_with_basis(ui, render_ctx, preview_state, source, basis);
}

/// The body of [`submit_preview_replan`], taking a [`ReplanSource`] snapshot instead of a
/// live `&EditorState`, so a caller that holds no live state can resubmit a replan.
pub(in crate::gui::editor) fn submit_preview_replan_for(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    source: ReplanSource<'_>,
    dirty: BTreeSet<usize>,
    force_full_solve: bool,
) {
    // The basis is asked for with no tier dirty; a chain then takes the caller's `dirty` by
    // move instead of cloning it (the dirty set never decides which basis is chosen).
    let asked = {
        let cache = solid_last_solved
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        replan_basis_for_cache(
            cache.as_ref(),
            source.design,
            source.generation,
            &BTreeSet::new(),
            force_full_solve,
        )
    };
    let basis = match asked {
        ReplanBasis::Chain { last_solved, .. } => ReplanBasis::Chain { last_solved, dirty },
        other => other,
    };
    submit_preview_replan_with_basis(ui, render_ctx, preview_state, source, basis);
}

/// [`submit_preview_replan_for`] with the `last_solved` masts passed in, for a design that is
/// not the committed one: the shared cache only holds the committed design's masts. The
/// Slice tool's provisional replans pass their previous frame's masts with
/// `dirty = {provisional tier}`, so `live_update::plan_preview` re-solves. `None` means a
/// full solve; masts are always a chain (they are the masts of the design before).
pub(in crate::gui::editor) fn submit_preview_replan_chained(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    source: ReplanSource<'_>,
    dirty: BTreeSet<usize>,
    last_solved: Option<Vec<SolvedTier>>,
) {
    let basis = last_solved.map_or(ReplanBasis::FullSolve, |last_solved| ReplanBasis::Chain {
        last_solved,
        dirty,
    });
    submit_preview_replan_with_basis(ui, render_ctx, preview_state, source, basis);
}

/// What a replan of `design` is drawn with, read from the render context: the camera, the render
/// size and the refractive index.
///
/// The camera is the one the Solid raster draws with: a Stone Pose turns it (`pose_camera`).
pub(super) fn replan_render_inputs(
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &Design,
) -> (CameraPose, (u32, u32), f64, bool, PanelLook) {
    let ctx = render_ctx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (
        solid_camera(&ctx),
        (ctx.width, ctx.height),
        // `_with` resolves a CUSTOM
        // catalogue material by name too, not only a built-in preset -- the
        // bare accessor silently falls back to 1.5442 (fused quartz) for any
        // design named after a custom material, which the tilt overlay this
        // `n_d` feeds (`tier_items`'s critical-angle margin column) would then
        // measure against the wrong critical angle with nothing on screen
        // saying so.
        design.effective_refractive_index_with(&ctx.custom_materials),
        matches!(ctx.planes_owner, PlanesOwner::Builtin | PlanesOwner::Editor { .. }),
        PanelLook::of(&ctx),
    )
}

/// Whether a plan is made with a look, so that its worker builds the panel: only for the
/// committed design, when a frame may show the panel and the whole one is not on screen yet.
const fn wants_panel(committed: bool, may_push: bool, whole: bool) -> bool {
    committed && may_push && !whole
}

/// The body of every replan submission: reads the view's settings and hands the request, with
/// `basis`, to the worker.
fn submit_preview_replan_with_basis(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    source: ReplanSource<'_>,
    basis: ReplanBasis,
) {
    let ReplanSource { design, generation } = source;
    let (camera, render_size, n_d, design_owns_picture, look) =
        replan_render_inputs(render_ctx, design);
    let whole = auto_solve::panel_is_whole(generation, &look);
    let look = wants_panel(
        frame_updates_mast_cache(generation),
        auto_solve::preview_may_push_status(ui),
        whole,
    )
    .then_some(look);
    // Under a standing preview the design is planned as ever, but its plan only files the
    // masts, rows and findings; the preview is drawn again below.
    let stands = frame_updates_mast_cache(generation) && stone_preview::keeps_the_stone(ui);
    // A selected concave row sits past the flat tiers (`design.tiers.len() + concave index`).
    // `FacetMap::overlay_flags` tints that tier's tool facets from it. Indices past the last
    // concave row are dropped.
    let selected_tier = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index())
        .ok()
        .filter(|&index| index < design.tiers.len() + design.concave_tiers.len());
    let view_mode = view_mode_index(ui.global::<SolidPreviewModel>().get_view_mode());
    // Sized by `planned_frame_size`.
    let size = planned_frame_size(ui, view_mode, render_size);
    let tint_preform = ui.global::<SolidPreviewModel>().get_tint_preform_planes();
    let enlarged_panel = ui
        .global::<SolidPreviewModel>()
        .get_diagram_enlarged_panel();
    // One `Arc<Design>` per edit, shared by the stash and the request. The landing frame takes
    // the design back from the stash, because the editor's design may have moved on; ticks and
    // proposed angles are read from the live state then.
    // The Slice tool's provisional design (a reserved generation) is not the live design.
    // Stashing it would overwrite the committed snapshot and leave the stash
    // on the wrong design. `frame_updates_mast_cache` tells the two apart.
    if frame_updates_mast_cache(generation) {
        // A committed job takes the plan gate's single slot, so a queued provisional replan
        // is dropped and the Slice tool must not wait for its frame.
        note_committed_replan_submitted(ui);
        auto_solve::stash_current_design(generation, Arc::clone(design));
    }
    // Read here, not cached on `SolidPreviewState` alone, so the slider and the redraw agree
    // on the shown cut (`None` is finished, `Some(0)` the rough). Only a committed replan
    // refreshes the slider's fields from this design; a provisional Slice design has one
    // tier too many. The Diagram always shows the finished design.
    let position_steps = if frame_updates_mast_cache(generation) {
        cut_slider::sync_model(ui, design)
    } else {
        cut_slider::current_steps(ui, design)
    };
    // The cut the slider shows now, for the clicks that land before this replan's frame does;
    // a provisional Slice design has one tier too many and records nothing.
    if frame_updates_mast_cache(generation) {
        preview_state.set_live_cut_tiers(position_steps.and_then(|steps| {
            pleochroma_solid::live_update::limit_cut_tiers(
                design,
                pleochroma_solid::live_update::CutLimit::Steps(steps),
            )
        }));
    }
    let is_diagram = crate::gui::view_modes::EditViewMode::from_raw(i32::from(view_mode))
        == crate::gui::view_modes::EditViewMode::Diagram;
    preview_state.request_replan(ReplanRequest {
        takes_picture: design_owns_picture && !stands,
        cut_steps: cut_steps_for(position_steps, is_diagram),
        design: Arc::clone(design),
        basis,
        camera,
        size,
        selected_tier,
        n_d,
        view_mode,
        generation,
        tint_preform,
        enlarged_panel,
        look,
    });
    if stands {
        stone_preview::redraw(ui);
    }
}

/// The Cut To position a replan is drawn at: the slider's, except in the Diagram view, which
/// always shows the finished design.
const fn cut_steps_for(position: Option<usize>, is_diagram: bool) -> Option<usize> {
    if is_diagram { None } else { position }
}

#[cfg(test)]
mod chain_tests;

/// Refreshes the tier rows and warning list with the full manufacturability `findings` of a
/// frame that has already landed. The plan worker submits the frame before its costly
/// concave-tool check, so the first push only had the checks that need no solid. Status,
/// yield figures and verdict chips do not depend on the findings and are left alone.
///
/// The caller has already checked that `design` is still the editor's design. With
/// Auto-Solve Off and a design the last edit left "Not solved" nothing is pushed, and the
/// answer is `false`.
pub(in crate::gui::editor) fn push_late_findings(
    ui: &MainWindow,
    design: &Design,
    solved: &[SolvedTier],
    custom_materials: &[pleochroma::optics::materials::GemMaterial],
    findings: &[ManufacturabilityWarning],
) -> bool {
    // Auto-Solve Off with a "Not solved" design: the frame never pushed its rows
    // (`editor::apply_matching_preview_frame`), so its findings must not either.
    if !auto_solve::preview_may_push_status(ui) {
        return false;
    }
    let n_d = design.effective_refractive_index_with(custom_materials);
    push_tier_rows(ui, design, solved, n_d, Some(findings));
    push_warning_list(ui, design, solved, Some(findings));
    true
}

/// The tier table's rows for `design` from its masts, marked from the live editor state.
/// `precomputed_warnings` is the plan worker's manufacturability pass, when it has one.
fn push_tier_rows(
    ui: &MainWindow,
    design: &Design,
    solved: &[SolvedTier],
    n_d: f64,
    precomputed_warnings: Option<&[ManufacturabilityWarning]>,
) {
    let tiers = tier_items_from_solved_with_warnings(design, solved, n_d, precomputed_warnings);
    push_marked_rows(ui, &RowMarks::live(ui), tiers);
}

/// The manufacturability warning list and the tier index each one is about.
fn push_warning_list(
    ui: &MainWindow,
    design: &Design,
    solved: &[SolvedTier],
    precomputed_warnings: Option<&[ManufacturabilityWarning]>,
) {
    // Tagged pairs rather than plain text, so the tier index survives to
    // `manufacturability_warning_tiers`, which `editor_tier_table.slint` reads to flag the row.
    let (tagged_warnings, counts) =
        manufacturability_warnings_counted_with(design, solved, precomputed_warnings);
    super::super::panel_stale::push_warning_counts(ui, counts);
    let warning_tiers: Vec<i32> = tagged_warnings
        .iter()
        .map(|(index, _)| pleochroma_editor::view_model::rows::log_row_index(*index))
        .collect();
    let warnings: Vec<SharedString> = tagged_warnings
        .into_iter()
        .map(|(_, text)| SharedString::from(text))
        .collect();
    super::super::state::push_rows(
        &ui.global::<EditorModel>().get_manufacturability_warnings(),
        warnings,
        |model| {
            ui.global::<EditorModel>()
                .set_manufacturability_warnings(model);
        },
    );
    super::super::state::push_rows(
        &ui.global::<EditorModel>()
            .get_manufacturability_warning_tiers(),
        warning_tiers,
        |model| {
            ui.global::<EditorModel>()
                .set_manufacturability_warning_tiers(model);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{cut_steps_for, wants_panel};

    #[test]
    fn only_a_committed_plan_without_its_panel_on_screen_wants_one() {
        for committed in [false, true] {
            for may_push in [false, true] {
                for whole in [false, true] {
                    assert_eq!(
                        wants_panel(committed, may_push, whole),
                        (committed, may_push, whole) == (true, true, false),
                        "{committed} {may_push} {whole}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_diagram_is_never_cut() {
        assert_eq!(cut_steps_for(Some(3), false), Some(3));
        assert_eq!(cut_steps_for(Some(3), true), None);
        assert_eq!(cut_steps_for(None, false), None);
        assert_eq!(cut_steps_for(None, true), None);
    }
}
