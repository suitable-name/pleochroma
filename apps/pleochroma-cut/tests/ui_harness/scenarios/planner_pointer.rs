//! Scenario: what one press in the Rough Planner's 3D view does, with real pointer events and
//! real frames.
//!
//! By callback: opening the planner, the form, the axis, the axis pick, the view presets, arming
//! Face from View and Undo. The arrow keys, the pointer over the edges, the drags and the clicks
//! of an edge pick go through the window.

use super::{
    Scenario, existing_install,
    planner_held_drag::{click, press, release},
    secondary_windows::wait_open,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{MessageModel, RoughPlanModel, RoughPlannerWindow, harness_support};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// How long the planner's workers may take.
const WAIT: Duration = Duration::from_mins(1);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_axis_follows_a_held_pointer",
            seed: existing_install,
            run: the_axis_follows_a_held_pointer,
        },
        Scenario {
            name: "a_click_on_the_axis_handle_cuts_nothing",
            seed: existing_install,
            run: a_click_on_the_axis_handle_cuts_nothing,
        },
        Scenario {
            name: "a_double_click_leaves_the_camera_of_a_tool_alone",
            seed: existing_install,
            run: a_double_click_leaves_the_camera_of_a_tool_alone,
        },
        Scenario {
            name: "a_missed_click_during_a_pick_is_answered",
            seed: existing_install,
            run: a_missed_click_during_a_pick_is_answered,
        },
        Scenario {
            name: "the_arrow_keys_turn_the_view_over_a_handle",
            seed: existing_install,
            run: the_arrow_keys_turn_the_view_over_a_handle,
        },
        Scenario {
            name: "the_tooltip_goes_when_the_pointer_reaches_a_handle",
            seed: existing_install,
            run: the_tooltip_goes_when_the_pointer_reaches_a_handle,
        },
        Scenario {
            name: "the_tooltip_stands_14_by_18_px_from_the_pointer",
            seed: existing_install,
            run: the_tooltip_stands_14_by_18_px_from_the_pointer,
        },
        Scenario {
            name: "a_picture_that_cannot_be_drawn_is_told_in_the_planner",
            seed: existing_install,
            run: a_picture_that_cannot_be_drawn_is_told_in_the_planner,
        },
        Scenario {
            name: "the_axis_handle_the_rough_and_an_edge_each_take_their_own_drag",
            seed: existing_install,
            run: the_axis_handle_the_rough_and_an_edge_each_take_their_own_drag,
        },
    ]
}

/// Presses at `from`, moves 60 px to the right and lets go.
fn drag_right(window: &RoughPlannerWindow, from: LogicalPosition) {
    let to = LogicalPosition::new(from.x + 60.0, from.y);
    press(window, from);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(100);
    release(window, to);
    pump(250);
}

/// Fails when the handle of the axis, the rough beside it or an edge pick does the work of
/// another, seen from the starting view.
fn the_axis_handle_the_rough_and_an_edge_each_take_their_own_drag(ctx: &mut Ctx<'_>) {
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    window.global::<RoughPlanModel>().invoke_view_preset(3);
    if !view_settles(ctx) {
        return;
    }
    if drag_of_the_handle(ctx, &window) && drag_beside_the_rough(ctx, &window) {
        pick_of_an_edge(ctx, &window);
    }
}

/// A drag of the handle turns the axis and not the camera, and one Undo takes it back.
fn drag_of_the_handle(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    let Some(handle) = axis_handle(ctx) else {
        return false;
    };
    let axis = (model.get_axis_tilt(), model.get_axis_azimuth());
    let camera = harness_support::rough_planner_camera();
    let begin = Credit::callback("RoughPlanModel.view_drag_begin");
    let end = Credit::callback("RoughPlanModel.view_drag_end");
    drag_right(window, handle);
    let turned = (model.get_axis_tilt(), model.get_axis_azimuth()) != axis
        && harness_support::rough_planner_camera() == camera;
    begin.judge(turned);
    end.judge(turned);
    ctx.expect(
        turned,
        "a-drag-of-the-handle-turns-the-axis-only",
        format!(
            "tilt {}, azimuth {}, camera {:?}, was {camera:?}",
            model.get_axis_tilt(),
            model.get_axis_azimuth(),
            harness_support::rough_planner_camera()
        ),
    );
    let undo = Credit::callback("RoughPlanModel.undo_shape");
    model.invoke_undo_shape();
    pump(250);
    let back = (model.get_axis_tilt(), model.get_axis_azimuth()) == axis;
    undo.judge(back);
    ctx.expect(
        back,
        "one-undo-brings-the-axis-back",
        format!(
            "tilt {}, azimuth {}",
            model.get_axis_tilt(),
            model.get_axis_azimuth()
        ),
    );
    view_settles(ctx)
}

