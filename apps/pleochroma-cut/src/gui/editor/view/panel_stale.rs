//! The editor panel refresh without a solve.
//!
//! [`refresh_editor_panel_stale`] runs after every edit that is not the explicit "Solve". It is
//! the counterpart of [`super::panel::refresh_editor_panel`]. The Deep Solve and
//! Optimize availability pushes are shared by both paths.

use super::{
    design_label::design_label,
    panel::{push_design_yield_texts, push_tier_list_and_undo_redo},
    solve_results::deep_solve_hint,
    state::{
        EditorState, ScratchGroup, ScratchGroups, tier_items_stale_with_last_solved,
    },
};
use crate::{
    AngleItem, EditorModel, SolverState, UndoRedoLabels,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{auto_solve, optimize_panel::Hinges, stale},
        solid_preview::preview_state::SolidLastSolved,
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_editor::{
    HistoryDesignId, ResultBasis,
    view_model::rows::{LastSolve, manufacturability_warnings_counted},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering as AtomicOrdering},
};

/// The design state the Tier inspector form was last reconciled against: the edit
/// generation and the tier count. Two equal marks mean no edit landed in between,
/// so the form has nothing to re-seed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FormSyncMark {
    /// `EditorState::generation` at the last refresh.
    generation: u64,
    /// `design.tiers.len()` at the last refresh.
    tier_count: usize,
}

crate::gui::window_local::window_local! {
    /// The [`FormSyncMark`] the last refresh recorded (`None` before the first). UI
    /// thread only: every caller is a Slint callback, and keeping the mark here leaves
    /// `EditorState` untouched by a purely presentational bookkeeping value.
    static LAST_FORM_SYNC: Option<FormSyncMark>, holds: |_| false;
}

/// Whether the Tier form owes a re-seed after a refresh, and if so whether the tier
/// COUNT changed since the previous one (the payload of
/// `EditorModel.form_reseed_tier_count_changed`).
///
/// `None` when nothing changed since `last` (a refresh that follows no edit, e.g.
/// the availability pushes, must never disturb a form the cutter is typing into) or
/// when the selection does not survive (`selection_survives == false`: the form is
/// blanked through `form_reset_pulse` instead, and re-seeding a row that is gone
/// would resurrect it). A missing `last` re-seeds once, since nothing is known about
/// what the form was built from.
fn form_reseed_request(
    last: Option<FormSyncMark>,
    now: FormSyncMark,
    selection_survives: bool,
) -> Option<bool> {
    if !selection_survives {
        return None;
    }
    match last {
        Some(previous) if previous == now => None,
        Some(previous) => Some(previous.tier_count != now.tier_count),
        None => Some(false),
    }
}

/// Bumps `EditorModel.form_reseed_pulse` with `form_reseed_tier_count_changed`
/// written first, so `EditorView`'s watcher reads the matching flag.
///
/// A plain increment rather than a flag: a same-value property write raises no
/// `changed` (see `EditorModel.form_reset_pulse`'s doc comment for the rule).
fn push_form_reseed_pulse(ui: &crate::MainWindow, tier_count_changed: bool) {
    let model = ui.global::<EditorModel>();
    model.set_form_reseed_tier_count_changed(tier_count_changed);
    let pulse = model.get_form_reseed_pulse();
    model.set_form_reseed_pulse(pulse.wrapping_add(1));
}

/// The note and the cheater offset of each row of the identities list (the flat tiers, then the
/// concave ones), notes first: "" for none and for a concave row.
fn annotation_texts(state: &EditorState) -> (Vec<SharedString>, Vec<SharedString>) {
    let flat = state.design.tiers.len();
    (0..flat + state.design.concave_tiers.len())
        .map(|row| {
            let tier = (row < flat).then_some(row);
            let note = tier
                .and_then(|row| state.design.tier_note(row))
                .map_or_else(SharedString::new, SharedString::from);
            let offset = tier
                .and_then(|row| state.design.cheater_offset_deg(row))
                .map_or_else(SharedString::new, |deg| deg.to_string().into());
            (note, offset)
        })
        .unzip()
}

