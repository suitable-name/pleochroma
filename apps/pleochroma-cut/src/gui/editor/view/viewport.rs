//! Feeds the shared viewport (GPU path-traced and solid preview).
//!
//! It holds the [`refresh_all_now`]/[`refresh_all`] entry points, the trace-staleness
//! marker, and the replan-on-edit path ([`submit_preview_replan`], [`submit_preview_replan_for`],
//! [`push_late_findings`]) used by the solid-preview worker thread and its completion
//! callback.

#[cfg(test)]
mod camera_paths_tests;
#[cfg(test)]
mod doc_facts;
mod replan;
#[cfg(test)]
mod text_facts;

use super::{panel_stale::push_stale_content, state::EditorState};
use crate::{
    EditorModel, MainWindow, SolidPreviewModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::auto_solve::{self, LiveDesign},
        render::camera_lighting::{contained_request_size, device_pixels},
        render_jobs::view::session::{EndReason, end},
        solid_preview::{cut_slider, facet_selection},
        tutorial_events::raise,
    },
};
use pleochroma_editor::guide::viewing_events as events;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering as AtomicOrdering},
};

// The replan-on-edit request path lives in `replan`; these are its entry points.
pub(in crate::gui::editor) use replan::{
    ReplanSource, push_late_findings, submit_preview_replan, submit_preview_replan_chained,
    submit_preview_replan_for, submit_selection_replan,
};

/// The Solid/Diagram viewport's size in PHYSICAL pixels, for a raster or pick request.
///
/// `SolidPreviewModel.viewport_width`/`viewport_height` are LOGICAL (DIP) sizes. A request
/// built from them rasterizes at one device pixel per logical pixel, which is soft on
/// `HiDPI` displays, so the window's scale factor is applied here. Solid picking in
/// `callbacks::tier_actions` does not multiply the pointer by that factor: it maps the
/// logical position through the transform of the frame on screen
/// (`tier_actions::solid_picking::contain_pick_transform`), and the Diagram path in
/// `solid_preview::diagram_wiring` maps it through the drawn frame's own size too
/// (`ShownDiagram::hit_at`), so neither multiplies by the factor.
fn scaled_viewport_size(ui: &MainWindow) -> (u32, u32) {
    let scale = ui.window().scale_factor();
    (
        device_pixels(ui.global::<SolidPreviewModel>().get_viewport_width() * scale),
        device_pixels(ui.global::<SolidPreviewModel>().get_viewport_height() * scale),
    )
}

/// The size, in physical pixels, a planned or redrawn solid frame is requested at.
///
/// The frame lands in the one `SolidPreviewModel.image` the design viewport shows
/// (`image-fit: contain`), so it is sized from that viewport's one size, letterboxed to the
/// render size's aspect ratio in the traced modes ([`contained_request_size`]). Same rule as
/// `camera_lighting::resubmit_at_current_pose`.
pub(in crate::gui::editor) fn planned_frame_size(
    ui: &MainWindow,
    view_mode: u8,
    render_size: (u32, u32),
) -> (u32, u32) {
    contained_request_size(view_mode, scaled_viewport_size(ui), render_size)
}

/// Tells the viewport whether the path-traced image still describes the design on the bench.
///
/// Compares the generation stamped on the planes the render thread holds against `state`'s
/// live generation. Pushed from both the stale path (every edit, which makes it true) and
/// the refresh path (a real solve re-pushes the planes, which makes it false), so the marker
/// never outlives the condition it reports.
///
/// `pub(super)`: [`super::panel_stale::push_stale_content`] shares this push.
pub(super) fn push_trace_staleness(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
) {
    let generation = state.generation.load(AtomicOrdering::Relaxed);
    push_trace_staleness_of(ui, render_ctx, generation);
}

/// [`push_trace_staleness`] against the design at `generation`, for a caller that holds no
/// editor state.
pub(in crate::gui::editor) fn push_trace_staleness_of(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    generation: u64,
) {
    let planes_stale = {
        let ctx = RenderContext::lock(render_ctx);
        ctx.traced_planes_are_stale(generation)
    };
    ui.global::<crate::ViewportModel>()
        .set_trace_stale(planes_stale);
}

/// [`refresh_all`] over the shared state.
///
/// Callers that replace or re-solve the design (in `callbacks::tier_actions`,
/// `callbacks::solve_actions` and `callbacks::retarget_actions`) use this. Other edit
/// callbacks call [`super::panel_stale::refresh_editor_panel_stale`] and leave the
/// viewport untouched.
///
/// `wholesale` is `true` only when `EditorState` was replaced wholesale (New, Load
/// Selected, Open); see [`auto_solve::reset_for_new_design`].
pub(in crate::gui::editor) fn refresh_all_now(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<crate::bridge::render_thread::RenderContext>>,
    state: &Rc<RefCell<EditorState>>,
    wholesale: bool,
) {
    refresh_all(ui, render_ctx, &state.borrow(), wholesale);
}

