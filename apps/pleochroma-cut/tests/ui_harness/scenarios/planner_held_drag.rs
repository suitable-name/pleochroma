//! Scenario: the Rough Planner's view, driven by real pointer events.
//!
//! A click on a stone selects its design and raises the lesson event once; a second click on
//! it and a click beside the stones (which clears the selection) raise nothing. A stone locked
//! while the drag that turns it is still held is locked as it shows: the next plan keeps the
//! turned piece. The stone rows of a planned layout never make the window wait for the library.
//! Free Orientation takes any number of drags until Done Turning or another layout, and a press
//! without a turn changes nothing.
//!
//! By callback: opening the planner, the form, Plan and its replace question, Save, Free
//! Orientation, and the Lock, which has to happen while the pointer is down. Each plan is
//! waited for by its own run (see `planner_runs`).

mod clicks;
mod reason;

use self::clicks::stone_clicks;
use self::reason::a_typed_reason_does_not_redraw_the_layout;
use super::{
    Scenario, existing_install,
    planner_runs::{PlanRequest, open_ready_planner, save_plan_as, set_block},
    secondary_windows::wait_open,
};
use crate::support::{
    Ctx, ElementHandle, SecondaryWindow,
    app::{pump, wait_until},
    driving, library_designs,
    waits::WORKER,
};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow, harness_support};
use pleochroma_cut_core::rough_plan::PlacedStone;
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// How long a plan may take here.
const PLAN_WAIT: Duration = Duration::from_secs(60);
/// How long the design library is held at the longest.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "planner_stone_click_and_lock_during_a_held_drag",
            seed: existing_install,
            run: click_then_lock_during_a_drag,
        },
        Scenario {
            name: "planner_undo_redo_and_open_during_a_held_drag",
            seed: existing_install,
            run: undo_redo_and_open_during_a_drag,
        },
        Scenario {
            name: "the_arrow_keys_turn_the_view_during_free_orientation",
            seed: existing_install,
            run: the_arrow_keys_turn_the_view_during_free_orientation,
        },
        Scenario {
            name: "selecting_a_layout_leaves_the_window_free_while_the_library_is_held",
            seed: existing_install,
            run: selecting_a_layout_leaves_the_window_free_while_the_library_is_held,
        },
        Scenario {
            name: "a_turn_goes_on_after_the_first_drag_of_a_selected_design",
            seed: existing_install,
            run: a_turn_goes_on_after_the_first_drag_of_a_selected_design,
        },
        Scenario {
            name: "another_layout_ends_a_turn",
            seed: existing_install,
            run: another_layout_ends_a_turn,
        },
        Scenario {
            name: "a_click_during_free_orientation_changes_nothing",
            seed: existing_install,
            run: a_click_during_free_orientation_changes_nothing,
        },
        Scenario {
            name: "a_typed_reason_does_not_redraw_the_layout",
            seed: existing_install,
            run: a_typed_reason_does_not_redraw_the_layout,
        },
    ]
}

/// Opens the planner over the sample library and waits for its materials.
fn opened(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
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
    wait_until(Duration::from_secs(10), || {
        model.get_materials().row_count() > 0
    });
    Some(window)
}

/// Plans a 40 x 30 x 25 mm block with one stone per layout and shows the best one.
pub(super) fn planned(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    let window = match open_ready_planner(ctx.app) {
        Ok(window) => window,
        Err(why) => {
            ctx.expect(false, "planner-opens", why);
            return None;
        }
    };
    let model = window.global::<RoughPlanModel>();
    set_block(&window, ["40", "30", "25"]);
    model.set_max_stones(1);
    let ran = PlanRequest::send(&window, || model.invoke_plan()).finish();
    if model.get_selected_result() != 0 {
        model.invoke_select_result(0);
    }
    // The scene of the result is built on a worker; until it is in, the view shows the rough.
    if !ctx.wait_for("the layout is drawn", WORKER, || {
        model.get_view_mode() == 1 && harness_support::rough_planner_view_unsettled().is_none()
    }) {
        return None;
    }
    let shown = ran.is_ok() && model.get_results().row_count() != 0;
    ctx.expect(
        shown,
        "plan-gives-a-layout",
        format!("{ran:?}: {}", model.get_error_text()),
    );
    shown.then_some(window)
}

