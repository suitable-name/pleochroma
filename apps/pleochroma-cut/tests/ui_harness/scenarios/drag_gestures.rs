//! Scenarios: the split handles, a slider's cancelled drag, a press on a slider's thumb and a
//! disabled slider, driven with real pointer, key and accessibility events.
//!
//! A cancelled gesture is the pointer leaving the window while pressed: the `TouchArea` then
//! reports a Cancel that carries no button.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, signed_angles, template_design},
    existing_install, first_run,
};
use crate::support::{
    Ctx, ElementHandle, HarnessApp,
    app::{drain_events, pump, wait_until},
    driving::stroke,
};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, SliderModel, SliderSpec,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod drawn_width;
mod first_start;
mod inspector;
mod slice_combined;
mod small_screen;
mod split_handles;

/// A window wide and tall enough for both split handles to have room to move.
const ROOMY: (u32, u32) = (1600, 1400);
/// `EditorModel.inspector_tab` of the Preform tab.
const PREFORM_TAB: i32 = 1;
/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// The shape index whose sizes come from the rough itself: the size sliders are disabled.
const MEASURED_SHAPE: i32 = 2;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        Scenario {
            name: "split_handles_follow_the_pointer_after_each_relayout",
            seed: existing_install,
            run: split_handles,
        },
        Scenario {
            name: "the_inspector_in_the_wired_window",
            seed: existing_install,
            run: inspector::inspector_height,
        },
        Scenario {
            name: "a_drag_of_the_panel_against_its_limit_keeps_a_larger_choice",
            seed: existing_install,
            run: panel_limit,
        },
        Scenario {
            name: "a_first_start_leaves_the_layout_untouched",
            seed: first_run,
            run: first_start::a_drag_and_a_header_click_are_kept_and_a_lesson_is_not,
        },
        Scenario {
            name: "a_layout_of_the_cutter_is_kept_on_a_small_screen",
            seed: existing_install,
            run: small_screen::a_layout_of_the_cutter_is_kept_on_a_small_screen,
        },
        Scenario {
            name: "slider_cancel_restores_and_commits_nothing",
            seed: existing_install,
            run: slider_cancel,
        },
        Scenario {
            name: "slider_thumb_press_keeps_typed_digits",
            seed: existing_install,
            run: thumb_press,
        },
        Scenario {
            name: "disabled_slider_takes_no_key_or_accessible_step",
            seed: existing_install,
            run: disabled_slider,
        },
    ];
    scenarios.extend(drawn_width::scenarios());
    scenarios.extend(split_handles::scenarios());
    scenarios.extend(slice_combined::scenarios());
    scenarios
}

/// A design on the Design place in the roomy window; `false` when none came up.
pub(super) fn design(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the first solve ends", Duration::from_secs(60), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    ctx.app.set_size(ROOMY.0, ROOMY.1);
    pump(400);
    true
}

fn send(ui: &MainWindow, event: WindowEvent) {
    ui.window().dispatch_event(event);
    drain_events();
    pump(80);
}

pub(super) fn move_to(ui: &MainWindow, x: f32, y: f32) {
    send(
        ui,
        WindowEvent::PointerMoved {
            position: LogicalPosition::new(x, y),
        },
    );
}

pub(super) fn press_at(ui: &MainWindow, x: f32, y: f32) {
    move_to(ui, x, y);
    send(
        ui,
        WindowEvent::PointerPressed {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        },
    );
}

pub(super) fn release_at(ui: &MainWindow, x: f32, y: f32) {
    send(
        ui,
        WindowEvent::PointerReleased {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        },
    );
}

/// The split handle that is an upright bar (`upright`) or a flat one.
fn handle(app: &HarnessApp, upright: bool) -> Option<ElementHandle> {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("SplitHandle")
        .find_all()
        .into_iter()
        .find(|e| (e.size().width < e.size().height) == upright && e.size().width > 0.0)
}

