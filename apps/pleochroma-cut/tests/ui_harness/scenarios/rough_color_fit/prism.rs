//! The Sides of the Prism field supplies the side count to the real marked-boundary fit.

use super::{STEP_TIMEOUT, open_seeded_plan, open_wizard, prepare_synthetic_photos, relaunch_with_samples, wait_wizard};
use crate::{
    scenarios::rough_color_fields::{choose_wizard_combo, press_wizard_control},
    support::Ctx,
};
use pleochroma_cut::{RoughColourWindow, harness_routes::control::Control, harness_support::rough_color};
use slint::Model;
use std::{f64::consts::TAU, time::Duration};

const WAIT: Duration = Duration::from_secs(10);

pub(super) fn the_prism_picker_changes_the_fitted_zone(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(wizard) = open_seeded_plan(ctx).and_then(|planner| open_wizard(ctx, &planner)) else {
        return;
    };
    if !prepare_synthetic_photos(ctx, &wizard) {
        return;
    }
    wizard.invoke_apply_calibration();
    if !wait_wizard(ctx, "Apply Calibration", STEP_TIMEOUT, |reading| reading.calibration_applied) {
        return;
    }
    wizard.invoke_go_step(5);
    if !ctx.wait_for("Fit opens with its original photos", WAIT, || wizard.get_step() == 5) {
        return;
    }
    let primitive = choose_wizard_combo(
        &wizard, "Primitive to Fit", "Prism", wizard.get_mark_kind_index(), 3,
    );
    let primitive = match primitive {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "mark-primitive", why);
            return;
        }
    };
    let prism = ctx.expect(wizard.get_mark_kind_index() == 3, "mark-primitive", "Prism was not selected");
    primitive.judge(prism);
    let Some(before) = rough_color::zone_count() else {
        ctx.expect(false, "prism-fit", "the wizard closed before fitting the prism");
        return;
    };
    let original_rows = zone_rows(&wizard);
    if !prism || !ctx.expect(
        wizard.get_prism_sides_index() == 0 && before == original_rows.len() && before > 0,
        "prism-setup",
        "the initial three-side selection and matching Rust zone rows are required",
    ) {
        return;
    }
    for (from, to, sides) in [(0, 1, 6), (1, 0, 3)] {
        if !choose_and_fit(ctx, &wizard, before, from, to, sides)
            || !undo_fitted_zone(ctx, &wizard, before, &original_rows)
        {
            return;
        }
    }
}

fn choose_and_fit(
    ctx: &mut Ctx<'_>,
    wizard: &RoughColourWindow,
    before: usize,
    from: i32,
    to: i32,
    sides: u16,
) -> bool {
    let choice = format!("{sides} Sides");
    let field = match choose_wizard_combo(wizard, "Sides of the Prism", &choice, from, to) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "prism-sides", why),
    };
    if !ctx.expect(wizard.get_prism_sides_index() == to, "prism-sides", format!("{choice} did not stay selected"))
        || !mark_prism(ctx, wizard, sides)
    {
        field.failed();
        return false;
    }
    let fit = Control::named("Fit Zone").inside_component(stringify!(ColourFitStep));
    let button = match press_wizard_control(wizard, |view| fit.find_all(view).into_iter().next()) {
        Ok(credit) => credit.drives(concat!(stringify!(RoughColourWindow), ".marks_fit")),
        Err(why) => {
            field.failed();
            return ctx.expect(false, "fit-prism", why);
        }
    };
    let fitted = wait_wizard(ctx, &format!("Fit Zone with {choice}"), STEP_TIMEOUT, |reading| {
        reading.zone_count == before + 1
    });
    let count = sides.to_string();
    let rows = wizard.get_zone_rows();
    let parameter = wizard.get_param_rows().iter().find(|row| row.name == "Sides");
    let applied = ctx.expect(
        fitted && rows.row_count() == before + 1
            && rows.row_data(before).is_some_and(|row| {
                row.selected && row.title == format!("Zone {before}: Prism")
            })
            && parameter.as_ref().is_some_and(|row| row.value == count)
            && wizard.get_mark_text() == "No marks yet.",
        "fitted-prism-sides",
        format!("the added prism should report {sides} sides and spend its marks; got {parameter:?}"),
    );
    field.judge(applied);
    button.judge(applied);
    applied
}

fn mark_prism(ctx: &mut Ctx<'_>, wizard: &RoughColourWindow, sides: u16) -> bool {
    if !wizard.get_mark_mode() {
        let control = Control::named("Marking Off").inside_component("MarkTools");
        let press = match press_wizard_control(wizard, |view| control.find_all(view).into_iter().next()) {
            Ok(credit) => credit,
            Err(why) => return ctx.expect(false, "mark-prism", why),
        };
        let turned_on = ctx.expect(wizard.get_mark_mode(), "mark-prism", "marking stayed off");
        press.judge(turned_on);
        if !turned_on {
            return false;
        }
    }
    // Three rings of authored vertices inside the centred 20 mm rough. Both camera views see
    // the same ordered points, with at least nine vertices even for the three-sided case.
    for (index, view) in [(0, 0), (1, 1)] {
        wizard.invoke_select_view(index);
        for z in [-3.0, 0.0, 3.0] {
            for vertex in 0..sides {
                let bearing = TAU * f64::from(vertex) / f64::from(sides);
                let (sin, cos) = bearing.sin_cos();
                let point = [4.0 * cos, 4.0 * sin, z];
                let Some([x, y]) = rough_color::point_on_photo(view, point) else {
                    return ctx.expect(false, "mark-prism", format!("{point:?} is outside prepared photo {view}"));
                };
                wizard.invoke_canvas_clicked(x, y);
            }
        }
    }
    let expected = format!("{} points in 2 views.", 6 * sides);
    ctx.expect(wizard.get_mark_text() == expected, "mark-prism", format!(
        "expected {expected:?}, got {:?}", wizard.get_mark_text()
    ))
}

fn zone_rows(wizard: &RoughColourWindow) -> Vec<(String, String, bool)> {
    wizard.get_zone_rows().iter().map(|row| (row.title.to_string(), row.summary.to_string(), row.selected)).collect()
}

fn undo_fitted_zone(
    ctx: &mut Ctx<'_>,
    wizard: &RoughColourWindow,
    before: usize,
    original_rows: &[(String, String, bool)],
) -> bool {
    let undo = Control::named("Undo Zone Edit").inside_component("ZoneEditor");
    let credit = match press_wizard_control(wizard, |view| undo.find_all(view).into_iter().next()) {
        Ok(credit) => credit.drives(concat!(stringify!(RoughColourWindow), ".undo_zone_edit")),
        Err(why) => return ctx.expect(false, "undo-prism", why),
    };
    let restored = ctx.wait_for("Undo restores the original zone rows", WAIT, || {
        rough_color::zone_count() == Some(before) && zone_rows(wizard) == original_rows
    });
    credit.judge(restored);
    restored
}