/// Re-seeds the Tier inspector form when an edit landed since the previous refresh and the
/// selected tier is still there.
///
/// The form is a snapshot that only a selection change loads. Without this, an edit that keeps
/// the selection would leave pre-edit values in the form, and its next commit would write them back.
/// `EditorInspector.reseed_after_external_change` decides what the pulse does per form: a clean
/// form follows the design, a dirty one keeps the draft.
pub(super) fn sync_tier_form_with_design(ui: &crate::MainWindow, state: &EditorState) {
    let model = ui.global::<EditorModel>();
    if model.get_tier_form_revision().as_str() != state.current_generation().to_string() {
        let identities: Vec<SharedString> = (0..state.design.tiers.len()
            + state.design.concave_tiers.len())
            .map(|row| state.tier_form_identity(row).into())
            .collect();
        model.set_tier_form_identities(ModelRc::new(VecModel::from(identities)));
        let (notes, offsets) = annotation_texts(state);
        model.set_tier_note_texts(ModelRc::new(VecModel::from(notes)));
        model.set_tier_cheater_texts(ModelRc::new(VecModel::from(offsets)));
        model.set_tier_form_revision(state.current_generation().to_string().into());
    }
    let now = FormSyncMark {
        generation: state.generation.load(AtomicOrdering::Relaxed),
        // Concave tiers count too: a concave row is a selectable table row, and adding or
        // removing one is as structural as it is for a flat tier.
        tier_count: state.design.tiers.len() + state.design.concave_tiers.len(),
    };
    let previous = LAST_FORM_SYNC.with_mut(|last| last.replace(now));
    let selected = ui.global::<EditorModel>().get_selected_tier_index();
    let selection_survives = usize::try_from(selected).is_ok_and(|index| index < now.tier_count);
    if let Some(tier_count_changed) = form_reseed_request(previous, now, selection_survives) {
        push_form_reseed_pulse(ui, tier_count_changed);
    }
}

/// Pushes Deep Solve's `available` and `hint` properties (see [`deep_solve_hint`]). Both refresh
/// paths call it, since whether there is anything to repair depends on the tier list.
pub(super) fn refresh_deep_solve_availability(ui: &crate::MainWindow, state: &EditorState) {
    let (available, hint) = deep_solve_hint(state);
    ui.global::<EditorModel>()
        .set_deep_solve_available(available);
    ui.global::<EditorModel>().set_deep_solve_hint(hint.into());
}

/// Brings the Optimize tab up to date (`optimize_panel::refresh`, which owns the button's state
/// and its hint) and re-derives whether the waiting result can be applied. Both refresh paths
/// call it; `solved` is the design's current solve when the caller holds one, which the
/// Optimize tab needs to measure the hinges of a pinned design's anchored tiers.
pub(super) fn refresh_optimize_availability(
    ui: &crate::MainWindow,
    state: &EditorState,
    solved: Option<&[SolvedTier]>,
) {
    let hinges = solved.map_or(Hinges::Unknown, Hinges::Solve);
    crate::gui::editor::optimize_panel::refresh(ui, state, hinges);
}

/// The no-solve counterpart of [`super::panel::refresh_editor_panel`], run after every edit
/// except the explicit "Solve". The tier rows come from the last solve where `dirty` does not
/// name them. The validation banner shows a fixed "not solved" message. This function never
/// calls `Design::solve`, not even indirectly.
///
/// It re-seeds the Tier form (see [`sync_tier_form_with_design`]), then calls
/// [`auto_solve::on_edit`], which schedules the debounced background solve.
/// [`push_stale_content`] is the part without that call, for `refresh_all`, which dispatches
/// its own background solve.
///
/// `dirty` holds the tier indices the edit touched, as `tier_items_stale_with_last_solved`
/// reads them. Pass every index when the edit's reach is not tracked, as Undo, Redo, a gear
/// remap and a symmetry change do.
pub(in crate::gui::editor) fn refresh_editor_panel_stale(
    ui: &crate::MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    dirty: &BTreeSet<usize>,
) {
    push_stale_content(ui, render_ctx, state, dirty);
    auto_solve::on_edit(ui, render_ctx, state);
    // Every ordinary edit ends here (tier form, quick add, inline edits,
    // undo/redo, material/yield applies) -- the worked-example guide's main
    // automatic-advance hook.
    crate::gui::editor::guide::check_progress(ui, state);
}

