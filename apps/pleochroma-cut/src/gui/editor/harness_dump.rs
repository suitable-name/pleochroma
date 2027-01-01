//! The editor's seams for the UI harness: read-only views of its state and the few things only
//! a test may drive. Built with the `ui-harness` feature alone; not part of the app.

use pleochroma_editor::sweep::RowMetrics;

/// What a preview's status reads, for the harness.
pub use super::stone_preview::PreviewStatus;

/// Who holds the stone of `ui` with a preview, and its status; `None` without one.
#[must_use]
pub fn harness_stone_status(ui: &crate::MainWindow) -> Option<(String, PreviewStatus)> {
    super::stone_preview::harness_stone_status(ui)
}

/// The plane counts of the solid frame on screen and of the traced stone, or `None` before
/// the first frame.
#[must_use]
pub fn harness_plane_counts() -> Option<(usize, usize)> {
    super::stone_preview::harness_plane_counts()
}

/// A clone of the live Compare window, or `None`.
pub use super::compare::harness_window as harness_compare_window;
/// Why the live comparison is not of its present view yet.
pub use super::compare::harness_unsettled as harness_compare_unsettled;
pub use super::compare::{CompareSurface, SettledCompareView, harness_settled_view};

/// Hands the open Angle Sweep dialog a finished One Tier sweep.
#[must_use]
pub fn harness_publish_sweep(outcome: pleochroma_editor::sweep::SweepOutcome) -> bool {
    super::sweep::publish_sweep(outcome)
}

/// Hands the open Angle Sweep dialog a finished Two Tiers sweep.
#[must_use]
pub fn harness_publish_sweep_2d(outcome: pleochroma_editor::sweep::Sweep2dOutcome) -> bool {
    super::sweep::publish_sweep_2d(outcome)
}

/// The parts each Paths detail fill asked for, by name.
#[must_use]
pub fn harness_detail_asks() -> Vec<Vec<&'static str>> {
    super::explore::harness_detail_asks()
}

/// Fills the shown Paths result up to `count` paths by repeating its first one.
#[must_use]
pub fn harness_repeat_paths(ui: &crate::MainWindow, count: usize) -> bool {
    super::explore::harness_repeat_paths(ui, count)
}

/// Shows a staged Paths result of `paths` paths, with a second "Explore Further" level when
/// `further`; no run. `false` when the open design cannot carry one.
#[must_use]
pub fn harness_show_paths_result(ui: &crate::MainWindow, paths: u32, further: bool) -> bool {
    super::explore::harness_show_paths_result(ui, paths, further)
}

/// A clone of the live Paths window, or `None`.
#[must_use]
pub fn harness_paths_window() -> Option<crate::PathsWindow> {
    super::explore::harness_window()
}

/// Puts `cells` into the Baseline strip and builds the figures card from them, the way the
/// strip's own push does.
pub fn harness_show_baseline_cells(
    ui: &crate::MainWindow,
    cells: &[pleochroma_editor::baseline_view::CellView],
) {
    super::baseline::show_harness_cells(ui, cells);
}

/// Whether no Baseline figures are being worked out.
#[must_use]
pub fn harness_baseline_at_rest() -> bool {
    super::baseline::at_rest()
}

/// Whether the Baseline strip received the solve of this generation.
#[must_use]
pub fn harness_baseline_has_masts(generation: u64) -> bool {
    super::baseline::solved_masts(generation).is_some()
}

/// The comparison key and recorded score of the live design for this generation.
#[must_use]
pub fn harness_baseline_design_score(generation: u64) -> Option<(String, Option<RowMetrics>)> {
    super::baseline::design_figures(generation)
}

/// The held Baseline's comparison key and score under the current optics.
#[must_use]
pub fn harness_baseline_reference_score() -> Option<(String, Option<RowMetrics>)> {
    super::baseline::baseline_figures()
}

/// Shows Design Paths through the same transition as the Optimize tab's segment.
pub fn harness_show_paths_view(ui: &crate::MainWindow) {
    super::explore::show_paths_view(ui);
}

/// Builds the Paths gallery's rows from the cards in the model.
pub fn harness_rebuild_paths_grid(model: &crate::PathsModel<'_>) {
    super::explore::harness_rebuild_paths_grid(model);
}

/// Reads the committed preform, model-space Y-offset and undo position.
#[must_use]
pub fn harness_preform_state() -> Option<(pleochroma_cut_core::PreformSpec, f64, usize)> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    Some((
        state.design.preform.clone(),
        state.design.preform_y_offset,
        state.history().len_undo(),
    ))
}

/// Whether the design in the shared last-solved cache is the very one the editor keeps for
/// that generation.
#[must_use]
pub fn harness_solved_design_is_shared() -> bool {
    let Some(cache) = super::auto_solve::solid_last_solved() else {
        return false;
    };
    let held = cache.lock().ok().and_then(|held| {
        held.as_ref()
            .and_then(|solved| Some((solved.generation, solved.design.clone()?)))
    });
    held.is_some_and(|(generation, cached)| {
        super::auto_solve::design_of_generation(generation)
            .is_some_and(|kept| std::sync::Arc::ptr_eq(&cached, &kept))
    })
}

