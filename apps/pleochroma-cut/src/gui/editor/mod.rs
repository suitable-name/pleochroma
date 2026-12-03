//! Wires `pleochroma-cut-core`'s editor core into the Design place -- tier list,
//! preform controls, undo/redo, live-solid validation status, loading the currently
//! selected catalogue design (or starting fresh), feeding the edited geometry into the
//! Design viewport, and exporting the edited schedule as `.asc`.
//!
//! # `History` is the only thing that mutates `Design`
//!
//! `pleochroma_cut_core::History::undo`/`redo` replay a recorded inverse against the
//! `Design` and return `Err(EditError)` -- leaving the undo/redo entry in place -- when
//! it no longer applies. That can only mean something else mutated `Design` behind
//! `History`'s back, and silently swallowing it would hide real corruption, so the
//! callers in [`callbacks`] surface the error (a toast) instead of unwrapping it. For
//! the same reason nothing in this group may call `Design::apply_edit` directly: every
//! edit of `design` goes through [`state::EditorState`]'s entry points (`apply`,
//! `apply_coalescing`, `undo`, `redo`, `nudge_angles`, `set_tier_angle`,
//! `pin_tier_mast`, `rotate_tier_indices`, and `apply_optimize_outcome` through
//! `Deref`), which all route through `History`.
//!
//! # Feeding the viewport
//!
//! There is no separate 3D scene for the editor -- it shares the exact
//! `RenderContext::active_planes` the Design viewport draws for a library design.
//! [`state::design_to_gpu_planes`] converts `Design::planes()`'s `(normal, offset)`
//! half-spaces (the `n . x <= m` convention) into `GpuFacetPlane`s (`n . x + d = 0`)
//! via the sign flip `GpuFacetPlane::to_halfspace_f64` documents (`m = -d`, so
//! `d = -m`) -- this group only ever goes in that one direction, never the reverse.
//!
//! [`view::refresh_editor_panel`] runs once at startup so the panel isn't blank, but
//! `refresh_viewport` does not, so wiring this group up cannot stomp whatever the
//! currently selected catalogue design already put in the shared viewport.
//! [`view::refresh_all`] (panel + viewport together) is what `New`/`Load Selected`/the
//! explicit "Solve" action call -- see "Solve on explicit action" below for why every
//! other edit callback calls [`view::refresh_editor_panel_stale`] instead.
//!
//! # Solve on explicit action, not on every edit
//!
//! Solving after every edit would freeze the UI: a 103-tier, 210-plane design takes about
//! 5.9 s, because `meet_solver`'s refinement sweep is cubic in plane count.
//!
//! So this group solves only on the explicit "Solve" button
//! ([`callbacks::setup_solve_callback`]) -- OR, for a design cheap enough to measure
//! as such, automatically after a debounce (see "Never block the UI thread with a
//! solve" below for both). Every other edit callback calls
//! [`view::refresh_editor_panel_stale`]: it updates everything that does not require a
//! solve and marks the mast/strategy columns and validation banner visibly stale
//! ("Not solved -- click Solve...", or, once auto-solve is scheduled, "Solving...")
//! rather than re-solving inline or silently showing a previous solve's masts as if
//! they still applied. `New`/`Load Selected` still solve immediately for a small
//! design (see below), since loading is the one point where showing the real solved
//! state right away is worth a possible wait.
//!
//! A subgraph-only resolve does not change this: `meet_solver`'s refinement sweep
//! rebuilds its candidate-vertex arrangement from every tier's plane, pinned or not, so
//! it costs about the same as a full solve on a design with meet-derived tiers left.
//!
//! # Never block the UI thread with a solve
//!
//! Every one of this group's `Design::solve` call sites (directly, or via
//! [`state::tier_items`], [`state::status_text_and_is_problem`],
//! [`state::yield_report_texts`] and [`state::design_to_gpu_planes`], which each solve
//! internally) must run OFF the UI thread, following `deep_solve.rs`'s `thread::spawn` +
//! `Weak::upgrade_in_event_loop` convention. [`auto_solve`]'s module doc describes the
//! epoch/sequence check a finished background solve must pass before it touches the
//! display. A solve on the UI thread is a defect (a solve takes from a fraction of a
//! millisecond to several seconds), except for the one sanctioned case below.
//!
//! The one exception: [`view::refresh_all`] (New/Load Selected/Adopt/the explicit "Solve"
//! action) still solves synchronously for a design that
//! `pleochroma_editor::solve_policy::should_solve_synchronously_for` admits (few planes,
//! few meet-derived tiers, no tier targets, and a fast last solve), because that is quick
//! in practice and "New" promises an immediately solved design. Above that cost,
//! [`view::refresh_all`] pushes the stale content [`view::refresh_editor_panel_stale`]
//! pushes after any other edit, then dispatches a background solve (see its own doc).
//!
//! [`view::refresh_editor_panel_stale`], which every other edit callback calls, ends with
//! [`auto_solve::on_edit`]: when this design's last measured solve is under the persisted
//! budget (`editor_auto_solve_budget_ms`; `0` disables), a debounced background solve is
//! scheduled, so small and medium designs refresh without pressing Solve. Above the
//! budget only the stale marker shows, with a banner note saying auto-solve is off for
//! this design.
//!
//! # Module split
//!
//! Split into [`state`] (`EditorState` + pure tier/status view-model helpers),
//! [`loading`] (resolving a `Design` from a catalogue record, parsing edit forms),
//! [`view`] (pushing state into `EditorView`/the viewport, Deep Solve/Optimize
//! formatting), [`callbacks`] (Slint callback wiring), [`native_io`] (`.asc`
//! export, native save/open), [`setup`] (the startup-restore offer, the solve-cancel and
//! tier-cutoff wirings) and [`auto_solve`] (background/auto-solve machinery --
//! see "Never block the UI thread with a solve" above), with
//! [`setup_editor_callbacks`] as this group's main public entry point.
//!
//! [`apply_matching_preview_frame`] is the one other public item: a narrow bridge
//! `gui::solid_sink::SlintSolidSink::apply` (a solid-preview WORKER-thread callback, hopped
//! onto the UI thread via `slint::Weak::upgrade_in_event_loop`, `Send`-bound) calls
//! to reach this group's UI-thread-confined `auto_solve::Runtime` -- it cannot
//! reach `EditorState`'s `Rc<RefCell<..>>` at all (see that `impl`'s own doc
//! comment). See [`auto_solve::take_matching_design`] for the full mechanism this
//! exists for.