/// Whether a finish-only edit leaves the design solved: the last-solved cache holds
/// `cached_masts` masts of `cached_generation`, the generation right before the edit
/// (`current_generation`), for as many tiers as the design has. Anything else (a cache from older
/// edits, a tier count that moved) falls back to the stale refresh.
///
/// The decision keys on the cache, not on the strip's `solve_state` label: a solved design that
/// shows a problem ("failed": a vanished facet, say) has its masts in the cache too, and a haze
/// edit must keep it exactly as it keeps a clean one.
const fn finish_keeps_solve(
    cached_generation: u64,
    cached_masts: usize,
    current_generation: u64,
    tier_count: usize,
) -> bool {
    matches!(
        cached_generation.checked_add(1),
        Some(next) if next == current_generation
    ) && cached_masts == tier_count
}

/// The masts of the last solve when a finish-only edit keeps them (see [`finish_keeps_solve`]),
/// with the cache re-stamped to `current_generation`.
fn keep_cached_masts(state: &EditorState, current_generation: u64) -> Option<Vec<SolvedTier>> {
    let cache = auto_solve::solid_last_solved()?;
    restamp_cache(&cache, current_generation, state.design.tiers.len())
}

/// [`keep_cached_masts`] over `cache` for a design of `tier_count` tiers.
fn restamp_cache(
    cache: &SolidLastSolved,
    current_generation: u64,
    tier_count: usize,
) -> Option<Vec<SolvedTier>> {
    let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let held = guard.as_ref()?;
    let keeps = finish_keeps_solve(
        held.generation,
        held.masts.len(),
        current_generation,
        tier_count,
    );
    let masts = keeps.then(|| held.masts.clone())?;
    // A finish-only edit moves no mast: the entry keeps its design as well.
    *guard = guard.take().map(|held| held.restamped(current_generation));
    drop(guard);
    Some(masts)
}

/// The refresh after an edit that only changed a finish (see `Edit::keeps_masts`: render effects,
/// material, frosting, surface). Such an edit moves no mast and no plane, so a design that was
/// solved stays solved instead of dropping to "Not solved".
///
/// A Deep Solve verdict that was current is re-stamped first, whatever else is true: it checks
/// geometry only. An Optimize result is left stale, since it scores optics.
///
/// The rest acts only when the last-solved cache holds the masts of the generation just before
/// this edit (so exactly one edit, this one, has landed since; see [`finish_keeps_solve`]). Then
/// it re-stamps that cache and the render context's planes to the new generation, retires the
/// running or waiting solve (it would only repeat the kept masts, and could leave the strip on
/// "Solving..."). With the worker's manufacturability findings of those masts at hand
/// (`kept_findings`) it pushes the panel here (a material edit changes the RI chips and the
/// weight) and re-scores the Baseline strip (its figures read the haze). Without them the solve
/// worker builds the panel from the kept masts, so the window thread never runs the pass (see
/// [`look_refresh`]). In every other state it is [`refresh_editor_panel_stale`].
///
/// While a background solve of these masts runs, it goes on; its result is brought to the look
/// of the moment it lands.
///
/// Call it only after an edit for which `Edit::keeps_masts` holds.
pub(in crate::gui::editor) fn refresh_editor_panel_finish_only(
    ui: &crate::MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &mut EditorState,
) {
    let current_generation = state.generation.load(AtomicOrdering::Relaxed);
    if let Some(before) = state.design_before_last_change().cloned() {
        state.keep_deep_solve_current(&before);
    }
    auto_solve::carry_masts(current_generation.saturating_sub(1), current_generation);
    let kept = keep_cached_masts(state, current_generation);
    if kept.is_some() {
        // The kept masts need no new solve: one that waits or runs for the design before this
        // edit would only repeat them.
        auto_solve::retire_solve(ui);
        // The picture's planes are this design's planes: carry their claim to the new
        // generation so the trace is not reported as one edit behind.
        restamp_previous_render(render_ctx, current_generation);
        super::viewport::push_trace_staleness(ui, render_ctx, state);
        push_stale_generation_badges(ui, state);
    }
    let findings = kept.as_ref().and_then(|_| {
        super::kept_findings::carry_forward(
            current_generation.saturating_sub(1),
            current_generation,
        )
    });
    match (look_refresh(kept.is_some(), findings.is_some()), kept) {
        (LookRefresh::OnTheWorker, Some(masts)) => {
            push_design_beside_the_panel(ui, render_ctx, state);
            auto_solve::rebuild_for_the_look(
                ui,
                render_ctx,
                Some(auto_solve::LiveDesign::of(state)),
                Some(masts),
            );
        }
        (LookRefresh::Here, Some(masts)) => {
            super::panel::refresh_editor_panel_from_solve_with(
                ui,
                render_ctx,
                state,
                Ok(masts.clone()),
                findings.as_deref(),
            );
            // The Baseline strip scores the masts it is fed; the figures depend on the haze.
            let fed = Arc::new(state.design.clone());
            crate::gui::editor::baseline::on_solved(&fed, &masts, current_generation);
        }
        _ => {
            if !auto_solve::solves_the_masts_of(current_generation) {
                refresh_editor_panel_stale(ui, render_ctx, state, &BTreeSet::new());
                return;
            }
            // The solve under way finds this design's masts: only what the panel shows of
            // the look changes.
            push_unsolved_content(ui, render_ctx, state, &BTreeSet::new());
        }
    }
    crate::gui::editor::guide::check_progress(ui, state);
}

