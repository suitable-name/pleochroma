//! The camera steps of the 3D view: an orbit drag, wheel ticks and the Plus and Minus keys, the
//! view buttons, the reset view and the idle timer that redraws the full-size frame.

use super::{
    IDLE_QUIET, POINTER_DOUBLE_CLICK, POINTER_LEAVE, POINTER_MOVE, POINTER_PRESS, POINTER_RELEASE,
    POINTER_SCROLL, axis_gizmo,
    click::{click_at, double_click},
    hover::{hover_at, show_tip},
    now_ms, redraw, with_view,
};
use crate::{RoughPlanModel, app::Ctx};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_VIEW_MOVED,
    rough_planner::view::{
        camera::{aspect_of, preset_pose},
        renderer::{Hover, refit_distance, reset_pose},
        scene::SCENE_RADIUS,
    },
};
use pleochroma_solid::preview::camera::{FreeBand, OrbitDrag, zoom_step};
use slint::{ComponentHandle, TimerMode};

/// The image area was laid out or resized (logical pixels).
///
/// The camera keeps the framing it had as the image changes shape, and the frames are drawn
/// at half size until the area has been still for [`IDLE_QUIET`].
pub(super) fn resized(ctx: &Ctx, width: f32, height: f32) {
    if !(width > 0.0 && height > 0.0) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let changed = with_view(|page| {
        let old = page.area;
        page.area = (width, height);
        if old.0 <= 0.0 {
            page.camera = reset_pose(aspect_of(page.area));
            false
        } else if old != page.area {
            page.camera.distance =
                refit_distance(page.camera.distance, aspect_of(old), aspect_of(page.area));
            page.dragging = true;
            true
        } else {
            false
        }
    });
    if changed {
        restart_idle(ctx);
    }
    redraw(&ui);
}

/// Restarts the idle timer that redraws the full-size frame.
fn restart_idle(ctx: &Ctx) {
    let c = ctx.clone();
    with_view(|page| {
        page.idle
            .start(TimerMode::SingleShot, IDLE_QUIET, move || idle_fired(&c));
    });
}

/// The pointer or the wheel has been still: the full-size frame, and a fresh hover lookup.
fn idle_fired(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        page.dragging = false;
        page.rehover = true;
    });
    redraw(&ui);
}

/// The pointer moved with the button held: the camera follows.
fn drag_move(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if axis_gizmo::drag_active() {
        let (last_x, last_y) = with_view(|page| {
            let last = page.last;
            page.last = (x, y);
            if let Some((press_x, press_y)) = page.press_at
                && (x - press_x).hypot(y - press_y) >= 3.0
            {
                page.press.moved_far = true;
            }
            last
        });
        axis_gizmo::drag_move(ctx, &ui, x - last_x, y - last_y);
        return;
    }
    let moved = with_view(|page| {
        let (last_x, last_y) = page.last;
        let (dx, dy) = (x - last_x, y - last_y);
        page.last = (x, y);
        page.dragging = true;
        if let Some((press_x, press_y)) = page.press_at
            && (x - press_x).hypot(y - press_y) >= 3.0
        {
            page.press.moved_far = true;
        }
        let drag = page.orbit.unwrap_or_else(|| OrbitDrag::begin(page.camera));
        page.camera = drag.step(page.camera, dx, dy);
        dx != 0.0 || dy != 0.0
    });
    if moved {
        restart_idle(ctx);
        redraw(&ui);
        crate::editor::guide::raise(ctx, ROUGH_VIEW_MOVED);
    }
}

