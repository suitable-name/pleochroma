//! Scenarios: the two split bars of the wired window, dragged past their limits and worked from
//! the keyboard.

use super::super::{Scenario, existing_install};
use super::{design, handle, move_to, press_at, release_at};
use crate::support::{
    Ctx,
    app::pump,
    driving::{send_held, stroke},
};
use pleochroma_cut::{EditorModel, MainWindow, harness_routes::operator::HeldKey};
use slint::{ComponentHandle, SharedString, platform::Key};
use std::{cell::Cell, rc::Rc};
use uiprobe::AccessibleRole;

/// How many Tabs may pass before the bar is given up.
const MAX_TABS: usize = 400;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_split_handle_waits_for_the_pointer_to_come_back",
            seed: existing_install,
            run: waits_for_the_pointer,
        },
        Scenario {
            name: "a_split_handle_works_from_the_keyboard",
            seed: existing_install,
            run: works_from_the_keyboard,
        },
    ]
}

/// The middle of the upright or the flat bar.
fn middle(ctx: &mut Ctx<'_>, upright: bool) -> Option<(f32, f32)> {
    let Some(bar) = handle(ctx.app, upright) else {
        ctx.expect(
            false,
            "split-handle",
            format!("no handle, upright {upright}"),
        );
        return None;
    };
    let (at, size) = (bar.absolute_position(), bar.size());
    Some((at.x + size.width / 2.0, at.y + size.height / 2.0))
}

/// Drags the bar past the smallest size and back: it reads `smallest` until the pointer is back.
fn past_and_back(
    ctx: &mut Ctx<'_>,
    upright: bool,
    smallest: f32,
    value: &dyn Fn(&MainWindow) -> f32,
) {
    let ui = ctx.app.ui().clone_strong();
    let Some((x, y)) = middle(ctx, upright) else {
        return;
    };
    let start = value(&ui);
    let at = |offset: f32| {
        if upright {
            (x + offset, y)
        } else {
            (x, y + offset)
        }
    };
    press_at(&ui, x, y);
    for (offset, wanted) in [
        (60.0, start - 60.0),
        (300.0, smallest),
        (150.0, smallest),
        (60.0, start - 60.0),
    ] {
        let (to_x, to_y) = at(offset);
        move_to(&ui, to_x, to_y);
        let now = value(&ui);
        ctx.expect(
            (now - wanted).abs() < 0.5,
            "split-handle-waits",
            format!("upright {upright}, {offset} px from the press: {now}, expected {wanted}"),
        );
    }
    let (to_x, to_y) = at(60.0);
    release_at(&ui, to_x, to_y);
    pump(300);
}

fn waits_for_the_pointer(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_dock_width(700.0);
    editor.set_inspector_height(500.0);
    pump(400);
    let width = |ui: &MainWindow| ui.global::<EditorModel>().get_dock_width();
    let height = |ui: &MainWindow| ui.global::<EditorModel>().get_inspector_height();
    past_and_back(ctx, true, 600.0, &width);

    // The inspector's floor is what a drag far past it leaves.
    let Some((x, y)) = middle(ctx, false) else {
        return;
    };
    press_at(&ui, x, y);
    move_to(&ui, x, y + 600.0);
    release_at(&ui, x, y + 600.0);
    let floor = height(&ui);
    editor.set_inspector_height(floor + 100.0);
    pump(400);
    past_and_back(ctx, false, floor, &height);
    ctx.check_health("split handles past their limits");
}

/// Tabs to the side panel's bar: the split bar that answers Left. Leaves the width one step wider.
fn tab_to_the_width_bar(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    for _ in 0..MAX_TABS {
        stroke(ui.window(), SharedString::from(Key::Tab));
        let path = pleochroma_cut::harness_support::focus_path(ui.window());
        if !path.iter().any(|name| name == "SplitHandle") {
            continue;
        }
        let before = editor.get_dock_width();
        stroke(ui.window(), SharedString::from(Key::LeftArrow));
        if editor.get_dock_width() > before {
            return true;
        }
    }
    false
}

fn works_from_the_keyboard(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_dock_width(700.0);
    pump(400);
    if !ctx.expect(
        tab_to_the_width_bar(&ui),
        "split-handle-tab",
        "Tab never reached the side panel's bar",
    ) {
        return;
    }
    let reads = |ctx: &mut Ctx<'_>, step: &str, wanted: f32| {
        let now = ui.global::<EditorModel>().get_dock_width();
        ctx.expect(
            (now - wanted).abs() < 0.5,
            "split-handle-key",
            format!("{step}: {now}, expected {wanted}"),
        );
    };
    reads(ctx, "Left", 716.0);
    for _ in 0..2 {
        stroke(ui.window(), SharedString::from(Key::RightArrow));
    }
    reads(ctx, "Right twice", 684.0);
    stroke(ui.window(), SharedString::from(Key::Home));
    reads(ctx, "Home", 600.0);
    stroke(ui.window(), SharedString::from(Key::RightArrow));
    reads(ctx, "Right at the limit", 600.0);
    let bar = ctx
        .app
        .main_view()
        .by_label("Side Panel Width")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Slider));
    let Some(bar) = bar else {
        ctx.expect(false, "split-handle-slider", "the bar is not a slider");
        return;
    };
    bar.invoke_accessible_increment_action();
    pump(200);
    reads(ctx, "increment", 616.0);

    let saved = Rc::new(Cell::new(false));
    let seen = Rc::clone(&saved);
    editor.on_save_native(move || seen.set(true));
    send_held(ui.window(), HeldKey::Control, true);
    stroke(ui.window(), "s");
    send_held(ui.window(), HeldKey::Control, false);
    ctx.expect(
        saved.get(),
        "split-handle-shortcut",
        "Ctrl+S on the bar did not reach the window",
    );
    ctx.check_health("split handle from the keyboard");
}
