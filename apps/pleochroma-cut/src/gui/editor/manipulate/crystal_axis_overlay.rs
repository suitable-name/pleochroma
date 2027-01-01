//! The Crystal Axis drawn over the stone, with its drag handle(s) (`CrystalAxisModel`).
//!
//! The geometry and the drag are the shared `pleochroma_editor::manipulate::crystal_axis`,
//! the same the browser runs: the line through the stone's centre with its handle, the Second
//! Axis, the Y (beta) direction and the optic axes of a biaxial stone, the handle hit test and
//! the gesture. It is drawn in every view that has a rendered frame (the solid raster's camera,
//! which a Stone Pose turns by the inverse pose so that it matches the posed picture of the
//! path tracer) and on the Diagram's profile panel. This module is the desktop wiring: it
//! keeps the placed lines in the Slint model, maps pointer positions into the frame and puts
//! the gesture's effects into the Stone-tab controls (the same path as the sliders: one
//! debounced commit, one undo step; Escape puts the axis back). A handle cannot be grabbed while
//! a lesson locks the design settings or the picture is not the open design's
//! (`handle_grab_allowed`, the rule the browser asks too).
//!
//! All positions go to the model in the viewport's LOGICAL coordinates (UNZOOMED in the Diagram
//! view, like the facet handles).

