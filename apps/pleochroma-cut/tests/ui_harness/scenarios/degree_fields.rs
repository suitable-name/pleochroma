//! Scenarios: a degree typed in the Lighting tab is written once, whichever way its box goes.
//!
//! `degree_field_edit_survives_leaving_the_tab_and_commits_once` drives the degree boxes of the
//! Lighting tab and counts the writes that reach Rust (`harness_support::degree_writes`):
//! - focusing a box and leaving it without typing writes nothing and keeps the exact value;
//! - Enter followed by leaving writes exactly once;
//! - a typed value wraps (azimuth) or clamps (elevation) the way the control limits it;
//! - an edit typed and left unapplied when the tab is left is applied exactly once, for the
//!   light azimuth and for the Stone Pose tilt.
//!
//! `a_reset_ends_a_typed_angle` and `a_typed_angle_that_is_no_number_is_marked` cover the other
//! ways a box can go, and a text that cannot be read.

use super::{
    Scenario,
    color_intent::stone_tab,
    existing_install,
};
use crate::support::{Ctx, HarnessApp, app::pump, driving::stroke};
use pleochroma_cut::{
    ParametersModel, PreferencesModel, SettingsModel, ViewportModel,
    harness_support::{self, degree_writes},
};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

/// The accessible name of the light azimuth box.
const AZIMUTH: &str = "Light Azimuth in Degrees";
/// The accessible name of the light elevation box.
const ELEVATION: &str = "Light Elevation in Degrees";
/// The accessible name of the Stone Pose tilt box.
const TILT: &str = "Tilt in Degrees";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "degree_field_edit_survives_leaving_the_tab_and_commits_once",
            seed: existing_install,
            run: edit_survives_leaving_the_tab,
        },
        Scenario {
            name: "a_reset_ends_a_typed_angle",
            seed: existing_install,
            run: a_reset_ends_a_typed_angle,
        },
        Scenario {
            name: "a_typed_angle_that_is_no_number_is_marked",
            seed: existing_install,
            run: a_typed_angle_that_is_no_number_is_marked,
        },
    ]
}

