//! A refused start of a job on the stored rough color: the wizard's and the planner's.

use super::super::{CAUSE, refused};
use crate::{
    scenarios::rough_color_fit::{open_seeded_plan, relaunch_with_samples},
    support::{Ctx, app::pump},
};
use pleochroma_cut::{
    MessageModel, RoughPlanModel, Zoning, harness_support, harness_support::rough_color,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a load of the stored color may take.
const LOAD_TIMEOUT: Duration = Duration::from_mins(5);

/// The planner's read of a saved plan's color is refused: the planner says why, and opening the
/// plan again brings the color.
pub(super) fn a_refused_rough_color_read_is_told_in_the_planner(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(planner) = super::planner_window(ctx, &ui) else {
        return;
    };
    let model = planner.global::<RoughPlanModel>();
    model.set_results_tab(1);
    let listed = ctx.wait_for("saved-plan-listed", LOAD_TIMEOUT, || {
        model.get_saved_plans().row_count() > 0
    });
    if !listed {
        return;
    }
    let Some(row) = model.get_saved_plans().row_data(0) else {
        ctx.expect(false, "seeded-plan-row", "the seeded plan is not listed");
        return;
    };
    let zoning = planner.global::<Zoning>();
    let fault = harness_support::refuse_next_thread("rough-color-inputs");
    model.invoke_open_saved(row.id);
    let told = ctx.wait_for("color-read-refused", LOAD_TIMEOUT, || {
        zoning
            .get_colour_problem()
            .starts_with("The plan's rough color could not be read")
    });
    if !told {
        return;
    }
    ctx.expect(
        fault.reached(),
        "color-read-fault",
        "the refusal was not reached",
    );
    ctx.expect(
        !zoning.get_colour_available(),
        "color-not-offered",
        "a color that was never read is offered",
    );
    model.invoke_open_saved(row.id);
    ctx.wait_for("color-after-refused-read", LOAD_TIMEOUT, || {
        zoning.get_colour_problem().is_empty() && zoning.get_colour_available()
    });
}

/// The orientation job's thread is refused: the planner says why, and the next press works.
pub(super) fn a_refused_stone_orientation_is_told_in_the_planner(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    pump(200);
    let ui = ctx.app.ui().clone_strong();
    let zoning = planner.global::<Zoning>();
    let said = planner.global::<MessageModel>();
    let told = refused(
        ctx,
        "rough-color-pose",
        || zoning.invoke_pose_option_changed(1),
        || {
            let message = said.get_text();
            message.starts_with("Could not work out the stone orientation")
                && message.contains(CAUSE)
                && said.get_kind() == "error"
        },
    );
    if !told {
        return;
    }
    ctx.expect(
        !ui.get_toast_visible(),
        "refusal-in-the-planner-only",
        format!("the main window says {}", ui.get_toast_message()),
    );
    zoning.invoke_pose_option_changed(1);
    ctx.wait_for("orientation-after-refusal", LOAD_TIMEOUT, || {
        zoning.get_pose_option() == 1
    });
}

/// The wizard opens while its thread is refused: the refusal is told, and "Reload Stored Color"
/// brings the color afterwards.
pub(super) fn the_rough_color_restore_survives_a_refused_thread(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    pump(200);
    if !refused(
        ctx,
        "rough-color-job",
        || planner.global::<Zoning>().invoke_open_rough_colour(),
        || {
            rough_color::read().is_some_and(|r| {
                !r.busy && r.error.contains("the worker thread could not be created")
            })
        },
    ) {
        return;
    }
    let Some(wizard) = harness_support::rough_color_window() else {
        ctx.expect(false, "color-opens", "the Rough Color wizard did not open");
        return;
    };
    ctx.expect(
        wizard.get_reload_offered(),
        "reload-offered",
        "a refused restore offers no reload",
    );
    wizard.invoke_reload_stored();
    ctx.wait_for("stored-color-after-refusal", LOAD_TIMEOUT, || {
        rough_color::read().is_some_and(|r| !r.busy && r.fit_accepted())
    });
}
