//! Wires the shared editor of `pleochroma-editor` into the Design place: tier list,
//! preform controls, undo/redo, live-solid validation status, loading the currently
//! selected library design (or starting fresh), feeding the edited geometry into the
//! Design viewport, and exporting the edited schedule as `.asc`.
//!
//! # Every edit of an open design goes through `History`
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
//! `Deref`), which all route through `History`. The one write that is no edit is
//! `EditorState::replace_wholesale`: opening a design takes the RI range its file states into
//! it, before the first step is recorded.
//!
//! # Settle first
//!
//! An action of the cutter begins with `drain_pending_edits`; background work and commit
//! callbacks use `drain_queued_edits`. The rest is in `callbacks::tier_actions::settle`.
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
//! [`view::refresh_editor_panel`] runs once at startup so the panel isn't blank,
//! and leaves the viewport alone, so wiring this group up cannot stomp whatever the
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
//! they still applied.
//!
//! A chained `resolve_dirty` (earlier masts plus the dirty tiers) does not change this: `meet_solver`'s refinement sweep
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
//! millisecond to several seconds).
//!
//! [`view::refresh_all`] (New/Load Selected/Adopt/the explicit "Solve" action) pushes the
//! stale content and dispatches a background solve, for a design of any size.
//!
//! [`view::refresh_editor_panel_stale`], which every other edit callback calls, ends with
//! [`auto_solve::on_edit`]: when this design's last measured solve is under the persisted
//! budget (`editor_auto_solve_budget_ms`; `0` disables), a debounced background solve is
//! scheduled, so small and medium designs refresh without pressing Solve. Above the
//! budget only the stale marker shows, with a banner note saying auto-solve is off for
//! this design.
//!
//! # Where things are
//!
//! Most `mod` lines below carry a comment that says what the module holds;
//! [`setup_editor_callbacks`] is the group's main public entry point.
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
// The status strip's registry, where the long jobs of `gui::long_jobs` put their chips.
pub(in crate::gui) use auto_solve::activity as activity_registry;
// The Baseline: the design every later change is read against, its figures and the deltas strip
// under the Inspector's tabs -- see that module's own doc comment.
mod baseline;
// The design settings body-color combo with its trailing "Custom" entry for a color that
// matches no preset -- see that module's own doc comment.
mod body_color_combo;
mod callbacks;

pub(in crate::gui) use callbacks::{
    BUSY_EDIT_TEXT, Settled, ask_unsaved, discard_then_drain, discard_typed_edits,
    drain_pending_edits, drain_queued_edits, settle_edits, unapplied_form, unsaved_question,
};
// The live "Center" card: the figures of the center region -- see that module's own doc comment.
// The visual before/after compare window (Retarget, Optimize, Snapshot) -- see
// that module's own doc comment.
mod compare;
// The editor's seams for the UI harness -- see that module's own doc comment.
#[cfg(feature = "ui-harness")]
mod harness_dump;
#[cfg(feature = "ui-harness")]
pub use harness_dump::{
    CompareSurface, HarnessDesignTier, SettledCompareView, harness_compare_unsettled,
    harness_compare_window, harness_design, harness_settled_view,
    harness_design_dump,
    harness_design_from_record, harness_design_generation, harness_design_revision,
    harness_printed_proportions,
    harness_design_tiers, harness_detail_asks, harness_optimize_candidate_identity,
    harness_paths_window, harness_preform_state,
    harness_publish_sweep, harness_publish_sweep_2d, harness_rebuild_paths_grid,
    harness_register_guide, harness_repeat_paths, harness_running_guide,
    harness_show_baseline_cells, harness_show_paths_result, harness_show_paths_view,
    harness_solved_masts_generation,
    harness_baseline_at_rest, harness_baseline_design_score, harness_baseline_has_masts,
    harness_baseline_reference_score,
    PreviewStatus, harness_plane_counts, harness_stone_preview_is_off, harness_stone_state,
    harness_stone_status, harness_source_entry_id,
    harness_submit_panicking_solve, harness_forget_anchor_card, harness_solved_design_is_shared,
    harness_forget_picture_solve,
};
mod cut_sheet;
// Cutting mode: the cutting instructions one step per page, with done marks kept in the
// library -- see that module's own doc comment.
mod cutting_mode;
#[cfg(feature = "ui-harness")]
pub use cutting_mode::harness_end_cutting_worker;
mod deep_solve;
// The design settings panel's "Some advanced settings are in use" question for the Simple
// interface -- see that module's own doc comment.
mod design_settings_model;
// Tells the windows that follow the design when it became another one -- see that module's own
// doc comment.
mod design_moved;
// The text the Details window's Copy button puts on the clipboard.
pub(in crate::gui) mod details_text;
// The finished stone for the exports, which must not follow the Cut slider -- see that
// module's own doc comment.
mod finished_stone;
mod frame_landing;