/// How the panel is brought to a changed look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LookRefresh {
    /// No masts are kept: the panel shows no solve of the design.
    Stale,
    /// The masts are kept and their findings are not: the solve worker builds the panel.
    OnTheWorker,
    /// The masts and their findings are at hand: the panel is built here.
    Here,
}

/// `masts`: the last solve's masts are kept. `findings`: the worker's findings of them are.
const fn look_refresh(masts: bool, findings: bool) -> LookRefresh {
    match (masts, findings) {
        (false, _) => LookRefresh::Stale,
        (true, false) => LookRefresh::OnTheWorker,
        (true, true) => LookRefresh::Here,
    }
}

/// What the window shows of the design beside the figures of its solve: the settings, the
/// preform fields, the form texts, the history state and the label. The panel the solve worker
/// builds brings none of them.
fn push_design_beside_the_panel(
    ui: &crate::MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
) {
    let delta = state.record_scratch_push();
    super::inspector::refresh_design_settings(ui, render_ctx, state, delta);
    super::preform_push::sync_preform_edit_epoch(ui, state);
    if delta.changed(ScratchGroup::Preform) {
        super::preform_push::push_preform_shape(ui, &state.design.preform);
    }
    push_design_yield_texts(ui, state);
    sync_tier_form_with_design(ui, state);
    push_history_state(ui, state);
    ui.global::<EditorModel>()
        .set_design_label(design_label(state).into());
    refresh_deep_solve_availability(ui, state);
    crate::gui::editor::design_moved::note(ui, state);
}

fn restamp_previous_render(render_ctx: &Arc<Mutex<RenderContext>>, current_generation: u64) {
    use crate::bridge::render_thread::PlanesOwner;
    let mut ctx = RenderContext::lock(render_ctx);
    if matches!(ctx.planes_owner, PlanesOwner::Editor { generation }
        if generation.checked_add(1) == Some(current_generation))
    {
        ctx.restamp_editor_generation(current_generation);
    }
}