/// The same drag beside the rough turns the camera and not the axis.
fn drag_beside_the_rough(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    let Some((origin, size)) = view_area(ctx) else {
        return false;
    };
    let axis = (model.get_axis_tilt(), model.get_axis_azimuth());
    let camera = harness_support::rough_planner_camera();
    let orbit = Credit::callback("RoughPlanModel.view_orbit");
    drag_right(
        window,
        LogicalPosition::new(origin.x + 6.0, origin.y + size.height / 2.0),
    );
    let orbited = (model.get_axis_tilt(), model.get_axis_azimuth()) == axis
        && harness_support::rough_planner_camera() != camera;
    orbit.judge(orbited);
    ctx.expect(
        orbited,
        "a-drag-beside-the-rough-turns-the-camera-only",
        format!(
            "tilt {}, azimuth {}, camera {:?}, was {camera:?}",
            model.get_axis_tilt(),
            model.get_axis_azimuth(),
            harness_support::rough_planner_camera()
        ),
    );
    view_settles(ctx)
}

/// Align to Edge with two clicks near two corners of the top face sets the axis along that edge.
fn pick_of_an_edge(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let model = window.global::<RoughPlanModel>();
    let axis = (model.get_axis_tilt(), model.get_axis_azimuth());
    let start = Credit::callback("RoughPlanModel.axis_pick_start");
    model.invoke_axis_pick_start(2);
    pump(100);
    let waiting = model.get_axis_pick() == 2;
    start.judge(waiting);
    ctx.expect(
        waiting,
        "the-edge-pick-waits-for-its-first-end",
        format!("axis pick {}", model.get_axis_pick()),
    );
    if !view_settles(ctx) {
        return;
    }
    // Both a little inside the top face of the 40 x 30 x 25 mm block, so the rays cannot miss.
    for (corner, next) in [([2.0, 30.0, 23.0], 3), ([38.0, 30.0, 23.0], 0)] {
        let point = harness_support::rough_point_on_screen(corner);
        ctx.expect(
            point.is_some(),
            "a-corner-is-in-the-picture",
            format!("no place for {corner:?}"),
        );
        let Some(at) = point.and_then(|point| on_screen(ctx, point)) else {
            return;
        };
        let credit = Credit::callback("RoughPlanModel.view_click");
        click(window, at);
        pump(700);
        credit.judge(model.get_axis_pick() == next);
        ctx.expect(
            model.get_axis_pick() == next,
            "each-click-takes-one-end",
            format!("axis pick {}, wanted {next}", model.get_axis_pick()),
        );
    }
    ctx.expect(
        model.get_axis_set()
            && (model.get_axis_tilt(), model.get_axis_azimuth()) != axis
            && model.get_cuts().row_count() == 0,
        "the-edge-sets-the-axis-and-cuts-nothing",
        format!(
            "set {}, tilt {}, azimuth {}, {} cut(s)",
            model.get_axis_set(),
            model.get_axis_tilt(),
            model.get_axis_azimuth(),
            model.get_cuts().row_count()
        ),
    );
}

/// The planner on a 40 x 30 x 25 mm sapphire block with its crystal axis along Y, seen from
/// above.
fn block_from_above(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    ctx.app.ui().global::<RoughPlanModel>().invoke_open();
    let opened = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    let window = harness_support::rough_planner_window().filter(|_| opened);
    ctx.expect(
        window.is_some(),
        "planner-opens",
        "the Rough Planner did not open",
    );
    let window = window?;
    let model = window.global::<RoughPlanModel>();
    let listed = wait_until(WAIT, || model.get_materials().row_count() > 0);
    let sapphire = model
        .get_materials()
        .iter()
        .position(|name| name.to_lowercase().contains("sapphire"))
        .and_then(|index| i32::try_from(index).ok());
    ctx.expect(
        listed && sapphire.is_some(),
        "planner-sapphire",
        "the planner lists no sapphire",
    );
    model.set_material_index(sapphire?);
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    pump(250);
    let available = wait_until(WAIT, || model.get_axis_available());
    ctx.expect(
        available,
        "planner-axis",
        "a sapphire block offers no crystal axis",
    );
    model.invoke_axis_make_set();
    model.invoke_view_preset(1);
    pump(250);
    let settled = wait_until(WAIT, || {
        harness_support::rough_planner_view_unsettled().is_none()
    });
    ctx.expect(
        settled,
        "planner-view-settles",
        harness_support::rough_planner_view_report(),
    );
    (available && settled).then_some(window)
}

