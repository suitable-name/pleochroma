//! The Crystal Axis handle drag in the Render, Solid and Diagram views: a press on the round
//! marker at the axis line's upper end (or the Second Axis handle of a biaxial stone) turns
//! the axis, one gesture is one undo step, Escape puts it back.
//!
//! The math is the shared `pleochroma_editor::manipulate::crystal_axis`: [`handle_at`] picks
//! the handle under the pointer from the overlay's last placed lines
//! (`ViewsState::axis_lines`, in the view's logical coordinates), [`begin`] captures one
//! gesture as an [`AxisDrag`], and [`AxisDrag::effects_at`] is the effects a pick-frame
//! pointer point asks for. This module is the web wiring around it:
//!
//! - `CrystalAxisModel.pressed` ([`pressed`]): a hit starts the drag at the page clock
//!   (`coalesce_now`) and sets `dragging`; the press then neither orbits, pans nor selects.
//!   The grab needs the guide's design-settings lock open and, on the Render tab, the
//!   picture linked to the design ([`handle_grab_allowed`]); a locked press shows
//!   `GuideModel.locked-hint` and lets the press fall through.
//! - `drag-move` ([`move_to`]): the newest logical pointer point goes into the 16 ms intent
//!   queue ([`super::queue`]); [`apply_point`] turns it into the new effects and writes them
//!   as one `Edit::SetRenderEffects` coalesced under `AXIS_DRAG_COALESCE_KEY` at the
//!   gesture's own clock reading (`AxisDrag::gesture_now`), so a pointer held still past the
//!   coalescing window never splits the gesture.
//! - `drag-end` ([`end`]): flushes the newest point, ends the coalescing run, raises
//!   `CRYSTAL_AXIS_DRAGGED` when the gesture wrote a turn of the axis in the lesson step it
//!   started in, and shows the overlay for the session.
//! - A queued point is dropped when another edit or a design replacement moved the design
//!   (with a message), or when the view the drag started in was left.
//! - `drag-cancel` ([`cancel`]): Escape (or a cancelled pointer) undoes the gesture's one
//!   step with [`super::drag::undo_gesture`] (the same toasts as the facet handle drag),
//!   raises `CRYSTAL_AXIS_DRAG_CANCELLED`, and a gesture that applied nothing only ends
//!   the run.
//! - `hover` / `hover-left` ([`hover`], [`hover_left`]): light the handle under the pointer
//!   and show `AXIS_HANDLE_HINT` or `SECOND_HANDLE_HINT` in the manipulate hint line; the
//!   hint is cleared back to the resting hint after the gesture.
//!
//! The pointer coordinates are the view's logical ones: the Solid and Render pointers
//! directly, the Diagram view's unzoomed pointer. `AxisDrag::effects_at` takes a pick-frame
//! point, so the pointer is mapped through the same `image-fit: contain` placement the
//! picture is drawn with before it reaches the editor crate.

use super::{VIEWS, drag, queue, set_hint, slice, with_views};
use crate::{
    AppModel, AppWindow, CrystalAxisModel, GuideModel, ManipulateModel,
    app::{
        Ctx, coalesce_now,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    editor::{guide::raise, inspector::finish_no_tier},
    render::live,
    views::{SOLID_TAB, axis_overlay, state::ViewsState},
};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::{
    guide::viewing_events::{CRYSTAL_AXIS_DRAG_CANCELLED, CRYSTAL_AXIS_DRAGGED},
    manipulate::{
        DesignChange, GestureAnchor, ScreenSize,
        crystal_axis::{
            AXIS_DRAG_COALESCE_KEY, AXIS_HANDLE_HINT, AxisDrag, AxisHandle, AxisView,
            LENGTH_FRACTION, SECOND_HANDLE_HINT, begin, handle_at, handle_grab_allowed,
            traced_length, view_of,
        },
        handle_hit_radius, zoomed_hit_radius,
    },
    stone_look::effects_edit,
};
use pleochroma_solid::preview::view::{ContainFit, contain_fit};
use pleochroma_web_core::stone_tab::stone_material;
use slint::{ComponentHandle, SharedString};

/// The Render tab's index in `AppModel.view-tab`.
const RENDER_TAB: i32 = 0;

/// The Diagram tab's index in `AppModel.view-tab`.
const DIAGRAM_TAB: i32 = 2;

/// What a Crystal Axis drag maps the pointer through: the pick-frame view the axis is
/// projected with, the axis length in model units, and the `image-fit: contain` placement
/// from the view's logical pointer coordinates into that pick frame.
struct DragFrame {
    view: AxisView,
    length: f32,
    fit: ContainFit,
}

/// The model's handle index: `0` the Crystal Axis, `1` the Second Axis.
const fn handle_index(handle: AxisHandle) -> i32 {
    match handle {
        AxisHandle::Axis => 0,
        AxisHandle::Second => 1,
    }
}

/// The hint of a handle, as the manipulate hint line shows it while the pointer is over it.
const fn handle_hint(handle: AxisHandle) -> &'static str {
    match handle {
        AxisHandle::Axis => AXIS_HANDLE_HINT,
        AxisHandle::Second => SECOND_HANDLE_HINT,
    }
}

