//! The "?" of the planner's Crystal Axis step opens the manual at the axis of the rough.

use super::super::{Scenario, existing_install};
use super::open_planner;
use crate::support::{
    Ctx, WindowView,
    app::{pump, wait_until},
    driving, library_designs,
};
use pleochroma_cut::{
    HelpModel, RoughPlanModel, RoughPlannerWindow,
    gui::help::{close_help_window, topics},
    harness_support,
};
use slint::{
    ComponentHandle, Model,
    platform::{Key, PointerEventButton},
};
use std::time::Duration;

/// How long the manual, and the planner's material, may take.
const WAIT: Duration = Duration::from_mins(1);
/// What a screen reader hears of the "?" of the Crystal Axis step.
const BUTTON: &str =
    "Help: Open the manual page on the crystal axis of the rough and the orientation rule";
/// Tab presses before the scenario gives up on reaching the button.
const MAX_TABS: usize = 200;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_question_mark_of_the_crystal_axis_step_opens_its_chapter",
        seed: existing_install,
        run: question_mark_opens_its_chapter,
    }]
}

/// The chapter the help window shows, once its page is there.
fn shown_chapter(ctx: &mut Ctx<'_>) -> Option<String> {
    ctx.wait_for("the manual's page", WAIT, || {
        harness_support::help_window()
            .is_some_and(|window| window.global::<HelpModel>().get_blocks().row_count() > 0)
    });
    harness_support::help_window()
        .map(|window| window.global::<HelpModel>().get_chapter_title().to_string())
}

/// The planner with a sapphire block and the Crystal Axis step open.
fn axis_step(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    let window = open_planner(ctx)?;
    let model = window.global::<RoughPlanModel>();
    let sapphire = model
        .get_materials()
        .iter()
        .position(|name| name.to_lowercase().contains("sapphire"))
        .and_then(|index| i32::try_from(index).ok());
    ctx.expect(
        sapphire.is_some(),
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
    let available = wait_until(Duration::from_secs(10), || model.get_axis_available());
    ctx.expect(
        available,
        "planner-axis",
        "a sapphire block offers no crystal axis",
    );
    model.set_open_step(1);
    pump(300);
    Some(window)
}

/// One key press and release in the planner window.
fn stroke(window: &RoughPlannerWindow, text: slint::SharedString) {
    driving::stroke_for(window.window(), text, 80);
}

/// Presses the "?" with the pointer; whether it was there.
fn click_question_mark(window: &RoughPlannerWindow) -> bool {
    let found = WindowView::of("RoughPlannerWindow", window)
        .by_label(BUTTON)
        .into_iter()
        .find(|element| element.size().width > 0.0);
    let Some(button) = found else {
        return false;
    };
    button.mock_single_click(PointerEventButton::Left);
    pump(300);
    true
}

/// Tabs to the "?" and presses Space on it; whether the keyboard reached it.
fn space_on_question_mark(window: &RoughPlannerWindow) -> bool {
    for _ in 0..MAX_TABS {
        stroke(window, Key::Tab.into());
        if harness_support::focus_path(window.window())
            .iter()
            .any(|name| name == "HelpButton")
        {
            stroke(window, " ".into());
            pump(300);
            return true;
        }
    }
    false
}

/// A "?" that does nothing leaves no help window after the pointer or after Space.
fn question_mark_opens_its_chapter(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<HelpModel>()
        .invoke_open_topic(topics::CRYSTAL_AXIS_ROUGH.into());
    let wanted = shown_chapter(ctx);
    ctx.expect(
        wanted.is_some(),
        "axis-help-reference",
        "the main window opened no help window",
    );
    close_help_window();
    let Some(window) = axis_step(ctx) else {
        return;
    };

    let pressed = click_question_mark(&window);
    let shown = shown_chapter(ctx);
    ctx.expect(
        pressed && shown == wanted,
        "axis-help-pointer",
        format!("pressed {pressed}, chapter {shown:?}, wanted {wanted:?}"),
    );
    close_help_window();
    pump(200);

    let reached = space_on_question_mark(&window);
    let shown = shown_chapter(ctx);
    ctx.expect(
        reached && shown == wanted,
        "axis-help-space",
        format!("reached {reached}, chapter {shown:?}, wanted {wanted:?}"),
    );
    close_help_window();
}