/// Drags `bar` three steps of 5 px and checks `value` follows the whole displacement from the
/// press: each step adds `gain`. A move after the release changes nothing.
fn drag_three_steps(
    ctx: &mut Ctx<'_>,
    upright: bool,
    step: f32,
    gain: f32,
    value: &dyn Fn(&MainWindow) -> f32,
) {
    let ui = ctx.app.ui().clone_strong();
    let Some(bar) = handle(ctx.app, upright) else {
        ctx.expect(
            false,
            "split-handle",
            format!("no handle, upright {upright}"),
        );
        return;
    };
    let (at, size) = (bar.absolute_position(), bar.size());
    // Away from the handle's origin along the dragged axis.
    let (mut x, mut y) = if upright {
        (at.x + 4.0, at.y + size.height / 2.0)
    } else {
        (at.x + size.width / 2.0, at.y + 4.0)
    };
    let start = value(&ui);
    press_at(&ui, x, y);
    for moved in [1.0_f32, 2.0, 3.0] {
        if upright {
            x += step;
        } else {
            y += step;
        }
        move_to(&ui, x, y);
        let now = value(&ui);
        ctx.expect(
            gain.mul_add(moved, start - now).abs() < 0.01,
            "split-handle-follows",
            format!("upright {upright}, move {moved} of {step} px: {start} became {now}"),
        );
    }
    release_at(&ui, x, y);
    let released = value(&ui);
    if upright {
        move_to(&ui, x + 40.0, y);
    } else {
        move_to(&ui, x, y + 40.0);
    }
    ctx.expect(
        (value(&ui) - released).abs() < 0.01,
        "split-handle-released",
        format!(
            "a move without a press moved the split from {released} to {}",
            value(&ui)
        ),
    );
}

/// Fails when the handle measures the pointer in its own coordinates (it
/// moves with the pointer, so the second step is lost) or the sign of an axis is wrong.
fn split_handles(ctx: &mut Ctx<'_>) {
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
    // The dock is right of its handle: left grows it. The inspector is below: up grows it.
    drag_three_steps(ctx, true, -5.0, 5.0, &width);
    drag_three_steps(ctx, true, 5.0, -5.0, &width);
    drag_three_steps(ctx, false, -5.0, 5.0, &height);
    drag_three_steps(ctx, false, 5.0, -5.0, &height);
    ctx.check_health("split handles dragged");
}

/// A panel wider than the window can draw keeps its choice under a drag against the limit, and
/// follows a drag away from it.
fn panel_limit(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    ctx.app.set_size(1200, 900);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_dock_width(900.0);
    pump(400);
    let drawn = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("DesignPanel")
        .find_first()
        .map(|panel| panel.size().width);
    let Some(drawn) = drawn else {
        ctx.expect(false, "design-panel", "no side panel");
        return;
    };
    ctx.expect(
        drawn < 900.0,
        "panel-drawn-width",
        format!("the panel is drawn {drawn} px wide"),
    );
    // Left is against the widest, right is away from it.
    for (by, wanted) in [(-10.0, 900.0), (10.0, drawn - 10.0)] {
        let Some(bar) = handle(ctx.app, true) else {
            ctx.expect(false, "split-handle", "no upright handle");
            return;
        };
        let (at, size) = (bar.absolute_position(), bar.size());
        let (x, y) = (at.x + size.width / 2.0, at.y + size.height / 2.0);
        press_at(&ui, x, y);
        move_to(&ui, x + by, y);
        release_at(&ui, x + by, y);
        pump(300);
        let chosen = editor.get_dock_width();
        ctx.expect(
            (chosen - wanted).abs() < 0.5,
            "panel-limit-drag",
            format!("a drag by {by} px chose {chosen}, expected {wanted}"),
        );
    }
    ctx.check_health("panel dragged against its limit");
}

/// The slider labelled `label`, if it is on screen.
pub(super) fn slider(app: &HarnessApp, label: &str) -> Option<ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Slider) && e.size().width > 0.0)
}