/// The active view's zoom for the handle hit radius: the Diagram view's `view-zoom` (its
/// markers keep their size on screen while its positions scale), `1.0` in the Solid and
/// Render views.
fn view_zoom(ui: &AppWindow) -> f32 {
    if ui.global::<AppModel>().get_view_tab() == DIAGRAM_TAB {
        let zoom = ui.global::<CrystalAxisModel>().get_view_zoom();
        if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        }
    } else {
        1.0
    }
}

/// The handle under the logical view point `(x, y)`: the overlay's last placed lines
/// (`ViewsState::axis_lines`, in the view's logical coordinates) and the shared [`handle_at`]
/// with the shared grab radius ([`handle_hit_radius`] times the drawn handle scale, shrunk by
/// the Diagram view's zoom with [`zoomed_hit_radius`] so the grab area keeps its on-screen
/// size).
fn handle_under(ui: &AppWindow, views: &ViewsState, x: f32, y: f32) -> Option<AxisHandle> {
    let lines = views.axis_lines.as_ref()?;
    let scale = ui.global::<ManipulateModel>().get_handle_scale();
    let radius = zoomed_hit_radius(handle_hit_radius(scale), view_zoom(ui));
    handle_at(lines, (x, y), radius)
}

/// The active tab's drag frame: the shared camera over the render target while the Render
/// tab is linked, else the shown Solid or Diagram frame (`view_of`). `None` when the tab has
/// no picture the axis is placed over, or the Render tab is unlinked.
fn drag_view(ui: &AppWindow, app: &WebApp, views: &ViewsState) -> Option<DragFrame> {
    match ui.global::<AppModel>().get_view_tab() {
        RENDER_TAB => render_drag_frame(app, views),
        tab if tab == SOLID_TAB => frame_drag_frame(views, false),
        tab if tab == DIAGRAM_TAB => frame_drag_frame(views, true),
        _ => None,
    }
}

/// The Render tab's drag frame: the camera and size of the picture on screen
/// (`live::picture_pose`) and the letterbox mapping from the Render view's logical
/// coordinates into it. Only while Linked to Design is on.
fn render_drag_frame(app: &WebApp, views: &ViewsState) -> Option<DragFrame> {
    if !app.settings.link_material {
        return None;
    }
    let (pose, pixels) = live::picture_pose(app);
    let camera = pose.camera().ok()?;
    let size = (pixels.0 as f32, pixels.1 as f32);
    let fit = contain_fit(
        app.render_view_size.0,
        app.render_view_size.1,
        pixels.0,
        pixels.1,
    )?;
    let length = traced_length(
        Some(LENGTH_FRACTION * f64_to_f32(views.radius())),
        pose.distance,
    );
    Some(DragFrame {
        view: AxisView::Camera {
            camera,
            size: ScreenSize::new(size.0, size.1),
            offset: (0.0, 0.0),
        },
        length,
        fit,
    })
}

/// The Solid or Diagram tab's drag frame: the last shown frame's camera (or the Diagram's
/// profile panel) in the raster's own pixels, and the letterbox mapping from the view's
/// logical coordinates into it.
fn frame_drag_frame(views: &ViewsState, diagram: bool) -> Option<DragFrame> {
    let geometry = views.geometry.as_ref()?;
    if geometry.diagram.is_some() != diagram {
        return None;
    }
    let (view, length) = view_of(geometry)?;
    let fit = contain_fit(
        views.view_size.0,
        views.view_size.1,
        geometry.size.0,
        geometry.size.1,
    )?;
    Some(DragFrame { view, length, fit })
}