pub use frame_landing::{
    apply_matching_preview_frame, design_of_generation, frame_updates_mast_cache, generation_now,
    note_provisional_frame_masts, note_provisional_frame_planes, on_solid_frame_landed,
    on_solid_picture_failed,
};
// Design Paths: the run, the cards and the pop-out window -- see that module's own doc comment.
pub(in crate::gui) mod explore;
// The queue that turns the many values of a drag into one edit per frame -- see that module's
// own doc comment.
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
pub(in crate::gui) use manipulate::picture_changed;
#[cfg(feature = "ui-harness")]
pub use manipulate::{
    handles_hidden_reason, land_solid_frame, meet_pick_report, shown_cut_tiers, solid_stone_bounds,
};
// `pub(in crate::gui)`, not private: `gui::library::local::import` reuses
// `native_io::ask_write_confirm`'s in-window confirm dialog/continuation for its
// own "Update Existing Designs?" question -- see that function's own doc
// comment.
pub(in crate::gui) mod native_io;
#[cfg(feature = "ui-harness")]
pub use native_io::with_editor_held;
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
// Which design the picture shows, for the Color Pattern window.
#[cfg(test)]
pub(in crate::gui) use stone_pattern::on_view::show_design_for_test;
pub(in crate::gui) use stone_pattern::on_view::{
    StoneOnView, library_design, open_design, stone_on_view,
};
// The shortcut table shared by the in-app overlay and the generated section of
// appendix B -- see this module's own doc comment.
pub(in crate::gui) mod shortcuts;
mod solve_service;
// The shared generation-stamp registry for analysis results with no `EditorState`
// field of their own to track staleness on -- see this module's own doc comment.
mod stale;
mod stall_guard;
// The start-up question (recovery file or last design) and the command-line open -- see that
// module's own doc comment.
mod startup_restore;
mod state;
// What a preview puts on the stone: the one owner of it -- see that module's own doc comment.
pub(in crate::gui) mod stone_preview;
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
#[cfg(feature = "ui-harness")]
pub use trials::harness_trial_numbers;
// The Optimize tab's Tune view: tiers tuned by hand, one at a time, each with a mini
// sweep -- see that module's own doc comment.
mod tune_panel;
// The History tab's Variants view: named copies of the design kept in the library by the
// design's UUID, with open and compare -- see that module's own doc comment.
pub(in crate::gui) mod variants;
// The overall Good / Check / Problem verdict in the status strip: the worker that works it
// out after each solve, and the one-click fixes -- see that module's own doc comment.
mod verdict;
mod view;

// A window got the focus back: the Trials catalogue asks the library for news.
#[cfg(not(feature = "ui-harness"))]
pub(in crate::gui) use trials::window_came_back;
// Called wherever the main window hides, so the compare window never outlives it.
pub(in crate::gui) use compare::{close_compare_window, compare_backdrop_changed};
// Saved color variants take their `user.<uuid>` keys from the design id generator.
pub(in crate::gui) use state::fresh_design_uuid;
// The Gem Data card of the Stone tab, which the library view fills for its own material.
pub(in crate::gui) use templates::catalogue_changed as template_catalogue_changed;
// Design Paths compares its result with the stone again when the custom materials change.
pub(in crate::gui) use explore::materials_changed as paths_materials_changed;
pub(in crate::gui) use view::push_gem_card;
// What one solve decides of the panel: the solid preview's plan worker builds it too.
pub(in crate::gui) use view::{PanelLook, SolvedPanel, ToolCheck};

