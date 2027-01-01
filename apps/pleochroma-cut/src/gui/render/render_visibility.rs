//! Decides `RenderContext::suspend.tab_visible`: whether the live-rendered image is on screen
//! right now, and therefore whether the tracer (local or remote) should be running.
//!
//! The answer combines the outer tab, the picture's view mode, comparison visibility and the
//! render hold. While Retarget or the inline Optimize comparison is open, the main viewport is
//! hidden and paused; while a long run on the design holds the render (`render_hold`), the tracer
//! stays off too. [`render_is_visible`] is the pure function encoding it. Every writer (the
//! outer tab signal wired in [`setup_render_visibility_callbacks`], the view-mode callback in
//! `gui::main_window`, the render hold and the Retarget open/close handlers) recomputes it
//! through [`recompute_tab_visible`], so no call site's formula can drift from another's.

use super::render_hold;
use crate::{
    CompareModel, MainWindow, RetargetModel, SolidPreviewModel,
    bridge::render_thread::{PoseHolds, RenderContext},
    gui::{solid_preview::preview_state::SolidPreviewState, view_modes::EditViewMode},
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Whether the live-rendered image is visible anywhere right now. The render thread's
/// `RenderContext::suspend.tab_visible` should be `true` exactly when this is. Pure, so it is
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
pub(super) const fn render_is_visible(
    active_tab: i32,
    view_mode: i32,
    modal_compare_open: bool,
    held: bool,
) -> bool {
    !modal_compare_open && !held && active_tab == 0 && EditViewMode::from_raw(view_mode).is_traced()
}

/// Reads the current signals off `ui` and writes the result into `render_ctx.suspend.tab_visible` and
/// the engine of the shown view. Every writer calls this, so the formula lives in one place.
///
/// `pub(in crate::gui)`: `gui::main_window`'s `SolidPreviewModel.on_view_mode_changed` handler
/// and the render hold call it too.
///
/// Also lets go of every hold, `RenderContext::holds.camera_drag_held` and
/// `RenderContext::holds.pose`: a tab or view-mode switch mid-drag must never leave the preview
/// gate closed or the stone shadow paused.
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
    apply_view(&mut RenderContext::lock(render_ctx), view_mode, visible);
    // The same for the progress bar, which stays hidden while a drag is held.
    crate::bridge::render_thread::progress::set_camera_drag(ui, false);
    crate::bridge::optical_overlay::wake();
}

/// Puts the view the window shows into the render context: the engine of `view_mode` (a change
/// of engine redraws) and whether the picture is on screen.
pub fn apply_view(ctx: &mut RenderContext, view_mode: i32, visible: bool) {
    let engine = EditViewMode::from_raw(view_mode).engine();
    if ctx.engine.engine != engine {
        ctx.engine.engine = engine;
        ctx.dirty = true;
    }
    ctx.suspend.tab_visible = visible;
    // A view switch mid-drag must never leave the preview gate closed (the release
    // may go to a different, now-hidden viewport); the next press re-arms it.
    ctx.holds.camera_drag_held = false;
    ctx.holds.pose = PoseHolds::default();
}

