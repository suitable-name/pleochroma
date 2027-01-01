//! The keyboard around the rig gallery and the reset question of the side panel's look tabs, in
//! the wired main window.

use super::Scenario;
use crate::support::{Ctx, ElementHandle, app::pump};
use pleochroma_cut::{MainWindow, ParametersModel, ViewportModel};
use slint::{ComponentHandle, Model, platform::PointerEventButton};
use uiprobe::AccessibleRole;

/// More than the focus stops before any control of the window.
const MAX_TABS: usize = 400;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_rig_gallery_gives_the_keyboard_back",
            seed: super::existing_install,
            run: the_rig_gallery_gives_the_keyboard_back,
        },
        Scenario {
            name: "the_reset_question_is_answered_from_the_keyboard",
            seed: super::existing_install,
            run: the_reset_question_is_answered_from_the_keyboard,
        },
    ]
}

fn button(ctx: &Ctx<'_>, label: &str) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
}

fn holds(ctx: &Ctx<'_>, ui: &MainWindow, label: &str) -> bool {
    button(ctx, label)
        .is_some_and(|element| pleochroma_cut_ui_units::element_holds_keyboard(ui, &element))
}

/// Presses Tab until `label` has the keyboard; `false` after a finding.
fn tab_to(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str) -> bool {
    let reached = (0..MAX_TABS).any(|_| {
        ctx.press("Tab");
        holds(ctx, ui, label)
    });
    ctx.expect(reached, "keyboard-reaches", format!("Tab never reaches {label}"))
}

fn expect_holds(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str, after: &str) {
    let held = holds(ctx, ui, label);
    ctx.expect(
        held,
        "keyboard-returns",
        format!("after {after}, {label} does not have the keyboard"),
    );
}

fn press_and_settle(ctx: &mut Ctx<'_>, key: &str) {
    ctx.press(key);
    pump(300);
}

fn the_rig_gallery_gives_the_keyboard_back(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    if !tab_to(ctx, &ui, "Lighting Rig") {
        return;
    }
    let gallery_open = |ctx: &Ctx<'_>| ctx.app.main_view().has("Close Lighting Rigs");

    press_and_settle(ctx, "Space");
    let opened = gallery_open(ctx);
    ctx.expect(opened, "rig-gallery-opens", "Space on Change opened no gallery");
    press_and_settle(ctx, "Escape");
    let closed = !gallery_open(ctx);
    ctx.expect(closed, "rig-gallery-closes", "Escape did not close the gallery");
    expect_holds(ctx, &ui, "Lighting Rig", "Escape");

    let viewport = ui.global::<ViewportModel>();
    let last = i32::try_from(viewport.get_lighting_rigs().row_count()).map_or(0, |rows| rows - 1);
    press_and_settle(ctx, "Space");
    press_and_settle(ctx, "Shift+Tab");
    press_and_settle(ctx, "Return");
    ctx.expect(
        viewport.get_selected_lighting_index() == last && !gallery_open(ctx),
        "rig-gallery-picks",
        "Return on the last row did not pick it and close the gallery",
    );
    expect_holds(ctx, &ui, "Lighting Rig", "a pick");

    press_and_settle(ctx, "Space");
    if let Some(close) = button(ctx, "Close Lighting Rigs") {
        close.mock_single_click(PointerEventButton::Left);
        pump(300);
    }
    let closed = !gallery_open(ctx);
    ctx.expect(closed, "rig-gallery-closes", "the close button did not close the gallery");
    ctx.check_health("rig gallery from the keyboard");
}

fn the_reset_question_is_answered_from_the_keyboard(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    if !tab_to(ctx, &ui, "Reset This Tab") {
        return;
    }
    press_and_settle(ctx, "Space");
    expect_holds(ctx, &ui, "Cancel", "Space on the link");
    press_and_settle(ctx, "Escape");
    expect_holds(ctx, &ui, "Reset This Tab", "Escape");
    press_and_settle(ctx, "Space");
    press_and_settle(ctx, "Shift+Tab");
    press_and_settle(ctx, "Space");
    expect_holds(ctx, &ui, "Reset This Tab", "Confirm");
    press_and_settle(ctx, "Space");
    press_and_settle(ctx, "Return");
    expect_holds(ctx, &ui, "Reset This Tab", "Cancel");
    ctx.check_health("reset question from the keyboard");
}
