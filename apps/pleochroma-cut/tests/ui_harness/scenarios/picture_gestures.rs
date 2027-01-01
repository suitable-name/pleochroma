//! Scenarios: the mouse over the picture of the wired window: the wheel, a press of the middle
//! button, a tap of a second button during a drag and the zoom of the Diagram.

use super::{
    Scenario, dialogs,
    editor::{Card, template_design},
    existing_install,
    tune_identity::small_trace_seed,
};
use crate::support::{
    Ctx, ElementHandle,
    app::{pump, wait_until},
    driving, settle_solid_view,
};
use pleochroma_cut::{
    MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// How long a frame may take.
const SETTLE: Duration = Duration::from_secs(30);
const STALE_NOTE: &str = "Render is behind the current edit";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "wheel_up_enlarges_the_diagram_as_it_does_the_stone",
            seed: existing_install,
            run: wheel_direction,
        },
        Scenario {
            name: "a_middle_press_alone_is_no_drag",
            seed: small_trace_seed,
            run: middle_press,
        },
        Scenario {
            name: "a_tapped_second_button_does_not_stop_a_drag",
            seed: existing_install,
            run: tapped_button,
        },
        Scenario {
            name: "the_diagram_keeps_the_point_under_the_pointer",
            seed: existing_install,
            run: zoom_about_the_pointer,
        },
    ]
}

/// A template design shown in view mode `mode`; the finding says why when it cannot be.
fn show(ctx: &mut Ctx<'_>, ui: &MainWindow, mode: i32) -> Option<ElementHandle> {
    let solid = ui.global::<SolidPreviewModel>();
    let frame = harness_support::render_generation();
    solid.set_view_mode(mode);
    if mode == 2 {
        solid.invoke_view_mode_changed(mode);
    }
    pump(600);
    let ready = match mode {
        2 => wait_until(SETTLE, || traced_view_ready(ui, frame)),
        3 => wait_until(SETTLE, || solid.get_has_diagram()),
        _ => settle_solid_view(ui).is_ok(),
    };
    if !ctx.expect(ready, "gesture-view", format!("view mode {mode} drew nothing")) {
        return None;
    }
    let viewport = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    ctx.expect(viewport.is_some(), "gesture-viewport", "no viewport on screen");
    viewport
}

/// The window point at the fractions `across` and `down` of `element`.
fn point(element: &ElementHandle, across: f32, down: f32) -> LogicalPosition {
    let (origin, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(
        size.width.mul_add(across, origin.x),
        size.height.mul_add(down, origin.y),
    )
}

fn send(ui: &MainWindow, event: WindowEvent) {
    ui.window().dispatch_event(event);
    pump(80);
}

fn move_to(ui: &MainWindow, position: LogicalPosition) {
    send(ui, WindowEvent::PointerMoved { position });
}

fn press(ui: &MainWindow, position: LogicalPosition, button: PointerEventButton) {
    send(ui, WindowEvent::PointerPressed { position, button });
}

fn release(ui: &MainWindow, position: LogicalPosition, button: PointerEventButton) {
    send(ui, WindowEvent::PointerReleased { position, button });
}

fn turn(ui: &MainWindow, position: LogicalPosition, delta_y: f32) {
    send(
        ui,
        WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        },
    );
    pump(200);
}

fn right_of(from: LogicalPosition, pixels: f32) -> LogicalPosition {
    LogicalPosition::new(from.x + pixels, from.y)
}