/// Gives the shared viewport back to the editor's design when the cutter asks for it
/// (`edit_view_entered`) while a Library selection or a job view owns it (see
/// [`RenderContext::may_claim_active_planes`]).
/// Does nothing without a design. With the Library row or the job on the picture it runs the
/// same refresh as a "Solve" click, which also restores the editor's material and panel.
///
/// When the editor's design is on the picture already, a clicked row may still be held back
/// (`ViewportModel.view_only_reason`) with its planes on their way: the reason is cleared, and
/// those planes are turned down so they do not take the picture when they land
/// (`gui::library::detail::target::decline_picture`).
///
/// One case needs no refresh: a design that has just landed (New, Open, Load Selected) and
/// whose first solve is still on its way. That solve claims the viewport itself, so a refresh
/// here would only solve the same design a second time. The Design place is shown for every
/// landing that shows it, which is when this case comes up (`gui::editor::landing`).
pub(in crate::gui::editor) fn reclaim_viewport_for_editor(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<crate::bridge::render_thread::RenderContext>>,
    state: &EditorState,
) {
    // Handing the picture back to the editor while a job's view shows ends that view (it restores the cutter's
    // own stone first, so what is reclaimed below is what the editor left).
    end(ui, EndReason::EditorEdit);
    let generation = state.generation.load(AtomicOrdering::Relaxed);
    // The planes of the selected library row may still be on their way (they are built in the
    // background). The cutter asked for the editor's design, so they must not take the picture
    // once they land.
    if state.has_design {
        crate::gui::library::detail::target::decline_picture(ui);
    }
    let (catalogue_owns, library_took_over, owner) = {
        let mut ctx = RenderContext::lock(render_ctx);
        let owner = ctx.planes_owner;
        let owns = matches!(
            owner,
            PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
        );
        let took_over = ctx.library_took_over_since(generation);
        if owns && state.has_design {
            // Restored at once, not when a (possibly background) solve claims the planes, so
            // a Library row without a material does not leave tracing suspended.
            ctx.restore_editor_material();
            // The cutter asked for the editor's design: the take-over mark of the row or job
            // ends here. A background solve the refresh below starts carries the present
            // generation, and the mark would hold it off the picture.
            ctx.catalogue_over_generation = None;
            drop(ctx);
        }
        (owns, took_over, owner)
    };
    if state.has_design && matches!(owner, PlanesOwner::Editor { .. }) {
        // The picture is the editor's design already: a library row was clicked and held back,
        // and its planes had not landed yet. Nothing is held back any more, so the line that
        // said why goes (`push_viewport_owner` clears it for the editor's design).
        crate::gui::editor::push_viewport_owner(ui, owner);
    }
    if catalogue_owns && state.has_design {
        // A design that has just landed claims the viewport with its own first solve (see
        // this function's doc comment); every other case is refreshed here.
        let first_solve_claims = crate::gui::editor::landing::first_solve_claims_viewport(
            &state.after_landing,
            generation,
            ui.global::<EditorModel>().get_solve_running(),
            library_took_over,
        );
        if !first_solve_claims {
            refresh_all(ui, render_ctx, state, false);
        }
        let name = RenderContext::lock(render_ctx).material_name.clone();
        crate::gui::startup_settings::show_traced_material(ui, &name);
    }
}

/// Mirrors [`EditorState::has_design`] into `EditorModel.has_design`, the only setter for
/// that flag. Called by [`refresh_all`] and directly by the install paths
/// (`do_new_design_create`, `apply_loaded_design`, `native_io::finish_state_replace`), because
/// the refresh may not run at all after a refused design.
pub(in crate::gui::editor) fn push_has_design(ui: &MainWindow, state: &EditorState) {
    ui.global::<EditorModel>().set_has_design(state.has_design);
}

/// Refreshes the panel and the viewport from `state`: pushes the stale content and
/// dispatches a background solve, for a design of any size, then lets the worked-example
/// guide check whether its current step's goal was just reached (`guide::check_progress`).
pub(in crate::gui::editor) fn refresh_all(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<crate::bridge::render_thread::RenderContext>>,
    state: &EditorState,
    wholesale: bool,
) {
    if !wholesale {
        // An edit of the design ends the view of a render job, which restores the cutter's own
        // stone, material and look before the edit claims the viewport.
        end(ui, EndReason::EditorEdit);
    }
    if wholesale {
        // A wholesale replacement is solved against a different design than the one
        // last measured, so the stored measurement is cleared. It stays unset until the
        // solve below lands, which the auto-solve policy reads as "try auto-solve".
        auto_solve::reset_for_new_design(ui, state.generation.load(AtomicOrdering::Relaxed));
        // A new, opened or loaded design starts uncut: the Cut slider of the design it
        // replaced must not keep its label (or truncate the view) for this one.
        cut_slider::reset_to_finished(ui, &state.design);
        // A pointer that rests on the picture would keep the replaced design's readout.
        facet_selection::clear_readout(ui);
        // A job's view ends without showing the design's lighting: the call below does that.
        end(ui, EndReason::DesignOpened);
        // The lighting this design remembered (or the normal lighting, if it has none)
        // replaces the one the design before it left showing.
        crate::gui::render::design_lighting::design_opened(
            ui,
            state.design_uuid(),
            state.has_design,
        );
    }
    // The cached solve may describe the design that was just replaced, or may sit behind a
    // chained resolve, so every tier is marked dirty rather than trusting a length match.
    let all_dirty: BTreeSet<usize> = (0..state.design.tiers.len()).collect();
    push_stale_content(ui, render_ctx, state, &all_dirty);
    auto_solve::dispatch_background_solve(
        ui,
        render_ctx,
        LiveDesign {
            asked_for: true,
            ..LiveDesign::of(state)
        },
    );
    push_has_design(ui, state);
    if wholesale {
        // New Design, Load Selected and Open end here: a tutorial step may wait for a
        // different design to replace the open one.
        raise(ui, events::DESIGN_REPLACED);
    }
    crate::gui::editor::guide::check_progress(ui, state);
}