/// The pointer button went down on the image: no hover while the view is moved.
fn press(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if axis_gizmo::drag_begin(&ui, x, y) {
        with_view(|page| {
            page.press.held = true;
            page.dragging = false;
            page.press.moved_far = false;
            page.press_at = Some((x, y));
            page.last = (x, y);
            page.pointer = Some((x, y));
            page.orbit = None;
            page.hover = Hover::None;
            page.idle.stop();
        });
        let model = ui.global::<RoughPlanModel>();
        model.set_view_hint("".into());
        show_tip(&model, None, (0.0, 0.0));
        redraw(&ui);
        return;
    }
    with_view(|page| {
        page.press.held = true;
        page.dragging = true;
        page.press.moved_far = false;
        page.press_at = Some((x, y));
        page.last = (x, y);
        page.pointer = Some((x, y));
        page.orbit = Some(OrbitDrag::begin(page.camera));
        page.hover = Hover::None;
        page.idle.stop();
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_view_hint("".into());
    show_tip(&model, None, (0.0, 0.0));
}

/// The pointer button went up or was cancelled: the frame returns to full size, and a release
/// that did not travel is a click.
fn release(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let was_axis_drag = axis_gizmo::drag_active();
    let (was_pressed, moved_far) = with_view(|page| {
        let was_pressed = page.press.held;
        page.press.held = false;
        page.dragging = false;
        page.orbit = None;
        page.idle.stop();
        (was_pressed, page.press.moved_far)
    });
    if !was_pressed {
        return;
    }
    if was_axis_drag {
        axis_gizmo::drag_end(ctx, &ui);
        let now = now_ms();
        with_view(|page| {
            // A press on the handle never becomes a click, but the page reports its
            // double-click all the same.
            if !moved_far {
                page.tool_click.note((x, y), now);
            }
            page.rehover = true;
        });
        redraw(&ui);
        return;
    }
    if moved_far {
        with_view(|page| {
            page.rehover = true;
        });
    } else {
        click_at(ctx, x, y);
    }
    redraw(&ui);
}

/// The arrow keys and the pointer drag step the orbit by `(dx, dy)` logical pixels.
pub(super) fn orbit(ctx: &Ctx, dx: f32, dy: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        let drag = page.orbit.unwrap_or_else(|| OrbitDrag::begin(page.camera));
        page.camera = drag.step(page.camera, dx, dy);
    });
    redraw(&ui);
    crate::editor::guide::raise(ctx, ROUGH_VIEW_MOVED);
}

/// A wheel tick (or Plus / Minus): zoom, at half size until the view is still.
pub(super) fn zoom(ctx: &Ctx, delta: f32) {
    if delta == 0.0 {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        page.camera.distance = zoom_step(page.camera.distance, delta, SCENE_RADIUS, FreeBand::FULL);
        page.dragging = true;
        page.rehover = true;
    });
    restart_idle(ctx);
    redraw(&ui);
    crate::editor::guide::raise(ctx, ROUGH_VIEW_MOVED);
}

/// A drag starts without a pointer position (an arrow key press): no hover while the view moves.
pub(super) fn drag_begin(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        page.dragging = true;
        page.hover = Hover::None;
        page.orbit = Some(OrbitDrag::begin(page.camera));
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_view_hint("".into());
    show_tip(&model, None, (0.0, 0.0));
}

/// Key-driven movement ended: the full-size frame, and the pointer looks at what is under it
/// again.
pub(super) fn drag_end(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        page.dragging = false;
        page.orbit = None;
        page.rehover = true;
    });
    redraw(&ui);
}

/// A double-click on empty space, or Reset: the standard view.
pub(super) fn reset_view(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        page.camera = reset_pose(aspect_of(page.area));
        page.rehover = true;
    });
    redraw(&ui);
    crate::editor::guide::raise(ctx, ROUGH_VIEW_MOVED);
}

/// A view button: 0 Front, 1 Top, 2 Side, 3 Reset.
pub(super) fn preset(ctx: &Ctx, kind: i32) {
    if kind == 3 {
        reset_view(ctx);
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        let aspect = aspect_of(page.area);
        page.camera = preset_pose(kind, page.camera, aspect);
        page.rehover = true;
    });
    redraw(&ui);
    crate::editor::guide::raise(ctx, ROUGH_VIEW_MOVED);
}

/// A pointer event of the picture (see `RoughPlanModel.view-pointer`).
pub(super) fn on_pointer(ctx: &Ctx, kind: i32, x: f32, y: f32, buttons: f32) {
    match kind {
        POINTER_PRESS => press(ctx, x, y),
        POINTER_MOVE => {
            if with_view(|page| page.press.held) {
                drag_move(ctx, x, y);
            } else if let Some(ui) = ctx.ui.upgrade() {
                hover_at(&ui, x, y);
            }
        }
        POINTER_RELEASE => release(ctx, x, y),
        POINTER_SCROLL => zoom(ctx, buttons),
        POINTER_DOUBLE_CLICK => double_click(ctx, x, y),
        POINTER_LEAVE => {
            if let Some(ui) = ctx.ui.upgrade() {
                hover_at(&ui, x, y);
            }
        }
        _ => {}
    }
}