/// The Auto-Solve budget setting changed: drops what an earlier edit queued when the new
/// budget forbids an auto-solve.
pub(in crate::gui) fn auto_solve_budget_changed(budget_ms: i32) {
    auto_solve::on_policy_change(budget_ms);
}

/// Retires window-owned editor measurements once close has been accepted.
pub(in crate::gui) fn stop_measurements_for_close() {
    baseline::stop_for_close();
    optimize_panel::stop_pattern_for_close();
    callbacks::release_explore_commands();
}

/// Releases the handles (database, editor state, compare window) the editor's thread-locals
/// hold for a previous main window. See `gui::window_release`.
pub(in crate::gui) fn release_window_state() {
    guide::release_window_state();
    callbacks::release_retarget();
    callbacks::release_explore_commands();
    native_io::release_window_state();
    ri_range::release_window_state();
}

/// Opens the Paths view of the Optimize tab, for the command palette's "Explore Paths".
///
/// The folder `explore` is private to the editor, so the palette reaches it through this.
pub(in crate::gui) fn open_paths(ui: &MainWindow) {
    explore::open_paths(ui);
}

/// Makes Paths the view of the Optimize tab, for [`crate::gui::commands::show_optimize_view`].
pub(in crate::gui) fn show_paths_view(ui: &MainWindow) {
    explore::show_paths_view(ui);
}

/// Takes the Paths view off the Optimize tab, for [`crate::gui::commands::show_optimize_view`].
pub(in crate::gui) fn leave_paths_view(ui: &MainWindow) {
    explore::leave_paths_view(ui);
}

// The library's questions to the editor: whether it holds a row (`editor_holds_row`) and the open
// of a clicked row (`open_selection_if_safe`). `planned_stone` is the stone the Rough Planner
// hands to the editor: the design is loaded through Load Selected and the planned piece, width and
// color are applied to it -- see that module's own doc comment.
pub(in crate::gui) use callbacks::{editor_holds_row, open_selection_if_safe, planned_stone};
// The high-resolution export, the tilt video, the tilt curves and the tilt hover preview ask
// for it before they capture the scene; none of them solves on the UI thread.
pub(in crate::gui) use finished_stone::{
    Finished, FinishedStoneJob, Refused, Withheld, finished_stone_job, finished_stone_then,
    push_viewport_owner, reference_volume_mm3, JOB_OWNS_VIEW,
};
// The names the export file names and the render jobs give the open design.
pub(in crate::gui) use view::open_design_names;
// The manufacturability findings the plan worker delivers after its frame -- see that
// module's own doc comment.
pub(in crate::gui) use late_findings::{LatePush, apply_late_findings};

