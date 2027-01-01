//! The refused start of the thread that measures the Rough Planner's model.

use super::{CAUSE, Row, STEP_BOUND, run_row};
use crate::{
    scenarios::{Scenario, existing_install},
    support::Ctx,
};
use pleochroma_cut::{RoughPlanModel, harness_support};
use slint::{ComponentHandle, Model};

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_refused_measurement_is_shown_and_the_next_size_entry_measures",
        seed: existing_install,
        run: a_refused_measurement_is_shown_and_the_next_size_entry_measures,
    }]
}

fn a_refused_measurement_is_shown_and_the_next_size_entry_measures(ctx: &mut Ctx<'_>) {
    // A fresh start of the app: its planner has not started the measuring thread yet.
    if !ctx.relaunch_seeded("a fresh start for the rough measurement", |_| Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    if !ctx.wait_for("the Rough Planner opens", STEP_BOUND, || {
        harness_support::rough_planner_window()
            .is_some_and(|w| w.global::<RoughPlanModel>().get_materials().row_count() > 0)
    }) {
        return;
    }
    let Some(window) = harness_support::rough_planner_window() else {
        ctx.expect(false, "planner-window", "the Rough Planner disappeared");
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let done = || model.get_step_done().row_data(0) == Some(true);
    run_row(
        ctx,
        &Row {
            thread: "rough-shape",
            start: &|| {
                model.set_rough_x("40".into());
                model.set_rough_y("30".into());
                model.set_rough_z("25".into());
                model.invoke_base_field_committed();
            },
            told: &|| {
                let error = model.get_model_error();
                error.starts_with("The rough could not be measured: ") && error.contains(CAUSE)
            },
            free: &|| !done(),
            again: &|| {
                model.get_model_error().is_empty() && !model.get_model_text().is_empty() && done()
            },
        },
    );
    ctx.check_health("a refused rough measurement");
}