use super::{SESSION, Shared, drag::epoch_of, set_hint};
use crate::{
    CrystalAxisModel, GuideModel, MainWindow, ManipulateModel, RenderEffectsModel, SilkLine,
    ViewportModel,
    gui::{
        editor::callbacks::{map_to_pick_coordinates, pick_margin, pick_scale},
        messages::MessageKind,
        model_sync::push_rows,
        render::{
            crystal_axis_ui::{self, TracedStone},
            physics_effects_ui,
        },
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_editor::{
    crystal_axis::effective_axes,
    guide::viewing_events::{CRYSTAL_AXIS_DRAG_CANCELLED, CRYSTAL_AXIS_DRAGGED},
    manipulate::{
        DesignChange, GestureAnchor,
        crystal_axis::{
            AXIS_HANDLE_HINT, AxisDrag, AxisHandle, AxisView, PlacedLine, SECOND_HANDLE_HINT,
            axis_lines, begin, handle_at_tips, handle_grab_allowed, view_of,
        },
        handle_hit_radius,
    },
};
use pleochroma_solid::preview::FrameGeometry;
use slint::{ComponentHandle as _, ModelRc, SharedString};
use std::{sync::PoisonError, time::Duration};

#[cfg(test)]
mod tests;

/// `line` as the model's plain line struct.
const fn silk_line(line: &PlacedLine) -> SilkLine {
    SilkLine {
        x0: line.from.0,
        y0: line.from.1,
        x1: line.to.0,
        y1: line.to.1,
    }
}

/// Shows `lines` in the list `current`, changing the rows in place.
pub(super) fn show_lines(
    current: &ModelRc<SilkLine>,
    lines: &[PlacedLine],
    set: impl FnOnce(ModelRc<SilkLine>),
) {
    push_rows(current, lines.iter().map(silk_line).collect(), set);
}

/// The model's handle index: `0` the Crystal Axis, `1` the Second Axis, else none.
const fn handle_of(kind: i32) -> Option<AxisHandle> {
    match kind {
        0 => Some(AxisHandle::Axis),
        1 => Some(AxisHandle::Second),
        _ => None,
    }
}

/// What a drag started from.
#[derive(Debug, Clone)]
struct DragStart {
    /// The shared gesture, holding the effects to put back on Escape.
    drag: AxisDrag,
    /// The turn control's value, which keeps its place while the Second Axis is not set.
    second_deg: f32,
    /// The design and edit the press found.
    anchor: GestureAnchor,
}

crate::gui::window_local::window_local! {
    static DRAG: Option<DragStart>, holds: |_| false;
}

/// Starts a drag of the Crystal Axis handle without a window, for the release test.
#[cfg(test)]
pub(super) fn hold_drag_for_test() {
    DRAG.with_mut(|drag| {
        *drag = Some(DragStart {
            drag: AxisDrag {
                handle: AxisHandle::Axis,
                start: StoneRenderEffects::default(),
                near: true,
                gesture_now: Duration::ZERO,
            },
            second_deg: 0.0,
            anchor: GestureAnchor::default(),
        });
    });
}

/// Whether a drag of the Crystal Axis handle is held.
#[cfg(test)]
pub(super) fn drag_is_held() -> bool {
    DRAG.peek(Option::is_some)
}

/// What the overlay is drawn and dragged with right now.
struct Shown {
    view: AxisView,
    length: f32,
    material: GemMaterial,
    effects: StoneRenderEffects,
}

/// The view the overlay is drawn and dragged in: the frame's own, shifted by the letterbox
/// `margin` (frame pixels) the picture sits at in the viewport.
fn placed_view(geometry: &FrameGeometry, margin: (f32, f32)) -> Option<(AxisView, f32)> {
    let (view, length) = view_of(geometry)?;
    Some((view.with_offset(margin), length))
}

/// The material the render context traces. The lock is released before the answer is used.
fn traced_material(ctx: &Shared) -> Option<GemMaterial> {
    let render = ctx
        .render_ctx
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    crystal_axis_ui::resolved_material(&render)
}

/// The current view, material and effects, if the overlay applies.
fn current(ui: &MainWindow, ctx: &Shared) -> Option<Shown> {
    if !ui.global::<CrystalAxisModel>().get_show_axis() {
        return None;
    }
    shown_with(ui, ctx, traced_material(ctx)?)
}

/// The current view and effects with `material`, if there is a frame to draw on.
fn shown_with(ui: &MainWindow, ctx: &Shared, material: GemMaterial) -> Option<Shown> {
    let geometry = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()?;
    let (view, length) = placed_view(&geometry, pick_margin(ui))?;
    Some(Shown {
        view,
        length,
        material,
        effects: crystal_axis_ui::control_effects(ui),
    })
}

/// Works out the Stone tab's derived state and remembers the stone it was worked out from.
fn refresh_derived(ui: &MainWindow, ctx: &Shared) {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_axis_refresh();
    crystal_axis_ui::refresh_section(ui, &ctx.render_ctx);
    physics_effects_ui::refresh(ui, &ctx.render_ctx);
    let stone = TracedStone::of(
        &ctx.render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
    );
    SESSION.with_mut(|session| session.traced_stone = Some(stone));
}

/// Hides the overlay's lines and markers.
fn hide_lines(ui: &MainWindow) {
    let model = ui.global::<CrystalAxisModel>();
    show_lines(&model.get_third_lines(), &[], |rows| {
        model.set_third_lines(rows);
    });
    show_lines(&model.get_optic_lines(), &[], |rows| {
        model.set_optic_lines(rows);
    });
    model.set_overlay_visible(false);
    model.set_second_visible(false);
    let effects = ui.global::<RenderEffectsModel>();
    show_lines(&effects.get_silk_lines(), &[], |rows| {
        effects.set_silk_lines(rows);
    });
}

/// Places the lines of both overlays (the editor's and the read-only one) for the frame and the
/// controls as they are.
fn place_lines(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<CrystalAxisModel>();
    if !model.get_show_axis() {
        super::live_crystal_axis::place(ui, ctx, None);
        hide_lines(ui);
        return;
    }
    let material = traced_material(ctx);
    super::live_crystal_axis::place(ui, ctx, material.as_ref());
    let placed = material
        .and_then(|material| shown_with(ui, ctx, material))
        .and_then(|shown| {
            let axes = effective_axes(&shown.effects, &shown.material)?;
            // The silk directions ride this overlay (`RenderEffectsModel.show_silk_directions`).
            let silk = physics_effects_ui::silk_directions(ui, &shown.material);
            axis_lines(&shown.view, shown.length, &axes, &silk, pick_scale(ui))
        });
    let Some(lines) = placed else {
        hide_lines(ui);
        return;
    };
    show_lines(&model.get_third_lines(), &lines.third, |rows| {
        model.set_third_lines(rows);
    });
    show_lines(&model.get_optic_lines(), &lines.optic, |rows| {
        model.set_optic_lines(rows);
    });
    let effects = ui.global::<RenderEffectsModel>();
    show_lines(&effects.get_silk_lines(), &lines.silk, |rows| {
        effects.set_silk_lines(rows);
    });
    model.set_axis_x0(lines.axis.from.0);
    model.set_axis_y0(lines.axis.from.1);
    model.set_axis_x1(lines.axis.to.0);
    model.set_axis_y1(lines.axis.to.1);
    model.set_axis_tip_x(lines.axis.tip.0);
    model.set_axis_tip_y(lines.axis.tip.1);
    if let Some(second) = &lines.second {
        model.set_second_x0(second.from.0);
        model.set_second_y0(second.from.1);
        model.set_second_x1(second.to.0);
        model.set_second_y1(second.to.1);
        model.set_second_tip_x(second.tip.0);
        model.set_second_tip_y(second.tip.1);
    }
    model.set_second_visible(lines.second.is_some());
    model.set_overlay_visible(true);
}

/// Recomputes the Stone tab's derived state and the lines: an input of the Crystal Axis
/// changed (`CrystalAxisModel.overlay_changed`).
pub(super) fn refresh(ui: &MainWindow, ctx: &Shared) {
    refresh_derived(ui, ctx);
    place_lines(ui, ctx);
}

/// A frame landed: places the lines, and works out the Stone tab's derived state only when the
/// stone is not the one it shows.
pub(super) fn on_frame(ui: &MainWindow, ctx: &Shared) {
    let still = {
        let render = ctx
            .render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        SESSION.with(|session| {
            session
                .traced_stone
                .as_ref()
                .is_some_and(|stone| stone.is_still(&render))
        })
    };
    if !still {
        refresh_derived(ui, ctx);
    }
    place_lines(ui, ctx);
}

/// The handle under the logical pointer `(x, y)`: 0 the Crystal Axis, 1 the Second Axis.
fn hit(ui: &MainWindow, x: f32, y: f32) -> i32 {
    let model = ui.global::<CrystalAxisModel>();
    if !model.get_overlay_visible() {
        return -1;
    }
    // The tips are logical coordinates, so the facet handles' radius applies as it is; in the
    // zoomed Diagram view the marker keeps its size on screen, so the radius shrinks with the
    // zoom exactly as the facet handles' does.
    let radius = super::diagram::hit_radius(
        ui,
        handle_hit_radius(ui.global::<ManipulateModel>().get_handle_scale()),
    );
    let second = model
        .get_second_visible()
        .then(|| (model.get_second_tip_x(), model.get_second_tip_y()));
    match handle_at_tips(
        (model.get_axis_tip_x(), model.get_axis_tip_y()),
        second,
        (x, y),
        radius,
    ) {
        Some(AxisHandle::Axis) => 0,
        Some(AxisHandle::Second) => 1,
        None => -1,
    }
}

/// `CrystalAxisModel.hit_test`.
pub(super) fn hit_test(ui: &MainWindow, x: f32, y: f32) -> i32 {
    hit(ui, x, y)
}

/// Why the axis handles cannot be grabbed now, `None` when they can.
fn locked_hint(ui: &MainWindow) -> Option<SharedString> {
    let guide = ui.global::<GuideModel>();
    let follows_design = !ui.global::<ViewportModel>().get_view_only();
    (!handle_grab_allowed(guide.invoke_allows_design_settings(), follows_design))
        .then(|| guide.get_locked_hint())
}

/// `CrystalAxisModel.hover`.
pub(super) fn hover(ui: &MainWindow, ctx: &Shared, x: f32, y: f32) {
    if ui.global::<CrystalAxisModel>().get_dragging() {
        return;
    }
    let kind = hit(ui, x, y);
    let model = ui.global::<CrystalAxisModel>();
    if model.get_hovered() != kind {
        model.set_hovered(kind);
        let Some(handle) = handle_of(kind) else {
            // Also right when the pointer went straight onto a facet handle: its hint stays.
            super::rest_the_hint_line(ui, ctx);
            return;
        };
        // A locked handle says why before the press does.
        let text = locked_hint(ui).unwrap_or_else(|| {
            SharedString::from(match handle {
                AxisHandle::Axis => AXIS_HANDLE_HINT,
                AxisHandle::Second => SECOND_HANDLE_HINT,
            })
        });
        set_hint(ui, &text);
    }
}

/// `CrystalAxisModel.drag_begin`.
pub(super) fn drag_begin(ui: &MainWindow, ctx: &Shared, kind: i32, x: f32, y: f32) {
    // Refused before anything is read or changed: the press falls through to the orbit.
    if let Some(locked) = locked_hint(ui) {
        set_hint(ui, &locked);
        return;
    }
    let (Some(handle), Some(shown)) = (handle_of(kind), current(ui, ctx)) else {
        return;
    };
    // While the editor state is in use the press is not granted: nobody could say later
    // whether the design is still this one.
    let anchor = match ctx.state.try_borrow() {
        Ok(st) => GestureAnchor::new(epoch_of(&st), st.current_generation()),
        Err(_) => return,
    };
    let Some(drag) = begin(
        handle,
        &shown.effects,
        &shown.material,
        &shown.view,
        shown.length,
        map_to_pick_coordinates(ui, x, y),
        Duration::ZERO,
    ) else {
        return;
    };
    let axis_model = ui.global::<CrystalAxisModel>();
    let start = DragStart {
        second_deg: axis_model.get_second_deg(),
        drag,
        anchor,
    };
    // A press from As Material turns "Set for This Stone" on, seeded from what is shown. One
    // commit, so one undo step, carries the switch-on and every move of the gesture (a press
    // without a move still leaves the controls and the render in step).
    if let Some(seeded) = start.drag.seeded(&shown.material) {
        crystal_axis_ui::push_axis_controls(ui, &seeded);
        crystal_axis_ui::apply_controls(ui, &ctx.render_ctx);
    }
    DRAG.set(Some(start));
    axis_model.set_hovered(kind);
    axis_model.set_dragging(true);
}

/// What happened to the design since the press. `None` while it is the one the drag started on,
/// and while the editor state is in use: nothing can be said then.
fn design_change(ctx: &Shared, start: &DragStart) -> Option<DesignChange> {
    let st = ctx.state.try_borrow().ok()?;
    start
        .anchor
        .change(None, epoch_of(&st), st.current_generation())
}

/// Clears what the gesture showed: the lit handle and its hint.
fn end_gesture(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<CrystalAxisModel>();
    model.set_dragging(false);
    model.set_hovered(-1);
    // The line goes back to what applies without the handle.
    super::rest_the_hint_line(ui, ctx);
}

/// Ends a drag whose design changed underneath it and says so. No control is written: they
/// show the design that is open now. No lesson hears of it.
fn stop(ui: &MainWindow, ctx: &Shared, change: DesignChange) {
    end_gesture(ui, ctx);
    show_toast(ui, change.stopped_toast(), MessageKind::Info);
}

/// `CrystalAxisModel.drag_move`.
pub(super) fn drag_move(ui: &MainWindow, ctx: &Shared, x: f32, y: f32) {
    let Some(start) = DRAG.with(Clone::clone) else {
        return;
    };
    if let Some(change) = design_change(ctx, &start) {
        DRAG.set(None);
        stop(ui, ctx, change);
        return;
    }
    let Some(shown) = current(ui, ctx) else {
        return;
    };
    let Some(effects) = start.drag.effects_at(
        &shown.material,
        &shown.view,
        shown.length,
        map_to_pick_coordinates(ui, x, y),
    ) else {
        return;
    };
    // The watcher of the controls places the lines in the next pass of the event loop.
    crystal_axis_ui::push_axis_controls(ui, &effects);
    crystal_axis_ui::apply_controls(ui, &ctx.render_ctx);
}

/// Whether the controls show other axis lines than `drag` started with. A stone without a
/// material was not turned.
fn stone_was_turned(ui: &MainWindow, ctx: &Shared, drag: &AxisDrag) -> bool {
    traced_material(ctx)
        .is_some_and(|material| drag.turned(&material, &crystal_axis_ui::control_effects(ui)))
}

/// Ends the gesture; `keep` is `false` for Escape, which puts the controls back.
fn finish(ui: &MainWindow, ctx: &Shared, keep: bool) {
    let Some(start) = DRAG.take() else {
        return;
    };
    if let Some(change) = design_change(ctx, &start) {
        stop(ui, ctx, change);
        return;
    }
    end_gesture(ui, ctx);
    if keep {
        // Only a turn that was kept counts for a lesson.
        if stone_was_turned(ui, ctx, &start.drag) {
            raise(ui, CRYSTAL_AXIS_DRAGGED);
        }
        return;
    }
    ui.global::<CrystalAxisModel>()
        .set_second_deg(start.second_deg);
    crystal_axis_ui::push_axis_controls(ui, &start.drag.cancelled());
    crystal_axis_ui::apply_controls(ui, &ctx.render_ctx);
    raise(ui, CRYSTAL_AXIS_DRAG_CANCELLED);
}

/// `CrystalAxisModel.drag_end`.
pub(super) fn drag_end(ui: &MainWindow, ctx: &Shared) {
    finish(ui, ctx, true);
}

/// `CrystalAxisModel.drag_cancel`.
pub(super) fn drag_cancel(ui: &MainWindow, ctx: &Shared) {
    finish(ui, ctx, false);
}

/// Wires the overlay's `CrystalAxisModel` callbacks. Called from `setup_manipulate_callbacks`.
pub(super) fn setup(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<CrystalAxisModel>();
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    model.on_live_overlay_changed(move || {
        if let Some(ui) = weak.upgrade() {
            super::live_crystal_axis::refresh(&ui, &shared);
        }
    });
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    model.on_overlay_changed(move || {
        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &shared);
        }
    });
    let weak = ui.as_weak();
    model.on_hit_test(move |x, y| weak.upgrade().map_or(-1, |ui| hit_test(&ui, x, y)));
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    model.on_hover(move |x, y| {
        if let Some(ui) = weak.upgrade() {
            hover(&ui, &shared, x, y);
        }
    });
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    model.on_drag_begin(move |kind, x, y| {
        if let Some(ui) = weak.upgrade() {
            drag_begin(&ui, &shared, kind, x, y);
        }
    });
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    model.on_drag_move(move |x, y| {
        if let Some(ui) = weak.upgrade() {
            drag_move(&ui, &shared, x, y);
        }
    });
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    model.on_drag_end(move || {
        if let Some(ui) = weak.upgrade() {
            drag_end(&ui, &shared);
        }
    });
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    model.on_drag_cancel(move || {
        if let Some(ui) = weak.upgrade() {
            drag_cancel(&ui, &shared);
        }
    });
}
