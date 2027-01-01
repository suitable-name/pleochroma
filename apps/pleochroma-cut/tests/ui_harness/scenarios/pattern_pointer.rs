//! Scenarios: the Color Pattern window's pointer gestures on the Slice and its slice rail.
//!
//! The slice rail's accessible value is read through the window's accessibility tree (the
//! slider labelled "Slice position in percent"). GAP: its minimum, maximum and step are set in
//! `preview_panel.slint` too, but no harness helper reads those three properties, so only the
//! value is asserted here; `slint_shared_control_rules.rs` pins the three as text.

use super::{Scenario, existing_install, pattern_layers::layer_id};
use crate::support::{
    Ctx, SecondaryWindow, WindowView,
    app::{drain_events, pump, wait_until},
    effects::Credit,
};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, harness_effects::judges::canceled_drag, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, SharedString,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The accessible label of the slice rail.
const SLICE_RAIL: &str = "Slice position in percent";

/// The accessible value of the first element of `role` labelled `label`.
fn value_of(view: &WindowView, label: &str, role: AccessibleRole) -> Option<String> {
    view.by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(role))
        .and_then(|e| e.accessible_value())
        .map(|value| value.to_string())
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_drag_step_writes_one_row_and_the_geometry",
            seed: existing_install,
            run: a_drag_step_writes_one_row,
        },
        Scenario {
            name: "color_pattern_pointer",
            seed: existing_install,
            run: color_pattern_pointer,
        },
        Scenario {
            name: "undo_with_the_button_held_reshapes_no_other_layer",
            seed: existing_install,
            run: undo_with_the_button_held,
        },
    ]
}

/// The summaries of the layer list, top layer first.
fn summaries(model: &ColorPatternModel<'_>) -> Vec<SharedString> {
    model.get_zone_rows().iter().map(|row| row.summary).collect()
}

/// One event of the real pointer at `position`, then the work it queued.
fn send(window: &ColorPatternWindow, event: WindowEvent) {
    window.window().dispatch_event(event);
    drain_events();
    pump(300);
}

/// Presses the handle, moves it, presses Undo twice and moves on before the release. `place`
/// gives the pointer's position for a move by that fraction of the picture.
fn drag_and_undo(window: &ColorPatternWindow, place: impl Fn(f32) -> LogicalPosition) {
    let button = PointerEventButton::Left;
    let position = place(0.0);
    send(window, WindowEvent::PointerPressed { position, button });
    let position = place(0.05);
    send(window, WindowEvent::PointerMoved { position });
    let model = window.global::<ColorPatternModel>();
    model.invoke_undo();
    model.invoke_undo();
    pump(300);
    let position = place(0.1);
    send(window, WindowEvent::PointerMoved { position });
    send(window, WindowEvent::PointerReleased { position, button });
}

/// A handle drag writes the dragged row and its numbers; the rest of the window waits for the
/// release.
fn a_drag_step_writes_one_row(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        ctx.expect(false, "pattern-drag-step-opens", "the window did not open");
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_view_changed(1);
    model.invoke_select_layer(layer_id(&model, 0));
    pump(500);
    let Some(handle) = model.get_handle_points().row_data(0) else {
        ctx.expect(false, "pattern-drag-step-handle", "no handle");
        return;
    };
    let rows = model.get_zone_rows();
    let tiles = model.get_color_tiles();
    model.set_message("untouched".into());
    model.invoke_viewport_pointer(handle.x, handle.y, 0);
    model.invoke_viewport_pointer(handle.x + 0.1, handle.y, 1);
    pump(200);
    ctx.expect(
        model.get_zone_rows() == rows
            && model.get_color_tiles() == tiles
            && model.get_message() == "untouched"
            && !model.get_can_undo(),
        "pattern-drag-step",
        "a drag step presented more than it changed",
    );
    model.invoke_viewport_pointer(handle.x + 0.1, handle.y, 2);
    pump(300);
    ctx.expect(
        model.get_message().is_empty() && model.get_can_undo() && model.get_dirty(),
        "pattern-drag-release",
        "the release did not present the whole window",
    );
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("a Color Pattern drag step");
}