/// The refresh after the RI range choice changed: by a pick, a typed end, Undo or Redo.
/// `generation_before` is the generation the change started from.
///
/// The choice moves no facet, so the stone is the same one: a solve or a frame in flight is
/// carried to the new generation (`auto_solve::carry_over`), and so are the kept masts, the
/// planes' owner, the findings and the Baseline's masts. No solve status is written: a solved
/// design stays solved, a running solve keeps its banner, an unsolved design stays unsolved.
pub(in crate::gui::editor) fn refresh_after_range_change(
    ui: &crate::MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    generation_before: u64,
) {
    let now = state.current_generation();
    auto_solve::carry_over(generation_before, now);
    let masts = keep_cached_masts(state, now);
    restamp_previous_render(render_ctx, now);
    let _ = super::kept_findings::carry_forward(generation_before, now);
    if let Some(masts) = &masts {
        crate::gui::editor::baseline::on_solved(&Arc::new(state.design.clone()), masts, now);
    }
    super::viewport::push_trace_staleness(ui, render_ctx, state);
    push_stale_generation_badges(ui, state);
    sync_tier_form_with_design(ui, state);
    push_history_state(ui, state);
    crate::gui::editor::design_moved::note(ui, state);
    crate::gui::editor::guide::check_progress(ui, state);
}

/// Writes the unsaved mark and the Undo and Redo state of `state` into the window: the Edit
/// menu and the hover hints read them.
fn push_history_state(ui: &crate::MainWindow, state: &EditorState) {
    let editor = ui.global::<EditorModel>();
    editor.set_is_dirty(state.is_dirty());
    editor.set_can_undo(state.history().can_undo());
    editor.set_can_redo(state.history().can_redo());
    let labels = ui.global::<UndoRedoLabels>();
    labels.set_undo_label(state.undo_hint().into());
    labels.set_redo_label(state.redo_hint().into());
}

/// The stale flags of the analysis results, part of [`push_stale_content`]. They are recomputed
/// on every edit, so the "Stale" badge appears as soon as a result is outdated.
fn push_stale_generation_badges(ui: &crate::MainWindow, state: &EditorState) {
    push_deep_solve_badge(ui, state);
    crate::gui::editor::optimize_panel::push_result_state(ui, state);
    stale::refresh_badges(ui, &state.current_design_id());
}

/// Whether the end of the last Deep Solve, told for `end`, belongs to the design `now`: no
/// run goes, one has ended, and the design has not changed since.
#[must_use]
pub(super) fn end_is_current(
    running: bool,
    end: Option<&ResultBasis>,
    now: &HistoryDesignId,
) -> bool {
    !running && end.is_some_and(|basis| basis.describes(now))
}

/// The "Stale" badge of the Deep Solve result, and whether the end of the last run is current.
/// The badge is off while a run goes, because no result is on screen then. Rows without a
/// basis are out of date.
pub(in crate::gui::editor) fn push_deep_solve_badge(ui: &crate::MainWindow, state: &EditorState) {
    let model = ui.global::<EditorModel>();
    let now = state.current_design_id();
    let basis = state.deep_solve_result_basis.as_ref();
    let rows = model.get_deep_solve_tier_rows().row_count();
    model.set_deep_solve_stale(
        !model.get_deep_solve_running()
            && (rows > 0 && !basis.is_some_and(|basis| basis.describes(&now))
                || pleochroma_editor::basis_is_stale(basis, &now)),
    );
    model.set_deep_solve_end_is_current(end_is_current(
        model.get_deep_solve_running(),
        state.deep_solve_end.as_ref(),
        &now,
    ));
}

/// Pushes the two counts the status strip reads, "N manufacturability warnings (M facets)":
/// every finding of the pass, and how many problem facets (vanishing or very small, counted as
/// facets) they cover. A pass without a solve has no problem facets, which leaves the facet part
/// out.
pub(in crate::gui::editor) fn push_warning_counts(
    ui: &crate::MainWindow,
    counts: pleochroma_editor::view_model::rows::WarningCounts,
) {
    let model = ui.global::<EditorModel>();
    model.set_manufacturability_warning_count(i32::try_from(counts.findings).unwrap_or(i32::MAX));
    model.set_manufacturability_facet_count(
        i32::try_from(counts.problem_facets).unwrap_or(i32::MAX),
    );
}