fn fit_image(ctx: &mut Ctx<'_>) -> Option<ElementHandle> {
    let element = Ctx::secondary_view(SecondaryWindow::RoughPlanner).and_then(|view| {
        view.by_label("The Selected Layout, in 3D")
            .into_iter()
            .next()
    });
    ctx.expect(
        element.is_some(),
        "planner-view",
        "the 3D view is not on screen",
    );
    element
}

/// The middle of the 3D view and a point near its left edge.
pub(super) fn view_points(ctx: &mut Ctx<'_>) -> Option<(LogicalPosition, LogicalPosition)> {
    let element = fit_image(ctx)?;
    let (at, size) = (element.absolute_position(), element.size());
    let middle = at.y + size.height / 2.0;
    Some((
        LogicalPosition::new(at.x + size.width / 2.0, middle),
        LogicalPosition::new(at.x + 6.0, middle),
    ))
}

pub(super) fn press(window: &RoughPlannerWindow, at: LogicalPosition) {
    let window = window.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button: PointerEventButton::Left,
    });
    pump(50);
}

/// Releases and lets the double-click interval pass, so the next press is a single one.
pub(super) fn release(window: &RoughPlannerWindow, at: LogicalPosition) {
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: at,
            button: PointerEventButton::Left,
        });
    pump(700);
}

pub(super) fn click(window: &RoughPlannerWindow, at: LogicalPosition) {
    press(window, at);
    release(window, at);
}

/// Hovers `at` until the view names the stone there. A click is answered from the frame on
/// screen, which a worker draws, so before that frame it falls on nothing.
fn stone_is_named(window: &RoughPlannerWindow, at: LogicalPosition) -> bool {
    let model = window.global::<RoughPlanModel>();
    let mut nudge = 0.0;
    wait_until(PLAN_WAIT, || {
        nudge = 1.0 - nudge;
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(at.x + nudge, at.y),
        });
        !model.get_view_hint().is_empty()
    })
}