use crate::{
    MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        optics::draft_session::DraftSession,
        solid_preview::preview_state::{SolidLastSolved, SolidPickState, SolidPreviewState},
    },
};
use pleochroma_vault::db::sqlite::Database;
pub(in crate::gui) use setup::replan_cut_for_view;
use setup::{setup_solve_cancel_callback, setup_tier_cutoff_callback};
use slint::ComponentHandle;
use startup_restore::setup_startup_restore;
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
) {
    let ui_weak = ui.as_weak();
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    ui.on_edit_view_entered(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        // A click that still waits for a Solve was taken back.
        callbacks::stop_solve_retry();
        view::reclaim_viewport_for_editor(&ui, &render_ctx, &state.borrow());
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

/// The handles [`setup_editor_callbacks`] shares with the rest of the window's wiring: the
/// vault, the library source and the material editor dialog's drafts (the editor's color dialog
/// rows read and write the dialog's held color).
pub struct EditorLinks<'a> {
    /// The vault.
    pub db: &'a Arc<Mutex<Database>>,
    /// The library being browsed.
    pub source: &'a Arc<Mutex<LibrarySource>>,
    /// The window's material editor drafts.
    pub drafts: &'a DraftSession,
}

/// Wires up every editor callback (Tier form, Deep Solve/Optimize, Retarget, undo/
/// redo, native I/O, and the rest of [`callbacks`]) against `ui` and a freshly
/// constructed [`EditorState`], and starts [`auto_solve::init`]/the
/// [`activity::ActivityRegistry`] before any of them can fire. This group's main
/// public entry point.
pub fn setup_editor_callbacks(
    ui: &MainWindow,
    links: &EditorLinks<'_>,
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
    let (db, source, drafts) = (links.db, links.source, links.drafts);
    // Constructed once, before any callback (and therefore any possible
    // background-solve/Deep Solve/Optimize dispatch) is wired up -- see
    // `activity::ActivityRegistry`'s own doc comment.
    let activity = activity::ActivityRegistry::new(ui);
    // A second main window in the same thread (the UI harness builds one per scenario) must not
    // inherit the first one's save listeners or design location.
    native_io::reset_for_new_window();
    // After the reset, which drops every save listener (the RI range's listener was
    // registered before it and lost).
    ri_range::listen_for_saves();
    // Before any callback (and therefore any possible background-solve dispatch) is
    // wired up -- see `auto_solve::init`'s own doc comment for why this module needs
    // these handles up front rather than reading them off `EditorState`.
    auto_solve::init(preview_state, solid_last_solved, render_ctx, &activity);
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    #[cfg(feature = "ui-harness")]
    {
        // Bound first, so that the handle can be unsized at the call.
        let weak = Rc::downgrade(&state);
        crate::harness_support::register_editor_state(weak);
    }
    // So a Library selection can note which design generation it took the viewport from (see
    // `RenderContext::library_took_over_since`).
    // The design watch lets the context tell an edit of the open design from another design.
    let mut ctx = RenderContext::lock(render_ctx);
    ctx.editor_generation = Some(Arc::clone(&state.borrow().generation));
    ctx.editor_document = Some(state.borrow().design_watch());
    drop(ctx);
    view::push_new_material_options(ui);
    view::refresh_editor_panel(ui, render_ctx, &state.borrow());
    setup_startup_restore(ui, &state, render_ctx);

    callbacks::setup_new_design_create_callback(ui, &state, render_ctx);
    callbacks::setup_load_selected_callback(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
        source,
    );
    callbacks::setup_solve_callback(ui, &state, render_ctx);
    setup_edit_view_entered_callback(ui, &state, render_ctx);
    callbacks::setup_undo_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_redo_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    history_panel::setup_history_panel(ui, &state, render_ctx, preview_state, solid_last_solved);
    let variants =
        variants::setup_variants(ui, &state, render_ctx, preview_state, solid_last_solved);
    setup_tier_edit_callbacks(ui, &state, render_ctx, preview_state, solid_last_solved);
    native_io::setup_export_asc_callback(ui, &state, render_ctx, db);
    native_io::setup_export_cutting_sheet_callback(ui, &state, render_ctx, db);
    native_io::setup_export_diagram_callback(ui, &state);
    native_io::setup_save_native_callback(ui, &state, db, source, render_ctx);
    native_io::setup_open_native_callback(ui, &state, db, render_ctx);
    callbacks::setup_adopt_meet_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_deep_solve_callback(ui, &state);
    setup_solve_cancel_callback(ui);
    setup_tier_cutoff_callback(ui, &state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_deep_solve_cancel_callback(ui, &state);
    callbacks::setup_optimize_callback(ui, &state, render_ctx);
    callbacks::setup_optimize_cancel_callback(ui, &state);
    callbacks::setup_optimize_apply_callback(ui, &state, render_ctx);
    optimize_panel::setup_optimize_panel(ui, &state);
    tier_table_model::setup_tier_table_model(
        ui,
        &callbacks::TierEditPorts::new(&state, render_ctx, preview_state, solid_last_solved),
    );
    // The "Compute Tilt Curves" analysis action.
    callbacks::setup_batch_tilt_for_open_design_callback(ui, &state, db);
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
        &LaterLinks {
            drafts,
            variants: &variants,
        },
    );
}

/// The callbacks that edit the stone's tiers and its preform: apply preform and specific gravity,
/// save, remove and detach a tier, and the inline tier edits. Split out of
/// [`setup_editor_callbacks`] to keep it under clippy's function-length lint.
fn setup_tier_edit_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    callbacks::setup_apply_preform_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_commit_specific_gravity_callback(ui, state, render_ctx);
    callbacks::setup_save_tier_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_typed_drafts(ui);
    callbacks::setup_remove_tier_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    callbacks::setup_tier_list_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    setup_inline_tier_callbacks(ui, state, render_ctx, preview_state, solid_last_solved);
}