/// The manufacturability warnings part of [`push_stale_content`]. The mesh-based checks need a
/// solve, so only the mast-free checks (gear quantization, cut order) are shown here, tagged
/// "(pre-solve)".
fn push_stale_warnings(ui: &crate::MainWindow, state: &EditorState) {
    let (tagged_warnings, counts) = manufacturability_warnings_counted(&state.design, None);
    push_warning_counts(ui, counts);
    let warning_tiers: Vec<i32> = tagged_warnings
        .iter()
        .map(|(index, _)| pleochroma_editor::view_model::rows::log_row_index(*index))
        .collect();
    let warnings: Vec<SharedString> = tagged_warnings
        .into_iter()
        .map(|(_, text)| SharedString::from(text))
        .collect();
    super::state::push_rows(
        &ui.global::<EditorModel>().get_manufacturability_warnings(),
        warnings,
        |model| {
            ui.global::<EditorModel>()
                .set_manufacturability_warnings(model);
        },
    );
    super::state::push_rows(
        &ui.global::<EditorModel>()
            .get_manufacturability_warning_tiers(),
        warning_tiers,
        |model| {
            ui.global::<EditorModel>()
                .set_manufacturability_warning_tiers(model);
        },
    );
}

/// The preform and yield part of [`push_stale_content`]. The preform scratch fields reseed only
/// when the design's preform changed (`ScratchGroup::Preform`). The mm readouts and the yield figures
/// need a solve, so they are cleared on every stale push.
fn push_stale_preform_and_yield(ui: &crate::MainWindow, state: &EditorState, delta: ScratchGroups) {
    super::preform_push::sync_preform_edit_epoch(ui, state);
    if delta.changed(ScratchGroup::Preform) {
        super::preform_push::push_preform_shape(ui, &state.design.preform);
    }
    ui.global::<EditorModel>()
        .set_preform_half_width_mm_text("".into());
    ui.global::<EditorModel>()
        .set_preform_depth_mm_text("".into());
    super::preform_push::push_preform_y_offset(ui, state.design.preform_y_offset, None);

    // The design's own yield values are pushed again. The read-only figures are cleared,
    // since they need a solve.
    push_design_yield_texts(ui, state);
    ui.global::<EditorModel>()
        .set_volumetric_yield_text("".into());
    ui.global::<EditorModel>().set_carat_weight_text("".into());
    ui.global::<EditorModel>()
        .set_specific_gravity_used_text("".into());
    ui.global::<EditorModel>()
        .set_preform_fit_warning("".into());
}

/// Clears the proportions, cutting instructions and facet count, which need a solve. They come
/// back with the next solve.
fn push_stale_proportions_reset(ui: &crate::MainWindow) {
    ui.global::<EditorModel>()
        .set_proportions_table_pct("-".into());
    ui.global::<EditorModel>()
        .set_proportions_crown_height("-".into());
    ui.global::<EditorModel>()
        .set_proportions_pavilion_depth("-".into());
    ui.global::<EditorModel>()
        .set_proportions_total_depth("-".into());
    ui.global::<EditorModel>()
        .set_proportions_length_to_width("-".into());
    ui.global::<EditorModel>()
        .set_girdle_thickness_text("-".into());
    ui.global::<EditorModel>()
        .set_crown_to_width_text("-".into());
    ui.global::<EditorModel>()
        .set_pavilion_to_width_text("-".into());
    ui.global::<EditorModel>()
        .set_girdle_to_width_text("-".into());
    ui.global::<EditorModel>()
        .set_cutting_rows(ModelRc::new(VecModel::from(Vec::<AngleItem>::new())));
    // Facet count is 0 until a solve reports it.
    ui.global::<EditorModel>().set_facet_count(0);
    // The proportion verdict chips show "nothing to judge yet" until the next solve. This is a
    // direct push, since no design or effective refractive index is at hand here.
    ui.global::<EditorModel>()
        .set_proportion_verdict_table_level(-1);
    ui.global::<EditorModel>()
        .set_proportion_verdict_table_reason("".into());
    ui.global::<EditorModel>()
        .set_proportion_verdict_crown_angle_level(-1);
    ui.global::<EditorModel>()
        .set_proportion_verdict_crown_angle_reason("".into());
    ui.global::<EditorModel>()
        .set_proportion_verdict_pavilion_angle_level(-1);
    ui.global::<EditorModel>()
        .set_proportion_verdict_pavilion_angle_reason("".into());
    ui.global::<EditorModel>()
        .set_proportion_verdict_total_depth_level(-1);
    ui.global::<EditorModel>()
        .set_proportion_verdict_total_depth_reason("".into());
    ui.global::<EditorModel>()
        .set_proportion_verdict_girdle_level(-1);
    ui.global::<EditorModel>()
        .set_proportion_verdict_girdle_reason("".into());
}