fn wheel_direction(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(viewport) = show(ctx, &ui, 0) else {
        return;
    };
    let middle = point(&viewport, 0.5, 0.5);
    let before = harness_support::camera_pose().2;
    move_to(&ui, middle);
    turn(&ui, middle, 60.0);
    let after = harness_support::camera_pose().2;
    ctx.expect(
        after < before,
        "wheel-stone",
        format!("wheel up took the distance from {before} to {after}"),
    );

    let Some(viewport) = show(ctx, &ui, 3) else {
        return;
    };
    let middle = point(&viewport, 0.5, 0.5);
    move_to(&ui, middle);
    for (delta, wanted) in [(60.0, 1.18_f32), (-60.0, 1.0)] {
        turn(&ui, middle, delta);
        let shown = ui.global::<ManipulateModel>().get_view_zoom();
        ctx.expect(
            (shown - wanted).abs() < 1e-3,
            "wheel-diagram",
            format!("after {delta} the diagram is at {shown}, not {wanted}"),
        );
    }
    ctx.check_health("the wheel over the picture");
}

/// Whether the note about a render behind the edit is on screen.
fn stale_note(ctx: &Ctx<'_>) -> bool {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_predicate(|element| {
            element
                .accessible_label()
                .is_some_and(|label| label.starts_with(STALE_NOTE))
        })
        .find_first()
        .is_some()
}

fn traced_view_ready(ui: &MainWindow, after_frame: usize) -> bool {
    let solid = ui.global::<SolidPreviewModel>();
    let viewport = ui.global::<ViewportModel>();
    solid.get_view_mode() == 2
        && viewport.get_view_owner() == 1
        && viewport.get_has_render()
        && viewport.get_render_samples_target() == 8
        && viewport.get_render_samples_done() == 8
        && harness_support::render_generation() > after_frame
        && harness_support::traced_picture_current()
}

fn middle_press(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.app.set_size(2200, 1400);
    let trace = harness_support::allow_small_cpu_viewport_trace();
    let Some(viewport) = show(ctx, &ui, 2) else {
        return;
    };
    if !turn_traced_camera(ctx, &ui) {
        return;
    }
    let traced = harness_support::render_generation();
    drop(trace);
    if !ctx.expect(dialogs::nudge_first_tier(&ui), "middle-edit", "the tier nudge made no edit") {
        return;
    }
    let settled = settle_solid_view(&ui);
    if !ctx.expect(settled.is_ok(), "middle-solid", format!("{settled:?}"))
        || !ctx.expect(
            harness_support::render_generation() == traced
                && !harness_support::traced_picture_current() && stale_note(ctx),
            "middle-stale",
            format!("the edit should leave the old trace under current Solid edges: {:?}", harness_support::picture_scenes()),
        )
    {
        return;
    }
    let middle = point(&viewport, 0.64, 0.68);
    move_to(&ui, middle);
    let pan = harness_support::camera_pan();
    press(&ui, middle, PointerEventButton::Middle);
    ctx.expect(
        stale_note(ctx) && !differs(harness_support::camera_pan(), pan),
        "middle-press",
        "pressing hid the note or moved the camera",
    );
    move_to(&ui, right_of(middle, 10.0));
    ctx.expect(
        !stale_note(ctx) && differs(harness_support::camera_pan(), pan),
        "middle-drag",
        "dragging left the note or failed to move the camera",
    );
    release(&ui, right_of(middle, 10.0), PointerEventButton::Middle);
    ctx.check_health("a middle press on a stale render");
}

fn turn_traced_camera(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let frame = harness_support::render_generation();
    let before = harness_support::picture_scenes();
    let (yaw, pitch, _) = harness_support::camera_pose();
    let top = Control::named("Top").inside_component("GemViewportToolbarActions");
    let credit = match driving::press(ctx.app, top) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "middle-camera", why),
    };
    let (turned_yaw, turned_pitch, _) = harness_support::camera_pose();
    let moved = (turned_yaw - yaw).abs() + (turned_pitch - pitch).abs() > 1e-6;
    let delivered = moved && ctx.wait_for("the turned stone gets a new traced frame", SETTLE, || {
        traced_view_ready(ui, frame)
            && before.zip(harness_support::picture_scenes())
                .is_some_and(|((before, _), (current, shown))| current > before && current == shown)
    });
    credit.judge(delivered);
    let live = ui.global::<ViewportModel>();
    ctx.expect(
        delivered,
        "middle-camera",
        format!("turned {moved}, scenes {before:?} -> {:?}, frame {frame} -> {}, samples {}/{}, owner {}",
            harness_support::picture_scenes(), harness_support::render_generation(),
            live.get_render_samples_done(), live.get_render_samples_target(), live.get_view_owner()),
    )
}