mod activity;
mod auto_solve;
// The Baseline: the design every later change is read against, its figures and the deltas strip
// under the Inspector's tabs -- see that module's own doc comment.
mod baseline;
// The design settings body-colour combo with its trailing "Custom" entry for a colour that
// matches no preset -- see that module's own doc comment.
mod body_color_combo;
mod callbacks;
// The live "Center" card: the figures of the center region -- see that module's own doc comment.
mod center_figures;
// The visual before/after compare window (Retarget, Optimize, Snapshot) -- see
// that module's own doc comment.
mod compare;
#[cfg(feature = "ui-harness")]
pub use compare::harness_window as harness_compare_window;
/// The design the editor builds for library record `full`, as a click on Load Selected does it
/// (`loading::design_from_full_record`), for the UI harness's recordings; not part of the app.
///
/// # Errors
///
/// The record has no readable cutting instructions (the message the editor shows).
#[cfg(feature = "ui-harness")]
pub fn harness_design_from_record(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Result<pleochroma_cut_core::Design, String> {
    loading::design_from_full_record(full).map(|loaded| loaded.design)
}
/// The lesson with the id `id` as the app runs it, a generated one included
/// (`guide::harness_guide`), for the UI harness's recordings; not part of the app.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_running_guide(id: &str) -> Option<pleochroma_editor::guide::Guide> {
    guide::harness_guide(id)
}
mod cut_sheet;
// Cutting mode: the cutting instructions one step per page, with done marks kept in the
// library -- see that module's own doc comment.
mod cutting_mode;
mod deep_solve;
// The design settings panel's "Some advanced settings are in use" question for the Simple
// interface -- see that module's own doc comment.
mod design_settings_model;
// The finished stone for the exports, which must not follow the Cut slider -- see that
// module's own doc comment.
mod finished_stone;
// Design Paths: the run, the cards and the pop-out window -- see that module's own doc comment.
mod explore;
// The coalesce-at-the-source UI intent queue: `setup_tier_cutoff_callback`
// (below) and `callbacks::tier_actions::setup_nudge_angle_callback`/
// `callbacks::retarget_actions::setup_retarget_proposal_changed_callback` each
// build their own instance -- see that module's own doc comment.
pub(in crate::gui::editor) mod edit_intent;
// The worked-example walkthrough: step content, automatic advance, and the
// completion checks every refresh ends in -- see this module's own doc comment.
mod guide;
// The Inspector's History tab: the undo history as a list with a picture per step, and the
// jump to a step -- see that module's own doc comment.
mod history_panel;
// Byte-identity pins for everything shared with `crates/pleochroma-editor` -- see
// that module's own doc comment.
#[cfg(test)]
mod identity_pins;
// A design landing in the editor (New, Open, Load Selected): showing the Design place for it --
// see that module's own doc comment.
mod landing;
// Findings that reach the tier table after their solid-preview frame (the plan worker runs
// the costly concave-tool check once its frame is out) -- see that module's own doc comment.
mod late_findings;
mod loading;
pub(in crate::gui) mod material_lookup;
// Mouse-driven angle/depth/index drag handles on the Solid viewport's selected facet --
// see that module's own doc comment.
mod manipulate;
#[cfg(feature = "ui-harness")]
pub use manipulate::handles_hidden_reason;
// `pub(in crate::gui)`, not private: `gui::library::local::import` reuses
// `native_io::ask_write_confirm`'s in-window confirm dialog/continuation for its
// own "replace existing design(s)?" prompt -- see that function's own doc
// comment.
pub(in crate::gui) mod native_io;
// The Inspector's Optimize tab: preset, what may change, angle ranges, ranked candidates.
mod optimize_panel;
mod optimize_solve;
// "Edit as Text": the cutting instructions as editable `.asc` text with a live check, an
// undoable Apply and a line comparison -- see that module's own doc comment.
mod raw_text;
// "Retarget for material" lives in `pleochroma-editor`; re-exported here.
pub use pleochroma_editor::retarget;
// Tier relations (a tier's angle follows other tiers, `P2 = P1 - 2`): what a Tier form
// save becomes, the refusal wording and the follower refresh -- see that module's own doc
// comment.
mod relation_ui;
// The editor's half of the picture toolbar's "Color" control -- see that module's
// own doc comment.
mod render_color;
pub(in crate::gui) mod ri_chart;
pub(in crate::gui) mod ri_range;
mod setup;
mod stone_pattern;
// The shortcut table shared by the in-app overlay and the generated section of
// appendix B -- see this module's own doc comment.
mod shortcuts;
mod solve_service;
// The shared generation-stamp registry for analysis results with no `EditorState`
// field of their own to track staleness on -- see this module's own doc comment.
mod stale;
mod stall_guard;
mod state;
// Edit > Angle Sweep...: one tier's angle over a range as a table, a chart and CSV -- see
// that module's own doc comment.
mod sweep;
// The New Design template gallery's Rust-side glue -- see this module's own doc
// comment.
mod templates;
// The tier table's and the Tier form's number-reading callbacks (`TierTableModel`: the
// multi-select Offset box, "+ Add" and Rotate) -- see that module's own doc comment.
mod tier_table_model;
// The History tab's Trials view: designs kept this session with their figures, to compare or
// restore -- see that module's own doc comment.
mod trials;
// The Optimize tab's Tune view: tiers tuned by hand, one at a time, each with a mini
// sweep -- see that module's own doc comment.
mod tune_panel;
// The History tab's Variants view: named copies of the design kept in the library by the
// design's UUID, with open and compare -- see that module's own doc comment.
mod variants;
// The overall Good / Check / Problem verdict in the status strip: the worker that works it
// out after each solve, and the one-click fixes -- see that module's own doc comment.
mod verdict;
mod view;