/// Opens the Lighting tab with the advanced rows.
fn lighting_tab(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::MainWindow> {
    let ui = stone_tab(ctx)?;
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    Some(ui)
}

/// Focuses `label` and types `text` without Enter; a missing box is a finding.
fn leave_typed(ctx: &mut Ctx<'_>, label: &str, text: &str) {
    let done = focus(ctx.app, label) && type_degrees(ctx.app, label, text);
    ctx.expect(done, "box-typed", format!("the {label} box is not showing"));
}

/// A reset drops what is typed in the boxes it sets, and a box that goes writes it once.
fn a_reset_ends_a_typed_angle(ctx: &mut Ctx<'_>) {
    let Some(ui) = lighting_tab(ctx) else {
        return;
    };
    let panel = ui.global::<ParametersModel>();
    let settings = ui.global::<SettingsModel>();

    // The panel folds: the azimuth is written, and stays written over by a later value.
    degree_writes::reset();
    leave_typed(ctx, AZIMUTH, "90");
    panel.set_open(false);
    pump(300);
    let folded = settings.get_light_yaw_deg();
    settings.set_light_yaw_deg(200.0);
    panel.set_open(true);
    pump(300);
    panel.invoke_show_panel(1);
    pump(300);
    ctx.expect(
        degree_writes::count() == 1
            && (folded - 90.0).abs() < 0.01
            && (settings.get_light_yaw_deg() - 200.0).abs() < 0.01,
        "fold-writes-once",
        format!(
            "{} writes, {folded} on folding, then {}",
            degree_writes::count(),
            settings.get_light_yaw_deg()
        ),
    );
    panel.invoke_show_panel(2);
    pump(300);

    // Simple hides the pose rows: the tilt is written once.
    degree_writes::reset();
    leave_typed(ctx, TILT, "77");
    ui.global::<PreferencesModel>().set_simple_mode(true);
    pump(300);
    ctx.expect(
        degree_writes::pose_count() == 1,
        "simple-writes-once",
        format!("{} pose writes", degree_writes::pose_count()),
    );
    ui.global::<PreferencesModel>().set_simple_mode(false);
    pump(300);

    // A loaded map takes the light boxes away: the azimuth is written once.
    degree_writes::reset();
    leave_typed(ctx, AZIMUTH, "30");
    settings.set_env_map_loaded(true);
    pump(300);
    ctx.expect(
        degree_writes::count() == 1 && (settings.get_light_yaw_deg() - 30.0).abs() < 0.01,
        "map-writes-once",
        format!("{} writes", degree_writes::count()),
    );
    settings.set_env_map_loaded(false);
    pump(300);

    resets_drop_the_typed_angle(ctx, &ui);
}

/// Reset This Tab, Reset Camera and the pose's Reset drop what is typed.
fn resets_drop_the_typed_angle(ctx: &mut Ctx<'_>, ui: &pleochroma_cut::MainWindow) {
    let settings = ui.global::<SettingsModel>();
    let viewport = ui.global::<ViewportModel>();

    // Reset This Tab and Reset Camera drop the typed azimuth, also once the box is left.
    for (check, camera) in [("tab-reset", false), ("camera-reset", true)] {
        viewport.invoke_reset_lighting_tab();
        pump(300);
        let default = settings.get_light_yaw_deg();
        degree_writes::reset();
        leave_typed(ctx, AZIMUTH, "90");
        if camera {
            viewport.invoke_reset_camera();
        } else {
            viewport.invoke_reset_lighting_tab();
        }
        pump(300);
        focus(ctx.app, ELEVATION);
        ctx.expect(
            degree_writes::count() == 0
                && (settings.get_light_yaw_deg() - default).abs() < 0.01,
            check,
            format!(
                "{} writes, azimuth {}",
                degree_writes::count(),
                settings.get_light_yaw_deg()
            ),
        );
    }

    // The pose's Reset drops the typed tilt.
    leave_typed(ctx, TILT, "50");
    settings.invoke_stone_pose_reset();
    pump(300);
    focus(ctx.app, ELEVATION);
    ctx.expect(
        settings.get_stone_tilt_deg().abs() < 0.01,
        "pose-reset",
        format!("tilt {}", settings.get_stone_tilt_deg()),
    );
}

/// A text that is no number stays in its box, and an action that reads the light stops.
fn a_typed_angle_that_is_no_number_is_marked(ctx: &mut Ctx<'_>) {
    let Some(ui) = lighting_tab(ctx) else {
        return;
    };
    let settings = ui.global::<SettingsModel>();
    let pose = (settings.get_stone_tilt_deg(), settings.get_stone_turn_deg());

    let mark = harness_support::message_mark();
    leave_typed(ctx, ELEVATION, "abc");
    settings.invoke_stone_face_camera();
    pump(300);

    let said = ui.get_toast_message();
    ctx.expect(
        said == "Elevation 'abc' is not a number.",
        "refusal-shown",
        format!("the message reads {said:?}"),
    );
    ctx.expect(
        (settings.get_stone_tilt_deg() - pose.0).abs() < 0.01
            && (settings.get_stone_turn_deg() - pose.1).abs() < 0.01,
        "nothing-moved",
        "the stone was posed although a box holds no number",
    );
    let kept = text_box(ctx.app, ELEVATION).and_then(|field| field.accessible_value());
    ctx.expect(
        kept.as_deref() == Some("abc"),
        "text-kept",
        format!("the box reads {kept:?}"),
    );
    ctx.expect_message(mark, "error", "Elevation 'abc' is not a number.");
}

/// The text box labelled `label`, if it is showing.
fn text_box(app: &HarnessApp, label: &str) -> Option<uiprobe::ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
}

/// Gives the box labelled `label` the focus; `false` when it is not showing.
fn focus(app: &HarnessApp, label: &str) -> bool {
    text_box(app, label).is_some_and(|field| {
        field.invoke_accessible_default_action();
        pump(150);
        true
    })
}

/// Types `text` into the box labelled `label`, without Enter; `false` when it is not showing.
fn type_degrees(app: &HarnessApp, label: &str, text: &str) -> bool {
    text_box(app, label).is_some_and(|field| {
        field.set_accessible_value(text);
        pump(200);
        true
    })
}

/// Focuses `label`, types `text` and presses Enter.
fn enter_degrees(ctx: &mut Ctx<'_>, ui: &pleochroma_cut::MainWindow, label: &str, text: &str) {
    let done = focus(ctx.app, label) && type_degrees(ctx.app, label, text);
    ctx.expect(done, "box-typed", format!("the {label} box is not showing"));
    stroke(ui.window(), "\n");
}