/// Two slabs of different sizes, the upper one moved below the other, then a handle drag with
/// Undo pressed twice while the button is down: the pattern is the one before the reorder and
/// the last move edits no layer.
fn undo_with_the_button_held(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        ctx.expect(false, "pattern-held-undo-opens", "the window did not open");
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_view_changed(1);
    let Some(slab) = model
        .get_shape_options()
        .iter()
        .position(|name| name == "Slab")
        .and_then(|at| i32::try_from(at).ok())
    else {
        ctx.expect(false, "pattern-held-undo-shapes", "no Slab in the shape list");
        return;
    };
    model.invoke_add_zone(slab);
    model.invoke_add_zone(slab);
    model.invoke_size_changed(40.0);
    pump(300);
    let wanted = summaries(&model);
    model.invoke_reorder_layer(layer_id(&model, 1), 0);
    pump(300);

    let handle = model.get_handle_points().row_data(0);
    let picture = Ctx::secondary_view(SecondaryWindow::ColorPattern)
        .and_then(|view| view.by_label("Pattern Preview").into_iter().next());
    let Some((handle, picture)) = handle.zip(picture) else {
        ctx.expect(false, "pattern-held-undo-handle", "no handle or no picture");
        return;
    };
    let (at, size) = (picture.absolute_position(), picture.size());
    drag_and_undo(&window, |moved| {
        LogicalPosition::new(
            (handle.x + moved).mul_add(size.width, at.x),
            (handle.y + moved).mul_add(size.height, at.y),
        )
    });
    let seen = summaries(&model);
    ctx.expect(
        seen == wanted,
        "pattern-held-undo",
        format!("the layers read {seen:?}, wanted {wanted:?}"),
    );
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("Color Pattern Undo during a drag");
}

/// A canceled slice drag ends like a release: later pointer motion without a new press
/// leaves the layer where the drag left it; the slice rail sets the position it shows.
fn color_pattern_pointer(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    ctx.expect(
        opened,
        "pattern-pointer-opens",
        "the Color Pattern window did not open",
    );
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    // The Slice view, on the top layer, which has a handle.
    model.invoke_view_changed(1);
    model.invoke_select_layer(layer_id(&model, 0));
    pump(500);
    let x_of =
        |model: &ColorPatternModel<'_>| model.get_handle_points().row_data(0).map(|h| (h.x, h.y));
    let Some((x0, y0)) = x_of(&model) else {
        ctx.expect(
            false,
            "pattern-pointer-handle",
            "the top layer offered no handle",
        );
        return;
    };
    // Press on the handle and drag it: the handle follows the pointer.
    let credit = Credit::callback("ColorPatternModel.viewport_pointer");
    model.invoke_viewport_pointer(x0, y0, 0);
    model.invoke_viewport_pointer(x0 + 0.12, y0, 1);
    pump(400);
    let dragged = x_of(&model);
    let moved = dragged.is_some_and(|(x, _)| (x - x0).abs() > 0.01);
    ctx.expect(
        moved,
        "pattern-pointer-drag",
        "dragging the handle did not move it",
    );
    credit.judge(moved);
    // The gesture is canceled (kind 3): motion without a new press changes nothing.
    model.invoke_viewport_pointer(0.0, 0.0, 3);
    pump(300);
    let after_cancel = x_of(&model);
    model.invoke_viewport_pointer(x0 + 0.3, y0, 1);
    pump(400);
    let later = x_of(&model);
    if let Some((check, sentence)) = canceled_drag::problem(dragged, after_cancel, later) {
        ctx.expect(false, check, sentence);
    }
    // The slice rail: the position it shows is the one set.
    model.invoke_slice_changed(0.37);
    pump(300);
    ctx.expect(
        (model.get_slice_pos() - 0.37).abs() < 1e-3,
        "pattern-slice-rail",
        format!(
            "slice_changed(0.37) left the slice at {}",
            model.get_slice_pos()
        ),
    );
    let Some(view) = Ctx::secondary_view(SecondaryWindow::ColorPattern) else {
        ctx.expect(
            false,
            "pattern-slice-view",
            "the Color Pattern window has no accessibility tree",
        );
        return;
    };
    let shown = value_of(&view, SLICE_RAIL, AccessibleRole::Slider);
    ctx.expect(
        shown.as_deref() == Some("37"),
        "pattern-slice-accessible-value",
        format!("the slice rail reads {shown:?} to a screen reader, expected \"37\""),
    );
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("Color Pattern pointer");
}