/// Where the view area stands in the planner window, and its size.
fn view_area(ctx: &mut Ctx<'_>) -> Option<(LogicalPosition, LogicalSize)> {
    let element = Ctx::secondary_view(SecondaryWindow::RoughPlanner).and_then(|view| {
        view.by_label("The Rough with Its Cuts, in 3D")
            .into_iter()
            .next()
    });
    ctx.expect(
        element.is_some(),
        "planner-view",
        "the 3D view is not on screen",
    );
    let element = element?;
    Some((element.absolute_position(), element.size()))
}

/// The point `at` of the view area as a point of the planner window.
fn on_screen(ctx: &mut Ctx<'_>, at: (f32, f32)) -> Option<LogicalPosition> {
    let (origin, _) = view_area(ctx)?;
    Some(LogicalPosition::new(origin.x + at.0, origin.y + at.1))
}

/// Two quick clicks at `at`, which the window reports as a double-click.
fn double_click(window: &RoughPlannerWindow, at: LogicalPosition) {
    press(window, at);
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: at,
            button: PointerEventButton::Left,
        });
    pump(50);
    press(window, at);
    release(window, at);
}

/// Waits for the newest picture of the view, without which nothing can be picked.
fn view_settles(ctx: &mut Ctx<'_>) -> bool {
    pump(250);
    let settled = wait_until(WAIT, || {
        harness_support::rough_planner_view_unsettled().is_none()
    });
    ctx.expect(
        settled,
        "planner-view-settles",
        harness_support::rough_planner_view_report(),
    );
    settled
}

/// Fails when a double-click resets the camera although an axis pick used it or it fell on a
/// face of the rough, or when a double-click beside the rough does not reset it.
fn a_double_click_leaves_the_camera_of_a_tool_alone(ctx: &mut Ctx<'_>) {
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.invoke_view_preset(2);
    if !view_settles(ctx) {
        return;
    }
    let Some((origin, size)) = view_area(ctx) else {
        return;
    };
    let height = origin.y + size.height / 2.0;
    let middle = LogicalPosition::new(origin.x + size.width / 2.0, height);
    let beside = LogicalPosition::new(origin.x + 6.0, height);
    let camera_before = harness_support::rough_planner_camera();

    // The face first: the axis does not point at the camera yet, so no handle covers it.
    double_click(&window, middle);
    ctx.expect(
        harness_support::rough_planner_camera() == camera_before
            && model.get_cuts().row_count() == 0,
        "a-double-click-on-a-face-keeps-the-camera",
        format!(
            "camera {:?}, was {camera_before:?}",
            harness_support::rough_planner_camera()
        ),
    );

    let tilt = model.get_axis_tilt();
    model.invoke_axis_pick_start(1);
    pump(100);
    double_click(&window, middle);
    ctx.expect(
        model.get_axis_tilt() != tilt
            && model.get_cuts().row_count() == 0
            && harness_support::rough_planner_camera() == camera_before,
        "a-pick-keeps-the-camera",
        format!(
            "tilt {} to {}, {} cut(s), camera {:?}, was {camera_before:?}",
            tilt,
            model.get_axis_tilt(),
            model.get_cuts().row_count(),
            harness_support::rough_planner_camera()
        ),
    );

    if !view_settles(ctx) {
        return;
    }
    double_click(&window, beside);
    let after = harness_support::rough_planner_camera();
    model.invoke_view_preset(3);
    pump(250);
    let reset = harness_support::rough_planner_camera();
    ctx.expect(
        after == reset && after != camera_before,
        "a-double-click-beside-the-rough-resets",
        format!("camera {after:?}, reset {reset:?}"),
    );
}

/// Fails when the answer to a click beside the rough is not shown in the Crystal Axis step while
/// the pick goes on.
fn a_missed_click_during_a_pick_is_answered(ctx: &mut Ctx<'_>) {
    const MISSED: &str = "The click missed the rough. Click on the rough itself.";
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.set_open_step(1);
    model.invoke_axis_pick_start(2);
    if !view_settles(ctx) {
        return;
    }
    let Some((origin, size)) = view_area(ctx) else {
        return;
    };
    let shown = || {
        Ctx::secondary_view(SecondaryWindow::RoughPlanner)
            .is_some_and(|view| !view.by_label(MISSED).is_empty())
    };
    let height = origin.y + size.height / 2.0;
    click(&window, LogicalPosition::new(origin.x + 6.0, height));
    pump(700);
    ctx.expect(
        model.get_axis_pick() == 2 && shown(),
        "a-missed-click-is-answered",
        format!("pick {}, note {:?}", model.get_axis_pick(), model.get_axis_note()),
    );
    click(
        &window,
        LogicalPosition::new(origin.x + size.width / 2.0, height),
    );
    pump(700);
    ctx.expect(
        model.get_axis_pick() == 3 && !shown(),
        "a-hit-takes-the-answer-away",
        format!("pick {}, note {:?}", model.get_axis_pick(), model.get_axis_note()),
    );
}