/// What the angle slider reads (it follows the Angle field).
fn reading(app: &HarnessApp, label: &str) -> String {
    slider(app, label)
        .and_then(|e| e.accessible_value())
        .map_or_default(|value| value.to_string())
}

/// The place `fraction` along the slider `label`, on its rail.
fn rail(app: &HarnessApp, label: &str, fraction: f32) -> Option<(f32, f32)> {
    let element = slider(app, label)?;
    let (at, size) = (element.absolute_position(), element.size());
    Some((size.width.mul_add(fraction, at.x), at.y + 11.0))
}

/// The first pavilion tier that no relation drives.
pub(super) fn free_pavilion(editor: &EditorModel<'_>) -> Option<i32> {
    let at = editor
        .get_tiers()
        .iter()
        .position(|tier| tier.block == "Pavilion" && tier.relation_text.is_empty())?;
    i32::try_from(at).ok()
}

/// The text of the Tier form's "Angle in Degrees" field.
fn angle_text(app: &HarnessApp) -> Option<String> {
    app.main_view()
        .by_label("Angle in Degrees")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .and_then(|field| field.accessible_value())
        .map(|text| text.to_string())
}

/// The number of undo steps. The History list is only rebuilt while its tab shows, so this
/// shows the tab for a moment and goes back to the one that was open.
pub(super) fn step_count(ui: &MainWindow) -> i32 {
    let editor = ui.global::<EditorModel>();
    let tab = editor.get_inspector_tab();
    editor.set_inspector_tab(HISTORY_TAB);
    pump(400);
    let count = ui.global::<HistoryModel>().get_step_count();
    editor.set_inspector_tab(tab);
    pump(400);
    count
}

/// The middle of the thumb of the slider `label` that shows `spec`.
fn thumb(app: &HarnessApp, label: &str, spec: &SliderSpec) -> Option<(f32, f32)> {
    let element = slider(app, label)?;
    let (at, size) = (element.absolute_position(), element.size());
    let share = ((spec.value - spec.minimum) / (spec.maximum - spec.minimum)).clamp(0.0, 1.0);
    Some((share.mul_add(size.width - 14.0, at.x + 7.0), at.y + 13.0))
}

/// The middle of the thumb of the pavilion angle slider.
pub(super) fn angle_thumb(app: &HarnessApp, ui: &MainWindow) -> Option<(f32, f32)> {
    let text = angle_text(app)?;
    let ri = ui.global::<EditorModel>().get_effective_ri_text();
    let spec =
        ui.global::<SliderModel>()
            .invoke_angle_spec("Pavilion".into(), text.into(), "".into(), ri);
    thumb(app, "Pavilion Angle", &spec)
}

/// A press on the thumb, still or with a shake of 1 px, keeps the typed digits.
fn thumb_press_keeps_the_angle(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let (before, steps) = (signed_angles(), step_count(ui));
    for shake in [0.0_f32, 1.0] {
        let Some((x, y)) = angle_thumb(ctx.app, ui) else {
            ctx.expect(false, "slider-shown", "the angle slider is not on screen");
            return;
        };
        press_at(ui, x, y);
        move_to(ui, x + shake, y);
        release_at(ui, x + shake, y);
        pump(300);
        let text = angle_text(ctx.app);
        let now = step_count(ui);
        ctx.expect(
            signed_angles() == before && now == steps && text.as_deref() == Some("41.237"),
            "slider-thumb-press",
            format!(
                "shake {shake}: field {text:?}, design changed {}, steps {now} (was {steps})",
                signed_angles() != before
            ),
        );
    }
}