// Called wherever the main window hides, so the compare window never outlives it.
pub(in crate::gui) use compare::close_compare_window;
// Saved color variants take their `user.<uuid>` keys from the design id generator.
pub(in crate::gui) use state::fresh_design_uuid;
// The Gem Data card of the Stone tab, which the library view fills for its own material.
pub(in crate::gui) use view::push_gem_card;

/// Releases the handles (database, editor state, compare window) the editor's thread-locals
/// hold for a previous main window. See `gui::window_release`.
pub(in crate::gui) fn release_window_state() {
    variants::release_window_state();
    cutting_mode::release_window_state();
    compare::release_window_state();
    callbacks::planned_stone::release_window_state();
    callbacks::release_snapshot();
    baseline::release_window_state();
    trials::release_window_state();
    tune_panel::release_window_state();
    native_io::release_window_state();
    ri_range::release_window_state();
    explore::release_window_state();
}

/// Opens the Paths view of the Optimize tab, for the command palette's "Explore Paths".
///
/// The folder `explore` is private to the editor, so the palette reaches it through this.
pub(in crate::gui) fn open_paths(ui: &MainWindow) {
    explore::open_paths_from_checks(ui);
}

/// Names the editor holders that are still set. See `gui::window_release::live_holders`.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn note_holders(out: &mut Vec<&'static str>) {
    variants::note_holders(out);
    trials::note_holders(out);
    cutting_mode::note_holders(out);
    native_io::note_holders(out);
    if ri_range::holds_database() {
        out.push("editor::ri_range DB (vault)");
    }
    if compare::window_is_kept() {
        out.push("editor::compare COMPARE (pop-out window, live session)");
    }
}
// The library's questions to the editor: whether it holds a row (`editor_holds_row`) and the open
// of a clicked row (`open_selection_if_safe`). `planned_stone` is the stone the Rough Planner
// hands to the editor: the design is loaded through Load Selected and the planned piece, width and
// colour are applied to it -- see that module's own doc comment.
pub(in crate::gui) use callbacks::{editor_holds_row, open_selection_if_safe, planned_stone};
// The high-resolution export, the tilt video, the tilt curves and the tilt hover preview ask
// for it before they capture the scene; none of them solves on the UI thread.
pub(in crate::gui) use finished_stone::{
    Finished, FinishedStoneJob, Withheld, finished_stone_job, finished_stone_then,
    push_viewport_owner,
};
// The manufacturability findings the plan worker delivers after its frame -- see that
// module's own doc comment.
pub(in crate::gui) use late_findings::{LatePush, apply_late_findings};