/// The handle of the crystal axis as a point of the planner window.
fn axis_handle(ctx: &mut Ctx<'_>) -> Option<LogicalPosition> {
    let tip = harness_support::rough_axis_tip();
    ctx.expect(
        tip.is_some(),
        "axis-handle",
        "the axis has no handle in the picture",
    );
    on_screen(ctx, tip?)
}

/// Fails when an arrow key turns the axis because the mouse rests on its handle.
fn the_arrow_keys_turn_the_view_over_a_handle(ctx: &mut Ctx<'_>) {
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let Some((origin, size)) = view_area(ctx) else {
        return;
    };
    // A click beside the rough gives the view the keyboard.
    click(
        &window,
        LogicalPosition::new(origin.x + 6.0, origin.y + size.height / 2.0),
    );
    let Some(handle) = axis_handle(ctx) else {
        return;
    };
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: handle });
    pump(100);
    let before = (
        model.get_axis_tilt(),
        model.get_axis_azimuth(),
        model.get_can_undo(),
    );
    let yaw = harness_support::rough_planner_camera().map(|camera| camera[0]);
    driving::stroke_for(window.window(), Key::LeftArrow, 250);
    let after = (
        model.get_axis_tilt(),
        model.get_axis_azimuth(),
        model.get_can_undo(),
    );
    ctx.expect(
        after == before && harness_support::rough_planner_camera().map(|camera| camera[0]) != yaw,
        "an-arrow-key-turns-the-view-only",
        format!(
            "axis {after:?}, was {before:?}, camera {:?}, yaw was {yaw:?}",
            harness_support::rough_planner_camera()
        ),
    );
}

/// Moves the pointer from the middle of the view toward its lower edge until the tooltip shows,
/// and returns the last place sent.
fn sweep_to_the_tooltip(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
) -> Option<LogicalPosition> {
    let (origin, size) = view_area(ctx)?;
    let model = window.global::<RoughPlanModel>();
    let x = origin.x + size.width / 2.0;
    let middle = origin.y + size.height / 2.0;
    for y in (0..=u16::MAX)
        .map(|step| 4.0_f32.mul_add(f32::from(step), middle))
        .take_while(|&y| y < origin.y + size.height)
    {
        let at = LogicalPosition::new(x, y);
        window
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position: at });
        pump(50);
        if model.get_hover_tip_visible() {
            return Some(at);
        }
    }
    ctx.expect(
        false,
        "the-sweep-finds-a-tooltip",
        "no tooltip between the middle of the view and its lower edge",
    );
    None
}

/// Fails when the tooltip of an edge stays after the pointer reached the handle of the axis.
fn the_tooltip_goes_when_the_pointer_reaches_a_handle(ctx: &mut Ctx<'_>) {
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if sweep_to_the_tooltip(ctx, &window).is_none() {
        return;
    }
    let Some(handle) = axis_handle(ctx) else {
        return;
    };
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: handle });
    pump(100);
    ctx.expect(
        !model.get_hover_tip_visible()
            && model.get_view_hint().as_str() == "Drag to turn the crystal axis",
        "the-handle-takes-the-tooltip",
        format!(
            "tooltip {}, hint {:?}",
            model.get_hover_tip_visible(),
            model.get_view_hint()
        ),
    );
}

/// Fails when the window is not told the place of the pointer in the view area.
fn the_tooltip_stands_14_by_18_px_from_the_pointer(ctx: &mut Ctx<'_>) {
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let Some(at) = sweep_to_the_tooltip(ctx, &window) else {
        return;
    };
    let Some((origin, _)) = view_area(ctx) else {
        return;
    };
    let sent = (at.x - origin.x, at.y - origin.y);
    let told = (model.get_hover_tip_x(), model.get_hover_tip_y());
    ctx.expect(
        (told.0 - sent.0).abs() < 0.5 && (told.1 - sent.1).abs() < 0.5,
        "the-tooltip-gets-the-pointers-place",
        format!("told {told:?}, sent {sent:?}"),
    );
}