/// The degree boxes commit once, wrap or clamp, and survive leaving the tab.
fn edit_survives_leaving_the_tab(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let panel = ui.global::<ParametersModel>();
    let settings = ui.global::<SettingsModel>();
    // The Lighting tab (panel tab 2).
    panel.invoke_show_panel(2);
    pump(300);

    // 1. Focus and leave without typing: nothing is written and the exact value is kept.
    settings.set_light_yaw_deg(12.345);
    pump(100);
    degree_writes::reset();
    let moved = focus(ctx.app, AZIMUTH) && focus(ctx.app, ELEVATION);
    ctx.expect(
        moved,
        "boxes-showing",
        "the azimuth and elevation boxes are not showing",
    );
    ctx.expect(
        degree_writes::count() == 0
            && settings.get_light_yaw_deg().to_bits() == 12.345_f32.to_bits(),
        "untouched-focus",
        format!(
            "focus and leave wrote {} times, azimuth {}",
            degree_writes::count(),
            settings.get_light_yaw_deg()
        ),
    );

    // 2. Enter, then leaving the box: exactly one write.
    enter_degrees(ctx, &ui, AZIMUTH, "123");
    focus(ctx.app, ELEVATION);
    ctx.expect(
        degree_writes::count() == 1 && (settings.get_light_yaw_deg() - 123.0).abs() < 0.01,
        "enter-then-blur-once",
        format!(
            "Enter then blur wrote {} times, azimuth {}",
            degree_writes::count(),
            settings.get_light_yaw_deg()
        ),
    );

    // 3. A typed azimuth wraps; a typed elevation clamps to the control's range.
    enter_degrees(ctx, &ui, AZIMUTH, "-10");
    ctx.expect(
        (settings.get_light_yaw_deg() - 350.0).abs() < 0.01,
        "azimuth-wraps",
        format!("-10 became {}", settings.get_light_yaw_deg()),
    );
    enter_degrees(ctx, &ui, ELEVATION, "999");
    ctx.expect(
        (settings.get_light_pitch_deg() - settings.get_light_elevation_max_deg()).abs() < 0.01,
        "elevation-clamps",
        format!("999 became {}", settings.get_light_pitch_deg()),
    );

    // 4. Typed and left unapplied when the tab is left: handed over exactly once.
    focus(ctx.app, AZIMUTH);
    degree_writes::reset();
    ctx.expect(
        type_degrees(ctx.app, AZIMUTH, "45"),
        "azimuth-typed",
        "the azimuth box is gone",
    );
    panel.invoke_show_panel(1);
    pump(300);
    ctx.expect(
        degree_writes::count() == 1 && (settings.get_light_yaw_deg() - 45.0).abs() < 0.01,
        "azimuth-handed-over-once",
        format!(
            "the unapplied azimuth was written {} times, azimuth {}",
            degree_writes::count(),
            settings.get_light_yaw_deg()
        ),
    );
    // A later change of the value stays when the tabs are switched again.
    settings.set_light_yaw_deg(50.0);
    pump(100);
    panel.invoke_show_panel(2);
    pump(300);
    panel.invoke_show_panel(1);
    pump(300);
    ctx.expect(
        degree_writes::count() == 1 && (settings.get_light_yaw_deg() - 50.0).abs() < 0.01,
        "azimuth-not-written-again",
        format!(
            "a spent edit wrote again: {} writes, azimuth {}",
            degree_writes::count(),
            settings.get_light_yaw_deg()
        ),
    );

    // 5. The Stone Pose tilt box carries the same hand-over, counted once.
    tilt_edit_is_handed_over_once(ctx, &ui);
}

/// The Stone Pose tilt typed and left unapplied when the tab is left is handed over once.
fn tilt_edit_is_handed_over_once(ctx: &mut Ctx<'_>, ui: &pleochroma_cut::MainWindow) {
    let panel = ui.global::<ParametersModel>();
    let settings = ui.global::<SettingsModel>();
    panel.invoke_show_panel(2);
    pump(300);
    degree_writes::reset();
    focus(ctx.app, TILT);
    ctx.expect(
        type_degrees(ctx.app, TILT, "77"),
        "tilt-typed",
        "the Tilt box is not showing",
    );
    panel.invoke_show_panel(1);
    pump(300);
    ctx.expect(
        degree_writes::pose_count() == 1 && (settings.get_stone_tilt_deg() - 77.0).abs() < 0.01,
        "tilt-handed-over-once",
        format!(
            "the unapplied tilt was written {} times, tilt {}",
            degree_writes::pose_count(),
            settings.get_stone_tilt_deg()
        ),
    );
}