/// `CrystalAxisModel.pressed`: a left press at the logical view point `(x, y)`; returns
/// whether it grabbed a handle. On a hit, when [`handle_grab_allowed`] holds for the guide's
/// design-settings lock and the Render tab's link, the gesture starts ([`begin`] at
/// `coalesce_now`) and `dragging` is set, so the press neither orbits, pans nor selects. A
/// locked press shows `GuideModel.locked-hint` and returns false.
fn pressed(ui: &AppWindow, ctx: &Ctx, x: f32, y: f32) -> bool {
    let model = ui.global::<CrystalAxisModel>();
    if !model.get_overlay_visible() {
        return false;
    }
    let Some(handle) = VIEWS.with(|cell| handle_under(ui, &cell.borrow(), x, y)) else {
        return false;
    };
    let allows = ui.global::<GuideModel>().invoke_allows_design_settings();
    let linked = ui.global::<AppModel>().get_view_tab() != RENDER_TAB || model.get_render_linked();
    if !handle_grab_allowed(allows, linked) {
        let locked = ui.global::<GuideModel>().get_locked_hint();
        set_hint(ui, locked.as_str());
        return false;
    }
    // A press that hits no handle settles nothing.
    if !crate::editor::settle_in_place(ctx) {
        return false;
    }
    let started = {
        let Ok(app) = ctx.state.try_borrow() else {
            return false;
        };
        let Some(design_state) = app.design.as_ref() else {
            return false;
        };
        let Some(material) = stone_material(&design_state.session.design, &app.custom_materials)
        else {
            return false;
        };
        VIEWS.with(|cell| {
            let mut views = cell.borrow_mut();
            let Some(frame) = drag_view(ui, &app, &views) else {
                return false;
            };
            let pick = frame.fit.to_image(x, y);
            let Some(drag) = begin(
                handle,
                &design_state.session.design.render_effects,
                &material,
                &frame.view,
                frame.length,
                (pick.0, pick.1),
                coalesce_now(),
            ) else {
                return false;
            };
            views.manip.axis_drag = Some(drag);
            views.manip.axis_drag_generation = None;
            views.manip.axis_drag_tab = ui.global::<AppModel>().get_view_tab();
            views.manip.axis_drag_step = guide_step(ui);
            views.manip.axis_drag_anchor =
                GestureAnchor::new(app.design_epoch, design_state.session.current_generation());
            true
        })
    };
    if !started {
        return false;
    }
    // The gesture is its own undo step: an earlier edit must not absorb it.
    drag::end_coalesce_run(ctx);
    model.set_dragging(true);
    model.set_hovered(handle_index(handle));
    with_views(|views| views.manip.axis_hint_active = true);
    set_hint(ui, handle_hint(handle));
    true
}

/// Applies `drag`'s newest logical pointer point to the design: `Some(Ok(Some(generation)))`
/// after a written edit, `Some(Ok(None))` when the effects already are what the pointer
/// asks for, `Some(Err)` for a refused edit, and `None` when no design, material, drag frame
/// or direction is there.
fn apply_to_design(
    ctx: &Ctx,
    drag: &AxisDrag,
    point: (f32, f32),
) -> Option<Result<Option<u64>, String>> {
    let ui = ctx.ui.upgrade()?;
    let mut borrowed = ctx.state.try_borrow_mut().ok()?;
    let app = &mut *borrowed;
    let frame = VIEWS.with(|cell| drag_view(&ui, app, &cell.borrow()))?;
    let custom = &app.custom_materials;
    let design_state = app.design.as_mut()?;
    let material = stone_material(&design_state.session.design, custom)?;
    let session = &mut design_state.session;
    let pick = frame.fit.to_image(point.0, point.1);
    let effects = drag.effects_at(&material, &frame.view, frame.length, (pick.0, pick.1))?;
    let Some(edit) = effects_edit(&session.design, effects) else {
        return Some(Ok(None));
    };
    Some(
        session
            .apply_coalescing(edit, AXIS_DRAG_COALESCE_KEY, drag.gesture_now)
            .map(|change| Some(change.generation))
            .map_err(|error| error.to_string()),
    )
}

