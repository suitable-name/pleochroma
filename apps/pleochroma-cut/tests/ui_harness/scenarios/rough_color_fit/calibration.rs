//! Exercises the camera and backlight controls on a prepared Rough Color session.

use super::{STEP_TIMEOUT, open_seeded_plan, open_wizard, prepare_synthetic_photos, relaunch_with_samples, wait_wizard};
use crate::{
    scenarios::rough_color_fields::{choose_wizard_combo, press_wizard_control},
    support::Ctx,
};
use pleochroma_cut::{RoughColourWindow, harness_routes::control::Control, harness_support};
use slint::Model;
use std::{fs, path::Path, time::Duration};

const WAIT: Duration = Duration::from_secs(10);

pub(super) fn measured_calibration_and_led(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(wizard) = open_seeded_plan(ctx).and_then(|planner| open_wizard(ctx, &planner)) else {
        return;
    };
    if !prepare_synthetic_photos(ctx, &wizard) {
        return;
    }
    wizard.invoke_go_step(2);
    if !ctx.wait_for("the prepared wizard opens Calibration", WAIT, || wizard.get_step() == 2) {
        return;
    }
    let camera = ctx.scratch_file("rough-color-camera.csv");
    let light = ctx.scratch_file("rough-color-backlight.csv");
    let fixtures = fs::write(&camera,
        "nm,r,g,b\n380,0.01,0.02,0.3\n450,0.05,0.15,0.9\n530,0.15,0.95,0.07\n610,0.9,0.09,0.02\n780,0.02,0.01,0.01\n")
        .and_then(|()| fs::write(&light, "nm,power\n380,0.2\n480,0.9\n580,0.8\n680,0.5\n780,0.1\n"));
    if !ctx.expect(fixtures.is_ok(), "calibration-fixtures", format!("{fixtures:?}")) {
        return;
    }
    if !camera_and_led(ctx, &wizard, &camera) {
        return;
    }
    let camera_path = camera.display().to_string();
    let light_path = light.display().to_string();
    if select_choice(ctx, &wizard, "Backlight Source", "Measured Spectrum (CSV)", wizard.get_backlight_index(), 2, || {
        wizard.get_backlight_index() == 2 && wizard.get_camera_file_path() == camera_path
            && wizard.get_calibration_rows().row_count() == 0
    }) && pick_calibration_file(ctx, &wizard, &light, "A table of wavelength",
        concat!(stringify!(RoughColourWindow), ".pick_backlight_file"), || {
            wizard.get_backlight_file_path() == light_path && wizard.get_camera_file_path() == camera_path
        })
    {
        apply_and_check(ctx, &wizard, &[
            format!("Camera: measured curves from {camera_path}."),
            format!("Backlight: measured spectrum {light_path}."),
        ]);
    }
    ctx.check_health("measured camera and backlight calibration");
}

fn camera_and_led(ctx: &mut Ctx<'_>, wizard: &RoughColourWindow, camera: &Path) -> bool {
    let path = camera.display().to_string();
    if !select_choice(ctx, wizard, "Camera Calibration", "Measured Curves (CSV)", wizard.get_camera_index(), 1, || {
        wizard.get_camera_index() == 1 && wizard.get_camera_file_path().is_empty()
    }) || !pick_calibration_file(ctx, wizard, camera, "A curves file",
        concat!(stringify!(RoughColourWindow), ".pick_camera_file"), || wizard.get_camera_file_path() == path)
    {
        return false;
    }
    let before = wizard.get_led_index();
    let other = i32::from(before == 0);
    let Some(led) = wizard.get_led_names().row_data(usize::from(before == 0)) else {
        return ctx.expect(false, "calibration-led", "the LED list does not offer a second kind");
    };
    select_choice(ctx, wizard, "LED Kind", &led, before, other, || wizard.get_led_index() == other)
        && apply_and_check(ctx, wizard, &[
            format!("Camera: measured curves from {path}."),
            format!("Backlight: {led}."),
        ])
}

fn select_choice(
    ctx: &mut Ctx<'_>,
    wizard: &RoughColourWindow,
    label: &str,
    name: &str,
    from: i32,
    to: i32,
    seen: impl FnMut() -> bool,
) -> bool {
    match choose_wizard_combo(wizard, label, name, from, to) {
        Ok(credit) => {
            let changed = ctx.wait_for(label, WAIT, seen);
            credit.judge(changed);
            changed
        }
        Err(why) => ctx.expect(false, "calibration-choice", why),
    }
}

fn pick_calibration_file(
    ctx: &mut Ctx<'_>,
    wizard: &RoughColourWindow,
    path: &Path,
    hint: &str,
    callback: &str,
    mut landed: impl FnMut() -> bool,
) -> bool {
    if !ctx.expect(harness_support::pending_picker_answers() == 0, "calibration-picker", "an older picker answer remains") {
        return false;
    }
    harness_support::queue_picker_path(path.to_path_buf());
    let control = Control::named("Choose File...").inside_component(stringify!(ColourCalibrationStep));
    let button = press_wizard_control(wizard, |view| {
        control.find_all(view).into_iter().find(|element| {
            element.accessible_description().is_some_and(|text| text.starts_with(hint))
        })
    });
    let credit = match button {
        Ok(credit) => credit.drives(callback),
        Err(why) => {
            harness_support::clear_picker_answers();
            return ctx.expect(false, "calibration-picker", format!("{hint}: {why}"));
        }
    };
    let picked = ctx.wait_for("the exact calibration file lands", WAIT, || {
        harness_support::pending_picker_answers() == 0 && landed()
    });
    credit.judge(picked);
    picked
}

fn apply_and_check(ctx: &mut Ctx<'_>, wizard: &RoughColourWindow, expected: &[String]) -> bool {
    let apply = Control::named("Apply Calibration").inside_component(stringify!(ColourCalibrationStep));
    let credit = match press_wizard_control(wizard, |view| apply.find_all(view).into_iter().next()) {
        Ok(credit) => credit.drives(concat!(stringify!(RoughColourWindow), ".apply_calibration")),
        Err(why) => return ctx.expect(false, "calibration-apply", why),
    };
    let applied = wait_wizard(ctx, "Apply Calibration", STEP_TIMEOUT, |reading| reading.calibration_applied);
    let report: Vec<_> = wizard.get_calibration_rows().iter().map(|row| row.text).collect();
    let matches = ctx.expect(
        applied && expected.iter().all(|line| report.iter().any(|row| row.as_str() == line)),
        "calibration-applied",
        format!("the applied calibration reports {report:?}, expected {expected:?}"),
    );
    credit.judge(matches);
    matches
}