/// Types a 40 mm long block of `height` mm into the planner.
fn type_block(model: &RoughPlanModel<'_>, height: &str) {
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z(height.into());
    model.invoke_base_field_committed();
    pump(250);
}

/// Fails when a refused thread for the picture of the rough is not told in the planner, or when
/// the next edit does not draw it.
fn a_picture_that_cannot_be_drawn_is_told_in_the_planner(ctx: &mut Ctx<'_>) {
    const TOLD: &str = "Could not draw the rough. Change one of its values to try again.";
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("rough-view-model");
    ctx.app.ui().global::<RoughPlanModel>().invoke_open();
    let opened = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    let window = harness_support::rough_planner_window().filter(|_| opened);
    ctx.expect(
        window.is_some(),
        "planner-opens",
        "the Rough Planner did not open",
    );
    let Some(window) = window else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    type_block(&model, "25");
    let told = wait_until(WAIT, || {
        window.global::<MessageModel>().get_text().as_str() == TOLD
    });
    ctx.expect(
        told && fault.reached(),
        "the-refusal-is-told-in-the-planner",
        format!(
            "{:?}, fault reached {}",
            window.global::<MessageModel>().get_text(),
            fault.reached()
        ),
    );
    let elsewhere = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.text == TOLD && message.window != "RoughPlannerWindow")
        .count();
    ctx.expect(
        elsewhere == 0,
        "the-main-window-is-not-told",
        format!("{elsewhere} message(s) in other windows"),
    );
    ctx.expect_message(mark, "error", TOLD);
    type_block(&model, "20");
    let drawn = wait_until(WAIT, || {
        harness_support::rough_planner_view_unsettled().is_none()
    });
    ctx.expect(
        drawn,
        "the-next-edit-draws",
        harness_support::rough_planner_view_report(),
    );
}

/// Fails when a move of the pointer that drags the axis writes more than the angles, or when
/// the release does not bring the rest of the panel and the undo step.
fn the_axis_follows_a_held_pointer(ctx: &mut Ctx<'_>) {
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let Some(handle) = axis_handle(ctx) else {
        return;
    };
    let before = (model.get_axis_tilt(), model.get_axis_azimuth());
    model.set_axis_note("untouched".into());
    let moved = LogicalPosition::new(handle.x + 40.0, handle.y);
    press(&window, handle);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: moved });
    pump(100);
    ctx.expect(
        (model.get_axis_tilt(), model.get_axis_azimuth()) != before
            && model.get_axis_note().as_str() == "untouched",
        "a-held-drag-writes-the-angles-only",
        format!(
            "tilt {}, azimuth {}, were {before:?}, note {:?}",
            model.get_axis_tilt(),
            model.get_axis_azimuth(),
            model.get_axis_note()
        ),
    );
    release(&window, moved);
    ctx.expect(
        model.get_axis_note().as_str().is_empty() && model.get_can_undo(),
        "the-release-brings-the-rest",
        format!(
            "note {:?}, can undo {}",
            model.get_axis_note(),
            model.get_can_undo()
        ),
    );
}

/// Fails when a click or a short drag on the handle of the axis also cuts the rough behind it.
fn a_click_on_the_axis_handle_cuts_nothing(ctx: &mut Ctx<'_>) {
    let Some(window) = block_from_above(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.set_face_from_view_armed(true);
    let Some(handle) = axis_handle(ctx) else {
        return;
    };
    click(&window, handle);
    pump(700);
    ctx.expect(
        model.get_cuts().row_count() == 0 && model.get_face_from_view_armed(),
        "a-click-on-the-handle-cuts-nothing",
        format!(
            "{} cut(s), armed {}",
            model.get_cuts().row_count(),
            model.get_face_from_view_armed()
        ),
    );

    let tilt = model.get_axis_tilt();
    let Some(handle) = axis_handle(ctx) else {
        return;
    };
    let moved = LogicalPosition::new(handle.x + 2.0, handle.y);
    press(&window, handle);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: moved });
    pump(50);
    release(&window, moved);
    ctx.expect(
        model.get_axis_tilt() != tilt && model.get_cuts().row_count() == 0,
        "a-short-drag-turns-the-axis-only",
        format!(
            "tilt {} to {}, {} cut(s)",
            tilt,
            model.get_axis_tilt(),
            model.get_cuts().row_count()
        ),
    );
    model.invoke_undo_shape();
    pump(200);
    ctx.expect(
        model.get_axis_tilt() == tilt,
        "one-undo-brings-the-axis-back",
        format!("tilt {}, was {}", model.get_axis_tilt(), tilt),
    );
}
