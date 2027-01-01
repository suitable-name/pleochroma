//! Scenarios of the rules on the picture that need the wired window: what a release of a handle
//! that turned nothing reports to a lesson, and what a lesson's lock does to the axis handle.

use super::{Scenario, angles, design_in, existing_install, show_handles};
use crate::support::{Ctx, app::pump, driving, settle_solid_view};
use pleochroma_cut::{
    CrystalAxisModel, EditorModel, GuideModel, MainWindow, ManipulateModel, harness_support,
};
use pleochroma_editor::guide::viewing_events::CRYSTAL_AXIS_DRAGGED;
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "shared_axis_release_without_a_turn",
            seed: existing_install,
            run: release_without_a_turn,
        },
        Scenario {
            name: "shared_axis_handle_obeys_the_lesson_lock",
            seed: existing_install,
            run: handle_under_a_lesson_lock,
        },
    ]
}

/// A lesson that locks the design settings locks the handle: the hover and the press say why,
/// no axis drag is granted, and the same motion orbits instead.
fn handle_under_a_lesson_lock(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1920, 1200);
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = design_in(ctx.app, "tanzanite") {
        ctx.expect(false, "axis-lock-setup", reason);
        return;
    }
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    if !ctx.expect(show_handles(&ui, 0), "axis-lock-overlay", "no overlay") {
        return;
    }
    // The overlay edits advance the design while retaining the last solid. Settle a solve
    // of those edits before judging pointer hits against the rendered viewport.
    ui.global::<EditorModel>().invoke_solve();
    let guide = ui.global::<GuideModel>();
    // A guide without steps locks every group.
    guide.set_open(true);
    drag_axis_tip(ctx, &ui, true);
    guide.set_open(false);
    drag_axis_tip(ctx, &ui, false);
    ctx.check_health("shared axis handle under a lesson lock");
}

/// Finds the primary handle in the current, fully drawn viewport and checks its hit through
/// the real pointer path. Both ends of the gesture must be in the picture's clear interior.
fn hover_axis_tip(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(LogicalPosition, LogicalPosition)> {
    if let Err(reason) = settle_solid_view(ui) {
        ctx.expect(false, "axis-lock-frame", reason);
        return None;
    }
    let axis = ui.global::<CrystalAxisModel>();
    axis.invoke_overlay_changed();
    let Some(viewport) = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_all()
        .into_iter()
        .find(|view| view.size().width > 0.0 && view.size().height > 0.0)
    else {
        ctx.expect(false, "axis-lock-viewport", "no viewport on screen");
        return None;
    };
    let origin = viewport.absolute_position();
    let size = viewport.size();
    let (x, y) = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    let dx = if x <= size.width / 2.0 { 40.0 } else { -40.0 };
    let dy = if y <= size.height / 2.0 { 20.0 } else { -20.0 };
    let clear = |x: f32, y: f32| {
        x > 32.0 && x < size.width - 32.0 && y > 48.0 && y < size.height - 48.0
    };
    if !ctx.expect(
        axis.get_overlay_visible() && clear(x, y) && clear(x + dx, y + dy),
        "axis-lock-tip",
        format!("the axis tip ({x}, {y}) is outside the viewport's interior {size:?}"),
    ) {
        return None;
    }
    let from = LogicalPosition::new(origin.x + x, origin.y + y);
    let to = LogicalPosition::new(from.x + dx, from.y + dy);
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(50);
    if !ctx.expect(axis.get_hovered() == -1, "axis-lock-away", "the pointer away from the tip still hits an axis") {
        return None;
    }
    window.dispatch_event(WindowEvent::PointerMoved { position: from });
    ctx.wait_for("the real pointer hits the primary axis", Duration::from_secs(5), || {
        axis.get_hovered() == 0
    }).then_some((from, to))
}

/// An identical gesture must orbit only when the lesson refuses the primary handle.
fn drag_axis_tip(ctx: &mut Ctx<'_>, ui: &MainWindow, locked: bool) {
    let Some((from, to)) = hover_axis_tip(ctx, ui) else {
        return;
    };
    let axis = ui.global::<CrystalAxisModel>();
    let guide = ui.global::<GuideModel>();
    let manipulate = ui.global::<ManipulateModel>();
    let window = ui.window();
    let start = angles(ui);
    let camera = harness_support::camera_pose();
    let hover_hint = manipulate.get_hint_text();
    window.dispatch_event(WindowEvent::PointerPressed {
        position: from,
        button: PointerEventButton::Left,
    });
    let grabbed = axis.get_dragging();
    if locked {
        let press_hint = manipulate.get_hint_text();
        let wanted = guide.get_locked_hint();
        ctx.expect(
            !grabbed && !wanted.is_empty() && hover_hint == wanted && press_hint == wanted,
            "axis-lock-refused",
            format!("grabbed {grabbed}, hover {hover_hint:?}, press {press_hint:?}"),
        );
    }
    window.dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(100);
    let turned = angles(ui);
    let after = harness_support::camera_pose();
    if !locked && grabbed {
        driving::stroke(window, Key::Escape);
    }
    window.dispatch_event(WindowEvent::PointerReleased {
        position: to,
        button: PointerEventButton::Left,
    });
    pump(100);
    if locked {
        ctx.expect(
            turned == start && angles(ui) == start,
            "axis-lock-unchanged",
            format!("{start:?} became {turned:?}"),
        );
        ctx.expect(
            !grabbed && after != camera,
            "axis-lock-orbit",
            format!("grabbed {grabbed}, the camera went from {camera:?} to {after:?}"),
        );
    } else {
        ctx.expect(
            grabbed && turned != start && after == camera
                && !axis.get_dragging() && angles(ui) == start,
            "axis-lock-open",
            format!("grabbed {grabbed}, angles {start:?} to {turned:?}, camera {camera:?} to {after:?}"),
        );
    }
}

/// How many times the axis drag was reported to a lesson.
fn reported() -> usize {
    harness_support::tutorial_events()
        .iter()
        .filter(|event| event.as_str() == CRYSTAL_AXIS_DRAGGED)
        .count()
}

/// A press and release, and a drag back to its start, turn nothing; a drag that stays away is
/// reported once.
fn release_without_a_turn(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = design_in(ctx.app, "tanzanite") {
        ctx.expect(false, "axis-release-setup", reason);
        return;
    }
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    if !ctx.expect(
        show_handles(&ui, 0),
        "axis-release-overlay",
        "no overlay",
    ) {
        return;
    }
    let axis = ui.global::<CrystalAxisModel>();
    let mut before = reported();
    for (what, moves, expected) in [
        ("a press and release", &[][..], 0),
        ("a drag back to its start", &[(12.0, 6.0), (0.0, 0.0)][..], 0),
        ("a drag that stays away", &[(12.0, 6.0)][..], 1),
    ] {
        axis.invoke_overlay_changed();
        pump(200);
        let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
        axis.invoke_drag_begin(0, tip.0, tip.1);
        for &(dx, dy) in moves {
            axis.invoke_drag_move(tip.0 + dx, tip.1 + dy);
            pump(100);
        }
        axis.invoke_drag_end();
        pump(400);
        let now = reported();
        ctx.expect(
            now - before == expected,
            "axis-release-report",
            format!("{what} reported {} times", now - before),
        );
        before = now;
    }
    ctx.check_health("shared axis release without a turn");
}