/// A press on the rail and a drag of 40 px make one undo step each.
fn rail_press_and_drag_commit_once(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let label = "Pavilion Angle";
    let steps = step_count(ui);
    let (Some((thumb_x, _)), Some(high), Some(low)) = (
        angle_thumb(ctx.app, ui),
        rail(ctx.app, label, 0.85),
        rail(ctx.app, label, 0.15),
    ) else {
        ctx.expect(false, "slider-shown", "the angle slider is not on screen");
        return;
    };
    let (x, y) = if (high.0 - thumb_x).abs() > 40.0 {
        high
    } else {
        low
    };
    let held = signed_angles();
    press_at(ui, x, y);
    release_at(ui, x, y);
    let jumped = wait_until(Duration::from_secs(10), || signed_angles() != held);
    let now = step_count(ui);
    ctx.expect(
        jumped && now == steps + 1,
        "slider-rail-press",
        format!("{steps} steps, then {now}"),
    );

    let Some((x, y)) = angle_thumb(ctx.app, ui) else {
        ctx.expect(false, "slider-shown", "the angle slider is not on screen");
        return;
    };
    // Towards the end of the rail that has room.
    let to = if x > f32::midpoint(low.0, high.0) {
        x - 40.0
    } else {
        x + 40.0
    };
    let held = signed_angles();
    press_at(ui, x, y);
    move_to(ui, to, y);
    release_at(ui, to, y);
    let dragged = wait_until(Duration::from_secs(10), || signed_angles() != held);
    let now = step_count(ui);
    ctx.expect(
        dragged && now == steps + 2,
        "slider-thumb-drag",
        format!("{steps} steps before the two gestures, now {now}"),
    );
}

/// A press on the Half-Width thumb keeps the typed digits.
fn thumb_press_keeps_the_half_width(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(PREFORM_TAB);
    editor.set_preform_shape_index(1);
    editor.set_preform_half_width("1.2345".into());
    pump(500);
    let spec = ui.global::<SliderModel>().invoke_preform_spec(
        "half_width".into(),
        editor.get_preform_half_width(),
        editor.get_preform_depth(),
        editor.get_design_girdle_diameter_text(),
    );
    let Some((x, y)) = thumb(ctx.app, "Half-Width", &spec) else {
        ctx.expect(false, "slider-shown", "the Half-Width slider is not on screen");
        return;
    };
    press_at(ui, x, y);
    release_at(ui, x, y);
    pump(300);
    let text = editor.get_preform_half_width();
    ctx.expect(
        text == "1.2345",
        "slider-thumb-press",
        format!("the Half-Width field reads {text}"),
    );
}

/// The wired Tier form and Preform tab keep typed digits when the thumb is only pressed.
fn thumb_press(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let Some(pavilion) = free_pavilion(&editor) else {
        ctx.expect(false, "slider-tier", "the template has no free pavilion tier");
        return;
    };
    editor.set_inspector_tab(0);
    editor.set_inspector_height(700.0);
    editor.set_selected_tier_index(pavilion);
    pump(500);
    let identity = usize::try_from(pavilion)
        .ok()
        .and_then(|at| editor.get_tier_form_identities().row_data(at));
    let Some(identity) = identity else {
        ctx.expect(false, "slider-tier", "the tier has no identity");
        return;
    };
    let refusal = editor.invoke_commit_tier_angle(identity, "41.237".into());
    pump(500);
    if !ctx.expect(
        refusal.is_empty(),
        "slider-fine-angle",
        format!("the angle was refused: {refusal}"),
    ) {
        return;
    }
    thumb_press_keeps_the_angle(ctx, &ui);
    rail_press_and_drag_commit_once(ctx, &ui);
    thumb_press_keeps_the_half_width(ctx, &ui);
    ctx.check_health("slider thumb pressed");
}