fn differs(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() > 1e-6 || (a[1] - b[1]).abs() > 1e-6
}

/// Drags with `held`, taps `tapped`, drags on and checks that `read` still follows, and that
/// nothing follows after the release.
fn drag_through_a_tap(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    from: LogicalPosition,
    buttons: (PointerEventButton, PointerEventButton),
    read: fn() -> [f32; 2],
) {
    let (held, tapped) = buttons;
    pump(600);
    move_to(ui, from);
    press(ui, from, held);
    move_to(ui, right_of(from, 20.0));
    press(ui, right_of(from, 20.0), tapped);
    release(ui, right_of(from, 20.0), tapped);
    let before = read();
    move_to(ui, right_of(from, 40.0));
    ctx.expect(
        differs(before, read()),
        "tap-drag",
        format!("{held:?} froze at a tap of {tapped:?}"),
    );
    release(ui, right_of(from, 40.0), held);
    let released = read();
    move_to(ui, right_of(from, 60.0));
    ctx.expect(
        !differs(released, read()),
        "tap-release",
        format!("{held:?} goes on after its release"),
    );
}

fn yaw_and_pitch() -> [f32; 2] {
    let (yaw, pitch, _) = harness_support::camera_pose();
    [yaw, pitch]
}

fn light() -> [f32; 2] {
    <[f32; 2]>::from(harness_support::light_pose())
}

fn tapped_button(ctx: &mut Ctx<'_>) {
    use PointerEventButton::{Left, Middle, Right};
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(viewport) = show(ctx, &ui, 0) else {
        return;
    };
    let from = point(&viewport, 0.5, 0.5);
    drag_through_a_tap(ctx, &ui, from, (Left, Right), yaw_and_pitch);
    drag_through_a_tap(ctx, &ui, from, (Middle, Right), harness_support::camera_pan);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(600);
    drag_through_a_tap(ctx, &ui, from, (Right, Middle), light);
    ctx.check_health("a tapped button during a drag");
}

/// The left, top, width and height of the diagram's image.
fn diagram_rect(ctx: &Ctx<'_>) -> Option<[f32; 4]> {
    let image = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_id("SolidViewportLayers::diagram_picture")
        .find_first()?;
    let (at, size) = (image.absolute_position(), image.size());
    Some([at.x, at.y, size.width, size.height])
}

fn zoom_about_the_pointer(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(viewport) = show(ctx, &ui, 3) else {
        return;
    };
    let at = point(&viewport, 0.8, 0.5);
    move_to(&ui, at);
    let fraction = |rect: [f32; 4]| ((at.x - rect[0]) / rect[2], (at.y - rect[1]) / rect[3]);
    let Some(first) = diagram_rect(ctx) else {
        ctx.expect(false, "zoom-image", "no diagram on screen");
        return;
    };
    turn(&ui, at, 100.0);
    let grown = diagram_rect(ctx);
    ctx.expect(
        grown.is_some_and(|rect| {
            let (before, after) = (fraction(first), fraction(rect));
            (rect[2] / first[2] - 1.3).abs() < 0.002
                && (before.0 - after.0).abs() < 0.002
                && (before.1 - after.1).abs() < 0.002
        }),
        "zoom-point",
        format!("the diagram went from {first:?} to {grown:?} about {at:?}"),
    );
    turn(&ui, at, -200.0);
    let back = diagram_rect(ctx);
    ctx.expect(
        back.is_some_and(|rect| rect.iter().zip(first).all(|(a, b)| (a - b).abs() < 0.1)),
        "zoom-back",
        format!("the diagram ends at {back:?}, not {first:?}"),
    );
    ctx.check_health("the wheel about the pointer");
}