/// The last solve's tier-tagged readings and the rows they no longer describe: `dirty` plus
/// every row an earlier edit named since that solve
/// ([`crate::gui::solid_preview::preview_state::LastSolved`]'s `dirty_since`). With no cached solve, or one recorded without the design it was solved
/// for, `None` and `dirty` alone.
fn stale_masts_and_dirty(dirty: &BTreeSet<usize>) -> (Option<LastSolve>, BTreeSet<usize>) {
    let Some(cache) = auto_solve::solid_last_solved() else {
        return (None, dirty.clone());
    };
    let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
    guard.as_mut().map_or_else(
        || (None, dirty.clone()),
        |held| {
            let all_dirty = held.accumulate_dirty(dirty);
            let last = held
                .design
                .as_deref()
                .and_then(|design| LastSolve::new(design, held.masts.clone()));
            (last, all_dirty)
        },
    )
}

/// The no-solve content push, without the auto-solve hook. See [`refresh_editor_panel_stale`].
/// Each part pushes its own group of `EditorModel` properties.
pub(super) fn push_stale_content(
    ui: &crate::MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    dirty: &BTreeSet<usize>,
) {
    push_unsolved_content(ui, render_ctx, state, dirty);
    push_not_solved(ui);
}

/// The strip's "Not solved".
pub(in crate::gui::editor) fn push_not_solved(ui: &crate::MainWindow) {
    ui.global::<EditorModel>().set_status_text(
        "Not solved -- click Solve to compute masts and validate this design.".into(),
    );
    ui.global::<EditorModel>().set_status_is_problem(true);
    ui.global::<EditorModel>().set_solve_state(SolverState::Stale);
}

/// Everything of [`push_stale_content`] but the strip: the panel of a design whose rows show no
/// solve of it.
fn push_unsolved_content(
    ui: &crate::MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    dirty: &BTreeSet<usize>,
) {
    auto_solve::forget_panel();
    super::viewport::push_trace_staleness(ui, render_ctx, state);
    push_stale_generation_badges(ui, state);

    let delta = state.record_scratch_push();
    let n_d = super::inspector::refresh_design_settings(ui, render_ctx, state, delta);
    // The last solve from before this edit still describes the rows `dirty` does not name. It
    // is read from the shared handle, and its generation is not checked: `dirty` already says
    // which rows changed.
    let (last_solved, dirty) = stale_masts_and_dirty(dirty);
    let tiers = tier_items_stale_with_last_solved(&state.design, n_d, last_solved.as_ref(), &dirty);
    push_tier_list_and_undo_redo(ui, state, tiers);
    // After the tier rows: the form re-seeds from `EditorModel.tiers`.
    sync_tier_form_with_design(ui, state);

    push_stale_warnings(ui, state);
    push_stale_preform_and_yield(ui, state, delta);
    push_stale_proportions_reset(ui);
    // The overall verdict on screen no longer describes this design: dim it and hold its
    // Fix buttons until the next solve brings a new one (`gui::editor::verdict`).
    crate::gui::editor::verdict::mark_stale(ui);

    // The design label is cheap and never solve-dependent -- always kept current.
    ui.global::<EditorModel>()
        .set_design_label(design_label(state).into());

    refresh_deep_solve_availability(ui, state);
    refresh_optimize_availability(ui, state, None);
}

#[cfg(test)]
mod tests;