/// Wires the outer tab change, one of the signals [`render_is_visible`] combines. The others
/// (`SolidPreviewModel.view_mode`, the render hold, the comparison models) have their own
/// writers, which call [`recompute_tab_visible`] themselves.
pub(in crate::gui) fn setup_render_visibility_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let render_ctx_at = render_ctx.clone();
    let ui_weak_at = ui.as_weak();
    ui.on_active_tab_changed(move || {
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
    fn the_timer_rests_while_the_overlay_is_off_or_hidden_and_wakes_with_it() {
        use crate::{OpticalModel, bridge::optical_overlay};
        use pleochroma_cut_ui_units::{on_ui_thread, pump};

        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            optical_overlay::setup(&ui, &ctx);
            let view = |mode| {
                ui.global::<SolidPreviewModel>().set_view_mode(mode);
                recompute_tab_visible(&ui, &ctx);
            };
            let optical = ui.global::<OpticalModel>();

            assert!(optical_overlay::beat_runs());
            pump(50);
            assert!(!optical_overlay::beat_runs());

            view(1);
            assert!(optical_overlay::beat_runs());
            pump(50);
            assert!(!optical_overlay::beat_runs(), "still off");

            optical.set_enabled(true);
            pump(0);
            assert!(optical_overlay::beat_runs());
            pump(50);
            pump(50);
            assert!(optical_overlay::beat_runs());

            view(0);
            pump(50);
            assert!(!optical_overlay::beat_runs());
            assert_eq!(
                optical.get_status().as_str(),
                "Suspended - Solid Hatching Shows Critical-Angle Risk"
            );

            view(1);
            assert!(optical_overlay::beat_runs());
            pump(50);
            assert!(optical_overlay::beat_runs());

            optical.set_enabled(false);
            pump(50);
            pump(50);
            assert!(!optical_overlay::beat_runs());
            assert_eq!(optical.get_status().as_str(), "Off");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn leaving_the_design_place_pauses_the_picture() {
        use pleochroma_cut_ui_units::on_ui_thread;

        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            setup_render_visibility_callbacks(&ui, &ctx);
            ui.global::<SolidPreviewModel>().set_view_mode(1);
            let visible_at = |tab| {
                ui.set_active_tab(tab);
                ui.invoke_active_tab_changed();
                RenderContext::lock(&ctx).suspend.tab_visible
            };
            assert!(!visible_at(2), "another place");
            assert!(visible_at(0), "the Design place");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_view_switch_lets_go_of_every_gesture() {
        let mut ctx = RenderContext::default();
        ctx.holds.camera_drag_held = true;
        ctx.holds.camera_moving = true;
        ctx.holds.pose = PoseHolds {
            slider_held: true,
            drag_held: true,
        };
        apply_view(&mut ctx, 0, true);
        assert!(!ctx.holds.view_held());
        assert_eq!(ctx.holds.pose, PoseHolds::default());
        assert!(ctx.holds.camera_moving);
    }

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
    fn apply_view_switches_the_engine_and_lets_go_of_a_drag() {
        let mut ctx = RenderContext::default();
        ctx.holds.camera_drag_held = true;
        ctx.holds.pose = PoseHolds {
            slider_held: true,
            drag_held: true,
        };
        ctx.dirty = false;
        let ray_traced = EditViewMode::from_raw(4).engine();
        let path_traced = EditViewMode::from_raw(0).engine();

        apply_view(&mut ctx, 4, true);
        assert_eq!(ctx.engine.engine, ray_traced);
        assert!(ctx.dirty);
        assert!(!ctx.holds.camera_drag_held);
        assert_eq!(ctx.holds.pose, PoseHolds::default());
        assert!(ctx.suspend.tab_visible);

        ctx.dirty = false;
        apply_view(&mut ctx, 4, true);
        assert!(!ctx.dirty, "the same view draws nothing again");

        apply_view(&mut ctx, 0, false);
        assert_eq!(ctx.engine.engine, path_traced);
        assert!(ctx.dirty);
        assert!(!ctx.suspend.tab_visible);
    }

    #[test]
    fn the_picture_is_traced_again_when_what_covered_it_is_gone() {
        use pleochroma_cut_ui_units::on_ui_thread;
        use pleochroma_editor::long_jobs::LongJob;

        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            ui.global::<SolidPreviewModel>().set_view_mode(1);
            ui.set_active_tab(0);
            render_hold::install(&ctx);
            let visible = || RenderContext::lock(&ctx).suspend.tab_visible;
            let traced = |expected: bool, what: &str| {
                recompute_tab_visible(&ui, &ctx);
                assert_eq!(visible(), expected, "{what}");
            };
            traced(true, "nothing covers the picture");

            ui.global::<RetargetModel>().set_is_open(true);
            traced(false, "Retarget is open");
            ui.global::<RetargetModel>().set_is_open(false);
            traced(true, "Retarget is closed");

            ui.global::<CompareModel>().set_optimizer_inline_open(true);
            traced(false, "the comparison is open");
            ui.global::<CompareModel>().set_optimizer_inline_open(false);
            traced(true, "the comparison is closed");

            ui.set_active_tab(1);
            traced(false, "another place");
            ui.set_active_tab(0);
            traced(true, "the Design place");

            // The hold recomputes the visibility by itself.
            render_hold::begin(&ui, &ctx, LongJob::Optimize);
            assert!(!visible(), "a run holds the picture");
            render_hold::end(&ui, &ctx, LongJob::Optimize);
            assert!(visible(), "the run has ended");

            ui.global::<SolidPreviewModel>().set_view_mode(3);
            traced(false, "Diagram mode");
            ui.global::<SolidPreviewModel>().set_view_mode(1);
            traced(true, "Path-Traced mode");
            crate::gui::window_local::release_all();
        });
    }
}