/// A cancelled drag puts the Angle field back and commits nothing, and later
/// moves do nothing; an ordinary drag commits. Fails when Cancel commits, keeps the dragged
/// value or leaves the drag latched.
fn slider_cancel(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let Some(pavilion) = free_pavilion(&editor) else {
        ctx.expect(
            false,
            "slider-tier",
            "the template has no free pavilion tier",
        );
        return;
    };
    editor.set_inspector_tab(0);
    editor.set_inspector_height(700.0);
    editor.set_selected_tier_index(pavilion);
    pump(500);
    let label = "Pavilion Angle";
    let (Some(low), Some(high)) = (rail(ctx.app, label, 0.15), rail(ctx.app, label, 0.85)) else {
        ctx.expect(
            false,
            "slider-shown",
            "the pavilion angle slider is not on screen",
        );
        return;
    };
    let original = reading(ctx.app, label);
    let before = signed_angles();
    let history = editor.get_can_undo();

    press_at(&ui, low.0, low.1);
    move_to(&ui, high.0, high.1);
    let dragged = reading(ctx.app, label);
    ctx.expect(
        dragged != original,
        "slider-drag-moves",
        format!("the drag left the slider at {original}"),
    );
    send(&ui, WindowEvent::PointerExited);
    pump(300);
    move_to(&ui, low.0, low.1);
    move_to(&ui, high.0, high.1);
    pump(300);
    ctx.expect(
        reading(ctx.app, label) == original
            && signed_angles() == before
            && editor.get_can_undo() == history,
        "slider-cancel-restores",
        format!(
            "after a cancel: slider {} (was {original}), design changed {}, undo {} (was \
             {history})",
            reading(ctx.app, label),
            signed_angles() != before,
            editor.get_can_undo()
        ),
    );

    // The control: the same drag with a release commits.
    press_at(&ui, low.0, low.1);
    move_to(&ui, high.0, high.1);
    release_at(&ui, high.0, high.1);
    let committed = wait_until(Duration::from_secs(10), || signed_angles() != before);
    ctx.expect(
        committed && editor.get_can_undo(),
        "slider-release-commits",
        "an ordinary drag and release changed no tier angle",
    );
    ctx.check_health("angle slider cancelled and released");
}

/// A disabled slider that still has the focus takes no key and no accessible
/// step; the same inputs work on it while it is enabled. Fails when a guard is missing.
fn disabled_slider(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(PREFORM_TAB);
    editor.set_inspector_height(700.0);
    editor.set_preform_shape_index(1);
    pump(500);
    let label = "Half-Width";
    let Some((x, y)) = rail(ctx.app, label, 0.5) else {
        ctx.expect(
            false,
            "slider-shown",
            "the Half-Width slider is not on screen",
        );
        return;
    };
    let text = || editor.get_preform_half_width().to_string();
    let step = |ctx: &Ctx<'_>, increment: bool| {
        if let Some(element) = slider(ctx.app, label) {
            if increment {
                element.invoke_accessible_increment_action();
            } else {
                element.invoke_accessible_decrement_action();
            }
        }
        pump(100);
    };
    // A click gives the slider the focus.
    press_at(&ui, x, y);
    release_at(&ui, x, y);
    let start = text();
    step(ctx, true);
    let stepped = text();
    stroke(ui.window(), Key::RightArrow);
    ctx.expect(
        stepped != start && text() != stepped,
        "slider-enabled-control",
        format!(
            "enabled: {start}, accessible step {stepped}, then a key {}",
            text()
        ),
    );

    editor.set_preform_shape_index(MEASURED_SHAPE);
    pump(300);
    let held = text();
    ctx.expect(
        slider(ctx.app, label).and_then(|e| e.accessible_enabled()) == Some(false),
        "slider-disabled",
        "the Half-Width slider is not announced as disabled",
    );
    step(ctx, true);
    step(ctx, false);
    for key in [
        Key::RightArrow,
        Key::LeftArrow,
        Key::PageUp,
        Key::Home,
        Key::End,
    ] {
        stroke(ui.window(), key);
        ctx.expect(
            text() == held,
            "slider-disabled-ignores-input",
            format!("disabled: {key:?} or a step changed {held} to {}", text()),
        );
    }
    ctx.check_health("disabled slider");
}
