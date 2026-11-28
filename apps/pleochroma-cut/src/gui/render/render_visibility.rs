//! Decides `RenderContext::tab_visible`: whether the live-rendered image is on screen
//! right now, and therefore whether the tracer (local or remote) should be running.
//!
//! The answer combines the outer tab, the picture's view mode, comparison visibility and the
//! render hold. While Retarget or the inline Optimize comparison is open, the main viewport is
//! hidden and paused; while an Optimize run, a Deep Solve or an Angle Sweep holds the render, the
//! tracer stays off too. [`render_is_visible`] is the pure function encoding it. Every writer (the
//! outer tab signal wired in [`setup_render_visibility_callbacks`], the view-mode callback in
//! `gui::main_window`, the render hold and the Retarget open/close handlers) recomputes it
//! through [`recompute_tab_visible`], so no call site's formula can drift from another's.

use super::render_hold;
use crate::{
    CompareModel, MainWindow, RetargetModel, SolidPreviewModel,
    bridge::render_thread::RenderContext,
    gui::{solid_preview::preview_state::SolidPreviewState, view_modes::EditViewMode},
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Whether the live-rendered image is visible anywhere right now. The render thread's
/// `RenderContext::tab_visible` should be `true` exactly when this is. Pure, so it is
/// unit-tested directly.
///
/// The tracer runs only where it can be seen: on the Design place (`active_tab == 0`) in
/// Path-traced (`1`), Solid + Path-Traced (`2`), Ray-Traced (`4`) or Solid + Ray-Traced (`5`)
/// mode (`SolidPreviewModel.view_mode`, [`EditViewMode`]), not in Solid (`0`) or Diagram (`3`).
/// The place alone must not suspend tracing, or the traced modes would show a stale frame
/// instead of a live one.
///
/// `modal_compare_open` covers Retarget and the inline Optimize comparison: their own
/// images replace the main viewport, so local and remote tracing pause there. `held` is the
/// render hold (`render_hold::is_held`): a long action keeps the tracer off.
#[must_use]
const fn render_is_visible(
    active_tab: i32,
    view_mode: i32,
    modal_compare_open: bool,
    held: bool,
) -> bool {
    !modal_compare_open && !held && active_tab == 0 && EditViewMode::from_raw(view_mode).is_traced()
}

/// Reads the current signals off `ui` and writes the result into `render_ctx.tab_visible` and
/// the engine of the shown view. Every writer calls this, so the formula lives in one place.
///
/// `pub(in crate::gui)`: `gui::main_window`'s `SolidPreviewModel.on_view_mode_changed` handler
/// and the render hold call it too.
///
/// Also clears `RenderContext::camera_drag_held` and `RenderContext::pose_drag_held`: a tab or
/// view-mode switch mid-drag must never leave the preview gate closed or the stone shadow
/// paused.
pub(in crate::gui) fn recompute_tab_visible(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let view_mode = ui.global::<SolidPreviewModel>().get_view_mode();
    let visible = render_is_visible(
        ui.get_active_tab(),
        view_mode,
        ui.global::<RetargetModel>().get_is_open()
            || ui.global::<CompareModel>().get_optimizer_inline_open(),
        render_hold::is_held(),
    );
    let mut ctx = RenderContext::lock(render_ctx);
    let engine = EditViewMode::from_raw(view_mode).engine();
    if ctx.engine.engine != engine {
        ctx.engine.engine = engine;
        ctx.dirty = true;
    }
    ctx.tab_visible = visible;
    // A view switch mid-drag must never leave the preview gate closed (the release
    // may go to a different, now-hidden viewport); the next press re-arms it.
    ctx.camera_drag_held = false;
    ctx.pose_drag_held = false;
    drop(ctx);
    // The same for the progress bar, which stays hidden while a drag is held.
    crate::bridge::render_thread::progress::set_camera_drag(ui, false);
}

/// Wires the outer tab change, one of the signals [`render_is_visible`] combines. The others
/// (`SolidPreviewModel.view_mode`, the render hold, the comparison models) have their own
/// writers, which call [`recompute_tab_visible`] themselves.
pub(in crate::gui) fn setup_render_visibility_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    _preview_state: &Arc<SolidPreviewState>,
) {
    let render_ctx_at = render_ctx.clone();
    let ui_weak_at = ui.as_weak();
    ui.on_active_tab_changed(move |_tab| {
        if let Some(ui) = ui_weak_at.upgrade() {
            recompute_tab_visible(&ui, &render_ctx_at);
        }
    });
}

/// Lets the handlers hear the start-up view once: one [`recompute_tab_visible`] and one
/// resubmit of the picture.
///
/// The resubmit is deferred by one event-loop turn (`slint::Timer::single_shot`): a
/// synchronous one would run before the viewport has pushed its `changed width` and
/// `changed height`, so the first frame would be sized from a zero viewport.
pub(in crate::gui) fn announce_startup(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
) {
    recompute_tab_visible(ui, render_ctx);
    let render_ctx_deferred = render_ctx.clone();
    let preview_state_deferred = Arc::clone(preview_state);
    let ui_weak_deferred = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        let Some(ui) = ui_weak_deferred.upgrade() else {
            return;
        };
        let ctx = RenderContext::lock(&render_ctx_deferred);
        crate::gui::render::camera_lighting::resubmit_at_current_pose(
            &ui,
            &ctx,
            &preview_state_deferred,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_place_traces_only_in_path_traced_both_or_ray_traced_mode() {
        // Solid (0) and Diagram (3): no traced image is shown there, so tracing
        // stays suspended.
        assert!(!render_is_visible(0, 0, false, false));
        assert!(!render_is_visible(0, 3, false, false));
        // Path-traced (1), Both (2), Ray-Traced (4) and Solid + Ray-Traced (5): these
        // modes trace LIVE, showing a fresh frame rather than a stale, frozen one.
        assert!(render_is_visible(0, 1, false, false));
        assert!(render_is_visible(0, 2, false, false));
        assert!(render_is_visible(0, 4, false, false));
        assert!(render_is_visible(0, 5, false, false));
    }

    #[test]
    fn never_visible_outside_the_design_place() {
        for active_tab in [1, 2] {
            for view_mode in 0..=5 {
                assert!(!render_is_visible(active_tab, view_mode, false, false));
            }
        }
    }

    #[test]
    fn an_open_modal_comparison_pauses_the_viewport_in_every_configuration() {
        // The Retarget dialog's embedded pane is the only live view: the viewport
        // behind the modal is paused whichever tab or view mode would otherwise have
        // kept it tracing.
        for active_tab in [0, 1, 2] {
            for view_mode in 0..=5 {
                for held in [false, true] {
                    assert!(!render_is_visible(active_tab, view_mode, true, held));
                }
            }
        }
    }

    #[test]
    fn a_render_hold_pauses_the_viewport_in_every_traced_mode() {
        for view_mode in 0..=5 {
            assert!(!render_is_visible(0, view_mode, false, true));
        }
    }

    #[test]
    fn closing_the_modal_comparison_restores_the_prior_visibility() {
        // Path-traced mode: visible, paused while the modal is open, visible again on close.
        assert!(render_is_visible(0, 1, false, false));
        assert!(!render_is_visible(0, 1, true, false));
        assert!(render_is_visible(0, 1, false, false));
    }

    #[test]
    fn ending_the_hold_restores_the_prior_visibility() {
        assert!(render_is_visible(0, 4, false, false));
        assert!(!render_is_visible(0, 4, false, true));
        assert!(render_is_visible(0, 4, false, false));
    }
}