/// What happened to the design under the axis drag ([`DesignChange::Replaced`] or
/// [`DesignChange::Edited`]), `None` while it is still the drag's. A borrowed app cannot say,
/// and nothing moved while it is.
fn design_moved(ctx: &Ctx) -> Option<DesignChange> {
    let (anchor, applied) = with_views(|views| {
        (
            views.manip.axis_drag_anchor,
            views.manip.axis_drag_generation,
        )
    });
    let app = ctx.state.try_borrow().ok()?;
    app.generation()
        .map_or(Some(DesignChange::Replaced), |generation| {
            anchor.change(applied, app.design_epoch, generation)
        })
}

/// Ends an axis drag whose design changed underneath it: it is not put back, and the
/// cutter is told.
fn stop_moved(ctx: &Ctx, change: DesignChange) {
    retire(ctx);
    show_message(ctx, MessageKind::Info, change.stopped_toast());
}

/// Drops the axis drag and its pending point, keeping what it already applied.
fn retire(ctx: &Ctx) {
    with_views(|views| {
        views.manip.axis_drag = None;
        views.manip.axis_drag_generation = None;
    });
    queue::clear();
    drag::end_coalesce_run(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        finish_ui(&ui);
    }
}

/// Whether the view the drag started in is no longer the shown one: its pointer points mean
/// nothing in another view's picture.
fn view_left(ctx: &Ctx) -> bool {
    let started = with_views(|views| views.manip.axis_drag_tab);
    ctx.ui
        .upgrade()
        .is_some_and(|ui| ui.global::<AppModel>().get_view_tab() != started)
}

/// The running lesson and step, which a completed drag is credited to only while they are
/// the ones it started in.
fn guide_step(ui: &AppWindow) -> (SharedString, i32) {
    let guide = ui.global::<GuideModel>();
    (guide.get_guide_id(), guide.get_step_index())
}

/// Whether the gesture `drag` left the design's axis lines elsewhere than it found them.
fn turned(ctx: &Ctx, drag: &AxisDrag) -> bool {
    let Ok(app) = ctx.state.try_borrow() else {
        return false;
    };
    let Some(design_state) = app.design.as_ref() else {
        return false;
    };
    let design = &design_state.session.design;
    stone_material(design, &app.custom_materials)
        .is_some_and(|material| drag.turned(&material, &design.render_effects))
}

/// The queue's drain for a Crystal Axis drag: applies the newest pointer point of this
/// frame, then ends in `finish_no_tier` and an overlay refresh.
pub(super) fn apply_point(ctx: &Ctx, point: (f32, f32)) {
    let Some(drag) = with_views(|views| views.manip.axis_drag.take()) else {
        return;
    };
    if let Some(change) = design_moved(ctx) {
        stop_moved(ctx, change);
        return;
    }
    if view_left(ctx) {
        retire(ctx);
        return;
    }
    let outcome = apply_to_design(ctx, &drag, point);
    let generation = match &outcome {
        Some(Ok(Some(generation))) => Some(*generation),
        _ => None,
    };
    with_views(|views| {
        if let Some(generation) = generation {
            views.manip.axis_drag_generation = Some(generation);
        }
        views.manip.axis_drag = Some(drag);
    });
    match outcome {
        Some(Ok(Some(_))) => {
            finish_no_tier(ctx);
            axis_overlay::refresh(ctx);
        }
        Some(Err(message)) => show_message(ctx, MessageKind::Error, &message),
        Some(Ok(None)) | None => {}
    }
}

/// `CrystalAxisModel.drag-move`: posts the logical pointer point into the 16 ms intent
/// queue, so a burst of pointer moves applies once per frame.
fn move_to(ctx: &Ctx, x: f32, y: f32) {
    let dragging = with_views(|views| views.manip.axis_drag.is_some());
    if dragging {
        queue::post_axis(ctx, (x, y));
    }
}