/// Turns the one stone by hand and drags it, with the pointer still down; returns where the
/// pointer is.
fn hold_turn(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> Option<LogicalPosition> {
    let (centre, _) = view_points(ctx)?;
    let model = window.global::<RoughPlanModel>();
    model.invoke_stone_action(0, harness_support::stone_menu::FREE, "".into());
    let ready = wait_until(Duration::from_secs(30), || model.get_free_stone() == 0);
    ctx.expect(
        ready,
        "free-orientation",
        "the stone cannot be turned by hand",
    );
    if !ready {
        return None;
    }
    // Free Orientation builds the scene again.
    if !ctx.wait_for("the turned layout is drawn", WORKER, || {
        harness_support::rough_planner_view_unsettled().is_none()
    }) {
        return None;
    }
    let to = LogicalPosition::new(centre.x + 70.0, centre.y + 30.0);
    press(window, centre);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(200);
    Some(to)
}

/// Saves every result as `name` and returns the last stone of the best one as stored.
pub(super) fn saved_stone(ctx: &mut Ctx<'_>, name: &str) -> Option<PlacedStone> {
    let stone = save_plan_as(Some(name)).and_then(|plan| {
        plan.layouts
            .first()
            .and_then(|layout| layout.stones.last().copied())
            .ok_or_else(|| format!("{name} holds no stone"))
    });
    match stone {
        Ok(stone) => Some(stone),
        Err(why) => {
            ctx.expect(false, "plan-saved", why);
            None
        }
    }
}

fn same_piece(a: &PlacedStone, b: &PlacedStone) -> bool {
    a.piece_size_mm
        .iter()
        .zip(b.piece_size_mm)
        .all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The piece before the drag and after a drag that is released as usual, after the clicks.
fn released_drag(ctx: &mut Ctx<'_>) -> Option<(PlacedStone, PlacedStone)> {
    let window = planned(ctx)?;
    stone_clicks(ctx, &window);
    let before = saved_stone(ctx, "Held drag before")?;
    let at = hold_turn(ctx, &window)?;
    release(&window, at);
    let turned = saved_stone(ctx, "Held drag turned")?;
    Some((before, turned))
}

/// Undo and Redo while the drag is held take the turn back and bring it again.
fn undo_and_redo_during_a_drag(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let Some(before) = saved_stone(ctx, "Held undo before") else {
        return;
    };
    let Some(at) = hold_turn(ctx, &window) else {
        return;
    };
    model.invoke_undo_shape();
    pump(200);
    let undone = saved_stone(ctx, "Held undo undone");
    model.invoke_redo_shape();
    pump(200);
    let redone = saved_stone(ctx, "Held undo redone");
    release(&window, at);
    let (Some(undone), Some(redone)) = (undone, redone) else {
        return;
    };
    ctx.expect(
        same_piece(&undone, &before),
        "undo-takes-the-turn-back",
        format!("{:?}, before {:?}", undone.piece_size_mm, before.piece_size_mm),
    );
    ctx.expect(
        !same_piece(&redone, &before),
        "redo-brings-the-turn",
        format!("the piece stayed {:?}", redone.piece_size_mm),
    );
}

/// Open in Editor while the drag is held hands over the stone as it is seen: the turn is
/// committed first.
fn open_during_a_drag(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let Some(before) = saved_stone(ctx, "Held open before") else {
        return;
    };
    let Some(at) = hold_turn(ctx, &window) else {
        return;
    };
    model.invoke_open_in_editor(0, 0);
    pump(200);
    let opened = saved_stone(ctx, "Held open turned");
    release(&window, at);
    model.invoke_undo_shape();
    pump(200);
    let undone = saved_stone(ctx, "Held open undone");
    let (Some(opened), Some(undone)) = (opened, undone) else {
        return;
    };
    ctx.expect(
        !same_piece(&opened, &before) && same_piece(&undone, &before),
        "open-commits-the-turn",
        format!(
            "opened {:?}, undone {:?}, before {:?}",
            opened.piece_size_mm, undone.piece_size_mm, before.piece_size_mm
        ),
    );
}

/// Fails when an arrow key turns the stone that is turned by hand.
fn the_arrow_keys_turn_the_view_during_free_orientation(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let Some((_, beside)) = view_points(ctx) else {
        return;
    };
    // A click beside the stones gives the view the keyboard.
    click(&window, beside);
    let model = window.global::<RoughPlanModel>();
    model.invoke_stone_action(0, harness_support::stone_menu::FREE, "".into());
    let ready = wait_until(Duration::from_secs(30), || model.get_free_stone() == 0);
    ctx.expect(
        ready,
        "free-orientation",
        "the stone cannot be turned by hand",
    );
    if !ready {
        return;
    }
    let could_undo = model.get_can_undo();
    let yaw = harness_support::rough_planner_camera().map(|camera| camera[0]);
    driving::stroke_for(window.window(), Key::RightArrow, 250);
    ctx.expect(
        model.get_can_undo() == could_undo
            && harness_support::rough_planner_camera().map(|camera| camera[0]) != yaw,
        "an-arrow-key-turns-the-view-not-the-stone",
        format!(
            "can undo {} (was {could_undo}), camera {:?}, yaw was {yaw:?}",
            model.get_can_undo(),
            harness_support::rough_planner_camera()
        ),
    );
}

/// Switches Free Orientation on for the one stone of the selected layout; `false`, with a finding,
/// when it cannot be turned by hand.
fn turning_by_hand(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> bool {
    model.invoke_stone_action(0, harness_support::stone_menu::FREE, "".into());
    let ready = wait_until(Duration::from_secs(30), || model.get_free_stone() == 0);
    ctx.expect(
        ready,
        "free-orientation",
        "the stone cannot be turned by hand",
    );
    ready
}

/// Waits until the picture on screen is final and the thumbnails are drawn.
fn picture_settles(ctx: &mut Ctx<'_>) -> bool {
    pump(250);
    let settled = wait_until(PLAN_WAIT, || {
        harness_support::rough_planner_view_unsettled().is_none()
    });
    ctx.expect(
        settled,
        "planner-view-settles",
        harness_support::rough_planner_view_report(),
    );
    settled
}

/// One real drag from `from` by (70, 30), released as usual.
fn drag_by_hand(window: &RoughPlannerWindow, from: LogicalPosition) {
    let to = LogicalPosition::new(from.x + 70.0, from.y + 30.0);
    press(window, from);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(200);
    release(window, to);
}

/// Fails when Free Orientation switches itself off after the first drag while a design is
/// selected.
fn a_turn_goes_on_after_the_first_drag_of_a_selected_design(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let Some((centre, _)) = view_points(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let Some(before) = saved_stone(ctx, "Turn planned") else {
        return;
    };
    if !ctx.expect(
        stone_is_named(&window, centre),
        "stone-under-pointer",
        "the view names no stone under its middle",
    ) {
        return;
    }
    click(&window, centre);
    ctx.expect(
        model.get_selected_group() == 0,
        "the-design-row-is-selected",
        format!("row {}", model.get_selected_group()),
    );
    if !turning_by_hand(ctx, &model) {
        return;
    }
    drag_by_hand(&window, centre);
    if !picture_settles(ctx) {
        return;
    }
    ctx.expect(
        model.get_free_stone() == 0 && model.get_selected_group() == 0,
        "the-turn-outlives-its-first-drag",
        format!(
            "free stone {}, row {}",
            model.get_free_stone(),
            model.get_selected_group()
        ),
    );
    let camera = harness_support::rough_planner_camera();
    let Some(first) = saved_stone(ctx, "Turn first") else {
        return;
    };
    drag_by_hand(&window, centre);
    if !picture_settles(ctx) {
        return;
    }
    ctx.expect(
        harness_support::rough_planner_camera() == camera,
        "the-second-drag-turns-the-stone-not-the-view",
        format!(
            "camera {:?}, was {camera:?}",
            harness_support::rough_planner_camera()
        ),
    );
    let Some(second) = saved_stone(ctx, "Turn second") else {
        return;
    };
    ctx.expect(
        !same_piece(&first, &second),
        "the-second-drag-turns-the-stone",
        format!("both pieces are {:?}", first.piece_size_mm),
    );
    model.invoke_undo_shape();
    pump(200);
    model.invoke_undo_shape();
    pump(200);
    let Some(undone) = saved_stone(ctx, "Turn undone") else {
        return;
    };
    ctx.expect(
        same_piece(&undone, &before),
        "two-undos-bring-the-planned-piece",
        format!(
            "{:?}, planned {:?}",
            undone.piece_size_mm, before.piece_size_mm
        ),
    );
}

/// Fails when choosing another layout leaves the stone under the hand.
fn another_layout_ends_a_turn(ctx: &mut Ctx<'_>) {
    let Some(window) = planned(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !ctx.expect(
        model.get_results().row_count() >= 2,
        "two-layouts",
        format!("{} layout(s)", model.get_results().row_count()),
    ) || !turning_by_hand(ctx, &model)
    {
        return;
    }
    model.invoke_select_result(1);
    if !picture_settles(ctx) {
        return;
    }
    let Some((centre, _)) = view_points(ctx) else {
        return;
    };
    let could_undo = model.get_can_undo();
    let yaw = harness_support::rough_planner_camera().map(|camera| camera[0]);
    drag_by_hand(&window, centre);
    ctx.expect(
        model.get_free_stone() == -1
            && model.get_can_undo() == could_undo
            && harness_support::rough_planner_camera().map(|camera| camera[0]) != yaw,
        "another-layout-ends-the-turn",
        format!(
            "free stone {}, can undo {} (was {could_undo}), camera {:?}, yaw was {yaw:?}",
            model.get_free_stone(),
            model.get_can_undo(),
            harness_support::rough_planner_camera()
        ),
    );
}

/// The layout of a sapphire block with its crystal axis set and one stone, shown.
fn planned_with_axis(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    let window = opened(ctx)?;
    let model = window.global::<RoughPlanModel>();
    if let Err(text) = super::coverage::planner_axis::axis_set(&model) {
        ctx.expect(false, "axis-set", text);
        return None;
    }
    model.set_max_stones(1);
    let ran = PlanRequest::send(&window, || model.invoke_plan()).finish();
    if model.get_selected_result() != 0 {
        model.invoke_select_result(0);
    }
    let listed = wait_until(PLAN_WAIT, || {
        model.get_view_mode() == 1
            && !model.get_view_busy()
            && model.get_stone_rows().row_count() > 0
    });
    ctx.expect(
        listed && ran.is_ok(),
        "plan-gives-a-layout",
        format!("{ran:?}: {}", model.get_error_text()),
    );
    listed.then_some(window)
}

/// The rule column of the first stone row.
fn first_status(model: &RoughPlanModel<'_>) -> String {
    model
        .get_stone_rows()
        .row_data(0)
        .map_or_default(|row| row.status.to_string())
}

/// Fails when a click without a turn records a step or marks the stone as overridden.
fn a_click_during_free_orientation_changes_nothing(ctx: &mut Ctx<'_>) {
    let Some(window) = planned_with_axis(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !turning_by_hand(ctx, &model) || saved_stone(ctx, "Press before").is_none() {
        return;
    }
    let Some((centre, beside)) = view_points(ctx) else {
        return;
    };
    if !picture_settles(ctx) {
        return;
    }
    let before = (
        model.get_can_undo(),
        model.get_results_unsaved(),
        first_status(&model),
    );
    click(&window, beside);
    click(&window, centre);
    let after = (
        model.get_can_undo(),
        model.get_results_unsaved(),
        first_status(&model),
    );
    ctx.expect(
        after == before && !after.2.contains("overridden") && model.get_free_stone() == 0,
        "a-press-without-a-turn-changes-nothing",
        format!(
            "{after:?}, was {before:?}, free stone {}",
            model.get_free_stone()
        ),
    );
    drag_by_hand(&window, centre);
    wait_until(Duration::from_secs(15), || {
        first_status(&model).contains("overridden")
    });
    ctx.expect(
        model.get_can_undo() && first_status(&model).contains("overridden"),
        "a-drag-is-recorded",
        format!(
            "can undo {}, row {:?}",
            model.get_can_undo(),
            first_status(&model)
        ),
    );
}

/// Whether there are stone rows and each of them has its angle.
fn rows_have_angles(model: &RoughPlanModel<'_>) -> bool {
    let rows = model.get_stone_rows();
    rows.row_count() > 0 && rows.iter().all(|row| row.angle_text.starts_with("Axis "))
}

/// Fails when the stone rows make the window thread read a design: when a plan lands, or at a
/// click on another layout while the library is held.
fn selecting_a_layout_leaves_the_window_free_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let Some(window) = opened(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if let Err(text) = super::coverage::planner_axis::axis_set(&model) {
        ctx.expect(false, "axis-set", text);
        return;
    }
    let ran = PlanRequest::send(&window, || model.invoke_plan()).finish();
    if !ctx.expect(ran.is_ok(), "plan-runs", format!("{ran:?}")) || !ctx.expect(
        model.get_results().row_count() >= 2,
        "two-layouts",
        format!("{} layout(s)", model.get_results().row_count()),
    ) {
        return;
    }
    ctx.wait_for(
        "the stone rows of the first layout have their angles",
        Duration::from_secs(30),
        || rows_have_angles(&model),
    );
    wait_until(PLAN_WAIT, || {
        harness_support::rough_planner_view_unsettled().is_none()
    });
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    model.invoke_select_result(1);
    let listed = model.get_stone_rows().row_count();
    let marker = super::vault_held_save::event_loop_marker(ctx);
    ctx.expect(
        listed > 0,
        "rows-at-once",
        "the second layout lists no stone",
    );
    ctx.expect(
        marker && hold.still_held(),
        "window-stays-free",
        "the click waited for the library",
    );
    drop(hold);
    ctx.wait_for(
        "the stone rows of the second layout have their angles",
        Duration::from_secs(30),
        || rows_have_angles(&model),
    );
}

fn undo_redo_and_open_during_a_drag(ctx: &mut Ctx<'_>) {
    undo_and_redo_during_a_drag(ctx);
    open_during_a_drag(ctx);
}

/// Fails when the Lock drops the unfinished drag, so that the next plan
/// keeps the piece from before it.
fn click_then_lock_during_a_drag(ctx: &mut Ctx<'_>) {
    let Some((before, turned)) = released_drag(ctx) else {
        return;
    };
    if !ctx.expect(
        !same_piece(&before, &turned),
        "the-drag-turns-the-stone",
        format!("the piece stayed {:?}", before.piece_size_mm),
    ) {
        return;
    }
    // The same drag from the same start, this time still held at the Lock.
    let Some(window) = planned(ctx) else {
        return;
    };
    let Some(at) = hold_turn(ctx, &window) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.invoke_stone_action(0, harness_support::stone_menu::LOCK, "".into());
    pump(200);
    let request = PlanRequest::send(&window, || model.invoke_plan());
    // The pointer stays down until the plan has started.
    let replaced = request.replace();
    release(&window, at);
    if let Err(why) = replaced.and_then(|()| request.finish()) {
        ctx.expect(false, "the-next-plan-runs", why);
        return;
    }
    let Some(kept) = saved_stone(ctx, "Held drag locked") else {
        return;
    };
    ctx.expect(
        same_piece(&kept, &turned),
        "the-lock-keeps-the-shown-piece",
        format!(
            "locked {:?}, turned {:?}, before {:?}",
            kept.piece_size_mm, turned.piece_size_mm, before.piece_size_mm
        ),
    );
}