/// What [`setup_editor_secondary_callbacks`] and the views it wires need besides the editor's
/// shared handles: the material drafts, and the Variants state that Trials and Paths save into.
struct LaterLinks<'a> {
    drafts: &'a DraftSession,
    variants: &'a variants::VariantsHandle,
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
    later: &LaterLinks<'_>,
) {
    templates::setup_template_gallery(ui);
    callbacks::setup_tier_annotation_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    callbacks::setup_design_sheet_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // The design settings panel: material/RI, gear-remap confirmation,
    // symmetry/mirror, and the viewport's "linked to design" material sync.
    callbacks::setup_material_row_callbacks(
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
    // The picture toolbar's quick "Color" control (the open design's color, or a
    // view-only color).
    render_color::setup_render_color_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
        later.drafts,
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
    callbacks::setup_retarget_proposal_changed_callback(ui, state, render_ctx);
    callbacks::setup_retarget_apply_callback(ui, state, render_ctx);
    callbacks::setup_retarget_close_callback(ui, state, render_ctx);
    setup_editor_tertiary_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
        solid_pick_state,
        later.variants,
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
    variants: &variants::VariantsHandle,
) {
    // Snapshot Design / Compare to Snapshot -- see
    // `callbacks::retarget_actions::setup_snapshot_callbacks`'s own doc comment; the
    // command bar's Snapshot and Compare buttons (`editor_command_bar.slint`) call
    // `EditorModel.snapshot_design()`/`compare_to_snapshot()`.
    callbacks::setup_snapshot_callbacks(ui, state, render_ctx, solid_last_solved);
    // The Baseline strip's callbacks and the worker that scores the design against it.
    baseline::setup_baseline(ui, state, render_ctx);
    // The preview owner the Trials and Paths views ask: its handles come first.
    stone_preview::setup_stone_preview(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // The History tab's Trials view: its callbacks and the timer that watches the history.
    trials::setup_trials(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
        variants,
    );
    // Design Paths: the Paths view's and the gallery's callbacks, and the panel's timer.
    explore::setup_explore(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
        variants,
    );
    // The Optimize tab's Tune view: its callbacks and the timer that drives its mini sweep.
    tune_panel::setup_tune(ui, state, render_ctx, preview_state, solid_last_solved);
    // The visual compare window's entry points (Retarget/Optimize "Compare...",
    // the snapshot table's "Compare visually...").
    compare::setup_compare_callbacks(ui, state, render_ctx);
    // Pin to verified mast -- see `callbacks::setup_deep_solve_pin_callback`'s
    // own doc comment; the per-tier pin control in `editor_status_strip.slint`'s
    // Deep Solve table calls `EditorModel.pin_verified_mast`.
    callbacks::setup_deep_solve_pin_callback(ui, state, render_ctx);
    // Optimize Preview toggle -- see `callbacks::setup_optimize_preview_callback`'s
    // own doc comment; the Preview checkbox in `editor_inspector/optimize_tab/results.slint`
    // calls `EditorModel.optimize_preview_toggled`.
    callbacks::setup_optimize_preview_callback(ui, state);
    // The "Cut: N/M" slider's `changed` handler (`setup::setup_tier_cutoff_callback`) replans on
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

// The one resolution of a catalogue record's facet planes (design file first, angle
// table as the fallback) -- the detail view's 3D preview and both batch engines
// call it. See `loading::catalogue_planes`' own module doc comment.
pub use loading::{
    CataloguePlanes, CataloguePlanesSource, GeometryFidelity, resolve_catalogue_planes,
    resolve_catalogue_planes_with_frosting,
};