/// `CrystalAxisModel.drag-end`: flushes the newest pointer point, ends the coalescing run,
/// clears the lit handle and its hint, raises `CRYSTAL_AXIS_DRAGGED` and shows the overlay
/// for the session.
fn end(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let requested = queue::take_axis();
    let active = with_views(|views| views.manip.axis_drag.is_some());
    queue::clear();
    if !active {
        return;
    }
    // A design that moved keeps nothing of the gesture to announce.
    if let Some(change) = design_moved(ctx) {
        stop_moved(ctx, change);
        return;
    }
    if let Some(point) = requested {
        apply_point(ctx, point);
    }
    let (gesture, applied, step) = with_views(|views| {
        (
            views.manip.axis_drag.take(),
            views.manip.axis_drag_generation.take(),
            std::mem::take(&mut views.manip.axis_drag_step),
        )
    });
    // The flush above may have retired the gesture.
    let Some(gesture) = gesture else {
        return;
    };
    drag::end_coalesce_run(ctx);
    finish_ui(&ui);
    // Only a turn that was written counts, for the step it was made in.
    if applied.is_some() && step == guide_step(&ui) && turned(ctx, &gesture) {
        raise(ctx, CRYSTAL_AXIS_DRAGGED);
    }
    axis_overlay::show_for_session(ctx);
}

/// `CrystalAxisModel.drag-cancel`: Escape (or a cancelled pointer) while a handle is held.
/// Undoes the gesture's one step when it applied any, with the same toasts as the facet
/// handle drag; a gesture that applied nothing only ends the run. Clears the lit handle and
/// its hint, then raises `CRYSTAL_AXIS_DRAG_CANCELLED`.
fn cancel(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some((anchor, generation)) = with_views(|views| {
        views.manip.axis_drag.take()?;
        Some((
            views.manip.axis_drag_anchor,
            views.manip.axis_drag_generation.take(),
        ))
    }) else {
        return;
    };
    queue::clear();
    drag::undo_gesture(ctx, anchor, generation);
    finish_ui(&ui);
    raise(ctx, CRYSTAL_AXIS_DRAG_CANCELLED);
}

/// Ends the gesture on the model: the handle is no longer dragged or lit and the manipulate
/// hint line goes back to what it shows at rest.
fn finish_ui(ui: &AppWindow) {
    let model = ui.global::<CrystalAxisModel>();
    model.set_dragging(false);
    model.set_hovered(-1);
    with_views(|views| {
        if std::mem::take(&mut views.manip.axis_hint_active)
            && !views.manip.hover_hint_active
            && views.manip.hovered.is_none()
        {
            slice::resting_hint(ui, views);
        }
    });
}

/// Lights `handle`'s marker (`None` clears it) and shows its hint in the manipulate hint
/// line; a hint this module wrote is cleared back to the resting hint when the pointer
/// leaves the handle.
fn apply_hover(ui: &AppWindow, handle: Option<AxisHandle>) {
    let model = ui.global::<CrystalAxisModel>();
    let index = handle.map_or(-1, handle_index);
    if model.get_hovered() == index {
        return;
    }
    let was_lit = model.get_hovered() >= 0;
    model.set_hovered(index);
    if let Some(handle) = handle {
        with_views(|views| views.manip.axis_hint_active = true);
        set_hint(ui, handle_hint(handle));
    } else {
        with_views(|views| {
            let axis_hint_shown = std::mem::take(&mut views.manip.axis_hint_active);
            if (axis_hint_shown || was_lit)
                && !views.manip.hover_hint_active
                && views.manip.hovered.is_none()
            {
                slice::resting_hint(ui, views);
            }
        });
    }
}

/// `CrystalAxisModel.hover`: the pointer moved with no drag in progress; lights the handle
/// under it and shows what dragging it does.
fn hover(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<CrystalAxisModel>().get_dragging() {
        return;
    }
    let handle = VIEWS.with(|cell| handle_under(&ui, &cell.borrow(), x, y));
    apply_hover(&ui, handle);
}

/// `CrystalAxisModel.hover-left`: the pointer left the view, so no handle is lit.
fn hover_left(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<CrystalAxisModel>().get_dragging() {
        return;
    }
    apply_hover(&ui, None);
}

/// Wires the `CrystalAxisModel` pointer callbacks of the handle hover and drag.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<CrystalAxisModel>();
    let weak = ui.as_weak();
    let c = ctx.clone();
    model.on_pressed(move |x, y| weak.upgrade().is_some_and(|ui| pressed(&ui, &c, x, y)));
    let c = ctx.clone();
    model.on_hover(move |x, y| hover(&c, x, y));
    let c = ctx.clone();
    model.on_hover_left(move || hover_left(&c));
    let c = ctx.clone();
    model.on_drag_move(move |x, y| move_to(&c, x, y));
    let c = ctx.clone();
    model.on_drag_end(move || end(&c));
    let c = ctx.clone();
    model.on_drag_cancel(move || cancel(&c));
}