/// Empties the picture's last-solve cache, so that whoever reads it next asks for a solve.
pub fn harness_forget_picture_solve() {
    if let Some(cache) = super::auto_solve::solid_last_solved() {
        *cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

/// Forgets that this session has already decided about the anchor explainer card.
pub fn harness_forget_anchor_card() {
    super::state::forget_anchor_card();
}

/// The editor design's current generation, read-only.
#[must_use]
pub fn harness_design_generation() -> Option<u64> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    Some(state.session.current_generation())
}

/// The generation of the masts in the shared last-solved cache.
#[must_use]
pub fn harness_solved_masts_generation() -> Option<u64> {
    let cache = super::auto_solve::solid_last_solved()?;
    let held = cache.lock().ok()?;
    held.as_ref().map(|solved| solved.generation)
}

/// The editor's design revision `(design epoch, session generation)`.
///
/// Read-only. The epoch (`EditorState::design_epoch`) changes when a different design
/// replaces the open one, the generation on every edit of it. `None` without a live design.
#[must_use]
pub fn harness_design_revision() -> Option<(u64, u64)> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    Some((
        state
            .design_epoch
            .load(std::sync::atomic::Ordering::Relaxed),
        state.session.current_generation(),
    ))
}

/// One flat tier of the editor's live design as stored (the signed angle and the raw index
/// positions).
#[derive(Clone, Debug, PartialEq)]
pub struct HarnessDesignTier {
    /// The stored signed angle in degrees (negative zero for a culet, positive zero for a
    /// table).
    pub angle_deg: f64,
    /// The stored index positions, not computed from the row's display text.
    pub indices: Vec<f64>,
}

/// The live design's gear tooth count and flat tiers, in stored order. `None` without a live
/// design.
#[must_use]
pub fn harness_design_tiers() -> Option<(u32, Vec<HarnessDesignTier>)> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    let tiers = state
        .design
        .tiers
        .iter()
        .map(|tier| HarnessDesignTier {
            angle_deg: tier.angle_deg,
            indices: tier.indices.clone(),
        })
        .collect();
    Some((state.design.meta.gear_teeth_abs(), tiers))
}

/// The exact authored geometry certified by the Optimize search for this ranked result row.
/// Reads the snapshot stored by the search itself from the ranked list, without choosing or
/// applying an outcome.
#[must_use]
pub fn harness_optimize_candidate_identity(index: usize) -> Option<String> {
    super::optimize_panel::with_panel(|panel| {
        let candidate = panel.run.as_ref()?.result.candidates.get(index)?;
        Some(candidate.provenance.as_ref()?.candidate.clone())
    })
}

/// The editor design's girdle width and material name, read-only. `None` without a live
/// design.
#[must_use]
pub fn harness_stone_state() -> Option<(Option<f64>, Option<String>)> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    Some((
        state.design.girdle_diameter_mm,
        state.design.material.name.clone(),
    ))
}

/// The design the editor builds for library record `full`, as a click on Load Selected does it
/// (`loading::design_from_full_record`), for the harness's recordings.
///
/// # Errors
///
/// The record has no readable cutting instructions (the message the editor shows).
pub fn harness_design_from_record(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Result<pleochroma_cut_core::Design, String> {
    super::loading::design_from_full_record(full).map(|loaded| loaded.design)
}

/// The printed proportions of library record `full`, as a click on its library row reads them.
#[must_use]
pub fn harness_printed_proportions(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Option<pleochroma::geometry::stone_metrics::ExternalProportions> {
    super::loading::external_proportions_from_full_record(full)
}

/// The lesson with the id `id` as the app runs it, a generated one included
/// (`guide::harness_guide`), for the harness's recordings.
#[must_use]
pub fn harness_running_guide(id: &str) -> Option<pleochroma_editor::guide::Guide> {
    super::guide::harness_guide(id)
}

/// A copy of the editor's live design.
#[must_use]
pub fn harness_design() -> Option<pleochroma_cut_core::Design> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    Some(state.design.clone())
}

/// The library row bound to the open design, once the open's lookup has landed.
#[must_use]
pub fn harness_source_entry_id() -> Option<i64> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    state.source_entry_id
}

/// The live design with every field, as text: two reads differ when anything in it changed,
/// not only the tiers. `None` without a live design.
#[must_use]
pub fn harness_design_dump() -> Option<String> {
    let editor = super::auto_solve::editor_state()?;
    let state = editor.try_borrow().ok()?;
    Some(format!("{:#?}", state.design))
}

/// Whether no preview is shown on the stone of `ui`.
#[must_use]
pub fn harness_stone_preview_is_off(ui: &crate::MainWindow) -> bool {
    super::stone_preview::current(ui).is_none()
}

/// Adds `guide` to the running app's catalogue (`guide::register_generated_guide`), so the
/// harness can start a lesson with a recipe of its own.
///
/// # Errors
///
/// The catalogue refused the guide as unfit to run.
pub fn harness_register_guide(guide: pleochroma_editor::guide::Guide) -> Result<(), String> {
    super::guide::register_generated_guide(guide)
}

/// Submits a write-time solve that panics on the worker and reports what the waiting caller was
/// told. `false` when the editor has no live design.
pub fn harness_submit_panicking_solve(
    ui: &crate::MainWindow,
    done: impl FnOnce(String) + 'static,
) -> bool {
    super::native_io::harness_submit_panicking_solve(ui, done)
}