use crate::{
    MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::solid_preview::preview_state::{SolidLastSolved, SolidPickState, SolidPreviewState},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_vault::db::sqlite::Database;
use setup::{setup_solve_cancel_callback, setup_startup_restore, setup_tier_cutoff_callback};
use slint::ComponentHandle;
use state::EditorState;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Hands the picture back to the editor's design when a library design or a job view holds it.
/// `MainWindow.edit_view_entered` fires from "Back to <name>" and from `commands::show_edit_view`
/// -- see [`view::reclaim_viewport_for_editor`].
fn setup_edit_view_entered_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let ui_weak = ui.as_weak();
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    ui.on_edit_view_entered(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        view::reclaim_viewport_for_editor(
            &ui,
            &render_ctx,
            &preview_state,
            &solid_last_solved,
            &state.borrow(),
        );
    });
}

/// Inline tier-list editing/angle-nudge/duplicate/multi-select -- see
/// `callbacks::tier_actions`'s own doc comments on each.
fn setup_inline_tier_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    callbacks::setup_inline_set_angle_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_nudge_angle_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_duplicate_tier_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_explore_command_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_toggle_multi_select_callback(ui, state);
}

/// Wires up every editor callback (Tier form, Deep Solve/Optimize, Retarget, undo/
/// redo, native I/O, and the rest of [`callbacks`]) against `ui` and a freshly
/// constructed [`EditorState`], and starts [`auto_solve::init`]/the
/// [`activity::ActivityRegistry`] before any of them can fire. This group's main
/// public entry point -- see this module's own doc comment ("Module split").
pub fn setup_editor_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    // The Solid viewport's shared pick-buffer/hover-text/facet-tier state -- read
    // by its hover/click callbacks instead of rebuilding a `FacetMap` per mouse
    // event. Written by `gui::solid_sink::SlintSolidSink::apply` as each frame lands -- see
    // `callbacks::setup_solid_facet_hover_callback` and [`SolidPickState`]'s own
    // doc comment.
    solid_pick_state: &SolidPickState,
) {
    // Constructed once, before any callback (and therefore any possible
    // background-solve/Deep Solve/Optimize dispatch) is wired up -- see
    // `activity::ActivityRegistry`'s own doc comment.
    let activity = activity::ActivityRegistry::new(ui);
    // A second main window in the same thread (the UI harness builds one per scenario) must not
    // inherit the first one's save listeners or design location.
    native_io::reset_for_new_window();
    // Before any callback (and therefore any possible background-solve dispatch) is
    // wired up -- see `auto_solve::init`'s own doc comment for why this module needs
    // these handles up front rather than reading them off `EditorState`.
    auto_solve::init(preview_state, solid_last_solved, &activity);
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    // So a Library selection can note which design generation it took the viewport from (see
    // `RenderContext::library_took_over_since`).
    RenderContext::lock(render_ctx).editor_generation =
        Some(Arc::clone(&state.borrow().generation));
    view::refresh_editor_panel(ui, render_ctx, &state.borrow());
    setup_startup_restore(ui, &state, render_ctx, preview_state, solid_last_solved);

    callbacks::setup_new_design_create_callback(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_load_selected_callback(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
        db,
        source,
    );
    callbacks::setup_solve_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    setup_edit_view_entered_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_undo_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_redo_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    history_panel::setup_history_panel(ui, &state, render_ctx, preview_state, solid_last_solved);
    variants::setup_variants(ui, &state, render_ctx, preview_state, solid_last_solved, db);
    callbacks::setup_apply_preform_callback(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_apply_yield_inputs_callback(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_save_tier_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_remove_tier_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_toggle_detach_callback(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    setup_inline_tier_callbacks(ui, &state, render_ctx, preview_state, solid_last_solved);
    native_io::setup_export_asc_callback(ui, &state, render_ctx);
    native_io::setup_export_cutting_sheet_callback(ui, &state, render_ctx, db);
    native_io::setup_export_diagram_callback(ui, &state);
    native_io::setup_save_native_callback(ui, &state, db, source, render_ctx);
    native_io::setup_open_native_callback(
        ui,
        &state,
        db,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_adopt_meet_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_deep_solve_callback(ui, &state);
    setup_solve_cancel_callback(ui);
    setup_tier_cutoff_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_deep_solve_cancel_callback(ui, &state);
    callbacks::setup_optimize_callback(ui, &state, render_ctx);
    callbacks::setup_optimize_cancel_callback(ui, &state);
    callbacks::setup_optimize_apply_callback(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    optimize_panel::setup_optimize_panel(ui, &state);
    tier_table_model::setup_tier_table_model(ui, &state);
    // The "Compute Tilt Curves" analysis action.
    callbacks::setup_batch_tilt_for_open_design_callback(ui, &state, render_ctx, db);
    // The guide pushes its static steps once and re-checks a step's goal against
    // `state` on entry; the shortcuts overlay is static data, and the template
    // gallery's own "Create" path goes through `setup_new_design_create_callback`
    // above (see `templates.rs`'s own doc comment).
    guide::setup_guide(ui, &state, db, source);
    cutting_mode::setup_cutting_mode(ui, &state, db);
    // The Trials keys name a custom material's stored default axis, read from the library.
    trials::register_vault(db);
    setup_editor_secondary_callbacks(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
        solid_pick_state,
    );
}

/// The rest of [`setup_editor_callbacks`]'s registrations (design settings, the
/// material-suggestion banner, Retarget, and the Solid-viewport hover/click/selection
/// wiring) -- split out purely to keep the public entry point under clippy's
/// function-length lint.
fn setup_editor_secondary_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    // See [`setup_editor_callbacks`]'s own matching parameter doc comment.
    solid_pick_state: &SolidPickState,
) {
    shortcuts::setup_shortcuts_overlay(ui);
    templates::setup_template_gallery(ui);
    // Apply preform Y offset.
    callbacks::setup_apply_preform_y_offset_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // Apply cheater offset.
    callbacks::setup_apply_cheater_offset_callback(ui, state, render_ctx);
    // Apply tier note.
    callbacks::setup_apply_tier_note_callback(ui, state, render_ctx);
    // Apply design metadata.
    callbacks::setup_apply_design_meta_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // The design settings panel: material/RI, gear-remap confirmation,
    // symmetry/mirror, and the viewport's "linked to design" material sync.
    callbacks::setup_apply_design_material_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // The RI range field in Design Settings' MATERIAL section.
    ri_range::field::setup(ui, state, render_ctx);
    callbacks::setup_gear_apply_callback(ui, state);
    design_settings_model::setup_design_settings_model(ui);
    callbacks::setup_gear_remap_confirm_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_gear_remap_cancel_callback(ui, state);
    callbacks::setup_apply_symmetry_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_stone_tab_callbacks(ui, state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_printed_proportions_callback(ui, state, render_ctx);
    // The picture toolbar's quick "Color" control (the open design's colour, or a
    // view-only colour).
    render_color::setup_render_color_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // Catalogue-load material suggestion banner.
    callbacks::setup_material_suggestion_accept_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_material_suggestion_dismiss_callback(ui);
    // "Retarget for material".
    callbacks::setup_retarget_open_callback(ui, state, render_ctx);
    callbacks::setup_retarget_proposal_changed_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_retarget_apply_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_retarget_close_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    setup_editor_tertiary_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
        solid_pick_state,
    );
}

/// The remainder of [`setup_editor_secondary_callbacks`]'s registrations
/// (Snapshot/Deep-Solve-pin/Optimize-preview/tier-cutoff-replan/tier-filter,
/// and the Solid-viewport hover/click/selection wiring) -- split out purely to
/// keep that function under clippy's function-length lint.
fn setup_editor_tertiary_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    // See [`setup_editor_callbacks`]'s own matching parameter doc comment.
    solid_pick_state: &SolidPickState,
) {
    // Snapshot Design / Compare to Snapshot -- see
    // `callbacks::retarget_actions::setup_snapshot_callbacks`'s own doc comment; the
    // command bar's Snapshot and Compare buttons (`editor_command_bar.slint`) call
    // `EditorModel.snapshot_design()`/`compare_to_snapshot()`.
    callbacks::setup_snapshot_callbacks(ui, state, render_ctx, solid_last_solved);
    // The Baseline strip's callbacks and the worker that scores the design against it.
    baseline::setup_baseline(ui, state, render_ctx);
    // The History tab's Trials view: its callbacks and the timer that watches the history.
    trials::setup_trials(ui, state, render_ctx, preview_state, solid_last_solved);
    // Design Paths: the Paths view's and the gallery's callbacks, and the panel's timer.
    explore::setup_explore(ui, state, render_ctx, preview_state, solid_last_solved);
    // The Optimize tab's Tune view: its callbacks and the timer that drives its mini sweep.
    tune_panel::setup_tune(ui, state, render_ctx, preview_state, solid_last_solved);
    // The visual compare window's entry points (Retarget/Optimize "Compare…",
    // the snapshot table's "Compare visually…").
    compare::setup_compare_callbacks(ui, state, render_ctx, preview_state, solid_last_solved);
    // Pin to verified mast -- see `callbacks::setup_deep_solve_pin_callback`'s
    // own doc comment; the per-tier pin control in `editor_status_strip.slint`'s
    // Deep Solve table calls `EditorModel.pin_verified_mast`.
    callbacks::setup_deep_solve_pin_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // Optimize Preview toggle -- see `callbacks::setup_optimize_preview_callback`'s
    // own doc comment; the Preview checkbox in `editor_inspector/optimize_tab.slint`
    // calls `EditorModel.optimize_preview_toggled`.
    callbacks::setup_optimize_preview_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // The "Cut: N/M" slider's `changed` handler (`setup_tier_cutoff_callback`) replans on
    // every genuine drag, so no second replan callback is wired here.
    callbacks::setup_tier_filter_callback(ui);
    // Live critical-angle guidance in the Tier form, the one-time anchor
    // explainer card, and "Set material" on an inferred-material guess.
    callbacks::setup_angle_live_preview_callback(ui, state, render_ctx);
    callbacks::setup_anchor_explainer_dismiss_callback(ui);
    callbacks::setup_material_guess_set_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // The Solid viewport's hover/click picking, and the tier-list <-> preview
    // selection reverse link.
    callbacks::setup_solid_facet_hover_callback(ui, solid_pick_state);
    callbacks::setup_solid_facet_click_callback(ui, solid_pick_state);
    callbacks::setup_solid_selected_tier_changed_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // The angle/depth/index drag handles on the selected facet, and the Snap pill.
    manipulate::setup_manipulate_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
        solid_pick_state,
    );
    // The Edit as Text dialog (Edit > Edit as Text..., and the command palette).
    raw_text::setup_raw_text_dialog(ui, state, render_ctx, preview_state, solid_last_solved);
    // The Angle Sweep dialog (Edit > Angle Sweep..., and the command palette).
    sweep::setup_sweep_callbacks(ui, state, render_ctx, preview_state, solid_last_solved);
    // The status strip's verdict badge: its Fix callback and the handles it needs.
    verdict::setup_verdict(ui, state, render_ctx, preview_state, solid_last_solved);
}

/// Called from `gui::solid_sink::SlintSolidSink::apply` once a solid-preview frame lands.
///
/// It names `generation` (that frame's own
/// `solid_preview::preview_state::PreviewFrame::generation`) and `solved` (its
/// masts). A no-op when `generation` no longer names the live design -- see
/// [`auto_solve::take_matching_design`]'s own doc comment for the exact
/// staleness check -- otherwise pushes the tier table's rows, the validation
/// banner, the manufacturability warnings and the yield figures straight from
/// `solved`, via [`view::push_solved_preview`], instead of leaving that to a
/// second, separately dispatched `Design::solve()`.
///
/// See this module's own doc comment ("Module split") for why this, alongside
/// [`setup_editor_callbacks`], is the only other function this group exposes
/// beyond its own module boundary.
///
/// `render_ctx` is read here purely to hand [`view::push_solved_preview`] the
/// SAME custom-catalogue material list every other effective-RI readout uses, so
/// a design named after a custom material never has this specific path silently
/// score it against a built-in fallback. The same locked read also hands over
/// `RenderContext::custom_material_specific_gravity`, for the identical reason.
///
/// `warnings` is the frame's own manufacturability pass (`PreviewFrame::warnings`, run by
/// the plan worker), or the copy kept for its generation when the frame came without one,
/// so this UI-thread call never builds a solid for the concave-tool
/// check; `None` -- no pass for this generation -- is handled by the row builders (see
/// `pleochroma_editor::view_model::rows::tier_items_from_solved_with_warnings`).
///
/// With Auto-Solve Off a "stale" design is not marked solved by a frame (it pushes nothing and
/// returns `false`, see [`auto_solve::preview_may_push_status`]); only Solve does.
///
/// Returns whether the rows were pushed. `false` means the frame changed nothing: the design
/// stash is taken by the FIRST frame of a generation to land, so a second frame of the same
/// generation (two replans queued before the first landed) pushes no rows, and neither does
/// a frame of a design the editor has left. The caller must record only frames that return
/// `true` as having shown anything.
pub fn apply_matching_preview_frame(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    generation: u64,
    solved: &[SolvedTier],
    warnings: Option<&[pleochroma_cut_core::ManufacturabilityWarning]>,
) -> bool {
    let Some((design, multi_selected)) = auto_solve::take_matching_design(generation) else {
        return false;
    };
    // Auto-Solve Off: only the picture takes the frame (`false`: no rows, and the Baseline strip
    // scores real solves only, so it never scores a design the table still calls "Not solved").
    if !auto_solve::preview_may_push_status(ui) {
        auto_solve::schedule_idle_replan_if_stale(
            ui,
            render_ctx,
            generation,
            &design,
            &multi_selected,
        );
        return false;
    }
    let (custom_materials, custom_sg) = {
        let ctx = render_ctx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            ctx.custom_materials.as_ref().clone(),
            Arc::clone(&ctx.custom_material_specific_gravity),
        )
    };
    view::push_solved_preview(
        ui,
        &design,
        solved,
        &multi_selected,
        &custom_materials,
        &custom_sg,
        warnings,
    );
    // A finish-only edit keeps this solve and reuses these findings instead of re-running the pass.
    if let Some(findings) = warnings {
        view::remember_worker_findings(generation, findings);
    }
    // This frame may be a partial (subgraph-resolved) replan, still showing
    // "one edit behind" -- a no-op when it isn't.
    auto_solve::schedule_idle_replan_if_stale(ui, render_ctx, generation, &design, &multi_selected);
    // Feeds the Baseline strip with these masts, which a synchronous solve and every replan
    // publish through here (it scores them, never solves).
    baseline::on_solved(&design, solved, generation);
    true
}

/// Runs on the UI thread after every solid-preview frame has been stored (its pick
/// buffer, [`SolidPickState::geometry`] and the pushed images); the manipulation
/// handles refresh from here (see `manipulate::on_frame_landed`: a few `Mutex` reads
/// and one cached `FacetMap`, never a rebuild per orbit frame).
///
/// `generation` is the landed frame's own generation
/// (`PreviewFrame::generation`): a frame of the COMMITTED design landing while a
/// provisional slice is on screen has replaced the provisional picture, and the Slice
/// tool re-renders it (or, when the design moved on, discards the slice).
///
/// `pub` because its caller, `gui::solid_sink::SlintSolidSink::apply`, lives in `gui`,
/// outside this module.
pub fn on_solid_frame_landed(ui: &MainWindow, generation: u64) {
    manipulate::on_frame_landed(ui, generation);
}

/// Whether a solid-preview frame stamped `generation` describes the COMMITTED design
/// and so may update `solid_last_solved`, the tier table and the path tracer's planes.
/// `false` only for the Slice tool's reserved provisional generation
/// (`manipulate::PROVISIONAL_GENERATION`): such a frame shows a design that is not
/// (yet) the committed one.
///
/// `pub` because `gui::solid_sink::SlintSolidSink::apply` lives outside this module.
#[must_use]
pub const fn frame_updates_mast_cache(generation: u64) -> bool {
    manipulate::frame_updates_mast_cache(generation)
}

/// Hands the Slice tool the solved masts of a provisional-generation frame -- the sink
/// keeps them out of `solid_last_solved`, but the provisional tier's outline and handles
/// need them. A no-op without a provisional slice.
///
/// `pub` because `gui::solid_sink::SlintSolidSink::apply` lives outside this module.
pub fn note_provisional_frame_masts(masts: Vec<SolvedTier>) {
    manipulate::note_provisional_masts(masts);
}

/// Hands the Slice tool the plane arrangement a provisional-generation frame was drawn
/// from, so later camera / view-mode / background-solve redraws (which reproject the
/// committed planes) keep drawing the provisional facet. A no-op without a provisional
/// slice, and for planes that do not match the provisional design.
///
/// `pub` because `gui::solid_sink::SlintSolidSink::apply` lives outside this module.
pub fn note_provisional_frame_planes(planes: &[(glam::Vec3, f32)]) {
    manipulate::note_provisional_planes(planes);
}

// The one resolution of a catalogue record's facet planes (design file first, angle
// table as the fallback) -- the detail view's 3D preview and both batch engines
// call it. See `loading::catalogue_planes`' own module doc comment.
pub use loading::{
    CataloguePlanes, CataloguePlanesSource, resolve_catalogue_planes,
    resolve_catalogue_planes_with_frosting, tools_from_table_rows,
};
