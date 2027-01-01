//! Scenarios: the Rough Color wizard when the planner or the rig list changes under it.

use super::{
    Scenario, existing_install,
    rough_color_fit::{
        open_seeded_plan, open_wizard, prepare_synthetic_photos, relaunch_with_samples,
    },
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{RoughPlanModel, Zoning, harness_support, harness_support::rough_color};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The Masks step of the wizard's step strip.
const MASKS_STEP: i32 = 3;

/// How long a load of the stored color may take.
const LOAD_TIMEOUT: Duration = Duration::from_mins(5);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "rough_color_accept_after_the_rough_changed",
            seed: existing_install,
            run: accept_after_the_rough_changed_is_refused_and_says_why,
        },
        Scenario {
            name: "rough_color_rig_pick_keeps_brush_marks",
            seed: existing_install,
            run: a_rig_change_asks_before_it_drops_brush_marks,
        },
        Scenario {
            name: "rough_color_saved_rig_reaches_the_wizard",
            seed: existing_install,
            run: a_rig_saved_in_the_rig_window_reaches_the_open_wizard,
        },
        Scenario {
            name: "rough_color_cancelled_restore_is_offered_again",
            seed: existing_install,
            run: a_cancelled_restore_can_be_taken_up_again,
        },
        Scenario {
            name: "rough_color_cancelled_edge_band_keeps_the_old_number",
            seed: existing_install,
            run: a_cancelled_edge_band_shows_the_old_number,
        },
        Scenario {
            name: "rough_color_plan_save_reads_no_color_on_the_window_thread",
            seed: existing_install,
            run: saving_the_plan_reads_no_color_on_the_window_thread,
        },
    ]
}

/// Cancel while the masks are computed again leaves the band the masks have in the field.
fn a_cancelled_edge_band_shows_the_old_number(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let Some(wizard) = open_wizard(ctx, &planner) else {
        return;
    };
    if !prepare_synthetic_photos(ctx, &wizard) {
        return;
    }
    wizard.set_edge_band_text("8".into());
    wizard.invoke_typed_committed();
    // No event runs in between, so the masks have not been delivered yet.
    wizard.invoke_cancel_job();
    let idle = || rough_color::read().is_some_and(|r| !r.busy);
    if !ctx.wait_for("edge-band-cancelled", LOAD_TIMEOUT, idle) {
        return;
    }
    let shown = wizard.get_edge_band_text();
    ctx.expect(
        shown.as_str() == "3",
        "edge-band-kept",
        format!("the field shows {shown:?} after Cancel"),
    );
}

/// A save of the plan while the wizard holds its color reads no library on the window thread.
fn saving_the_plan_reads_no_color_on_the_window_thread(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    if open_wizard(ctx, &planner).is_none() {
        return;
    }
    let model = planner.global::<RoughPlanModel>();
    model.invoke_begin_save(false);
    pump(200);
    let saves = harness_support::plan_saves(0).len();
    let _ = harness_support::take_window_thread_work();
    model.invoke_confirm_save();
    let plan_written = ctx.wait_for("plan-saved", LOAD_TIMEOUT, || {
        // The suggested name may be taken: answer Replace.
        if model.get_confirm_overwrite_open() {
            model.invoke_confirm_overwrite(true);
        }
        harness_support::plan_saves(saves).len() == 1
            && rough_color::read().is_some_and(|r| !r.busy)
    });
    if !plan_written {
        return;
    }
    pump(200);
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        !work.contains(&"a library read"),
        "save-reads-nothing",
        format!("the window thread did {work:?}"),
    );
}

/// A rig saved through the Locate and rig windows appears in the open wizard.
fn a_rig_saved_in_the_rig_window_reaches_the_open_wizard(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let Some(wizard) = open_wizard(ctx, &planner) else {
        return;
    };
    wizard.invoke_open_locate();
    pump(200);
    let Some(locate) = harness_support::locate_window() else {
        ctx.expect(false, "locate-opens", "the Locate window did not open");
        return;
    };
    locate.invoke_edit_rigs();
    pump(200);
    let Some(rig) = harness_support::rig_window() else {
        ctx.expect(false, "rig-window-opens", "the rig window did not open");
        return;
    };
    rig.invoke_new_rig();
    rig.set_name_text("Bench".into());
    rig.invoke_save_rig();
    pump(200);
    let names: Vec<String> = wizard
        .get_rig_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    ctx.expect(
        names.iter().any(|name| name == "Bench"),
        "saved-rig-listed",
        format!("the wizard lists {names:?}"),
    );
    let text = wizard.get_align_text();
    ctx.expect(
        text.starts_with("The mesh is not aligned to the rig yet."),
        "saved-rig-unaligned",
        format!("the line under the rig says {text:?}"),
    );
}

/// Cancel during the load of the stored color leaves "Reload Stored Color", which brings it.
fn a_cancelled_restore_can_be_taken_up_again(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    pump(200);
    planner.global::<Zoning>().invoke_open_rough_colour();
    // No event runs in between, so the load has not delivered yet.
    let Some(wizard) = harness_support::rough_color_window() else {
        ctx.expect(false, "color-opens", "the Rough Color wizard did not open");
        return;
    };
    wizard.invoke_cancel_job();
    let idle = || rough_color::read().is_some_and(|r| !r.busy);
    if !ctx.wait_for("restore-cancelled", LOAD_TIMEOUT, idle) {
        return;
    }
    ctx.expect(
        wizard.get_reload_offered(),
        "reload-offered",
        "a cancelled restore offers no reload",
    );
    wizard.invoke_reload_stored();
    if !ctx.wait_for("stored-color-reloaded", LOAD_TIMEOUT, idle) {
        return;
    }
    let reading = rough_color::read();
    ctx.expect(
        reading.as_ref().is_some_and(rough_color::Reading::fit_accepted),
        "stored-color-restored",
        format!(
            "the reload left the error line {:?}",
            reading.map_or_default(|r| r.error)
        ),
    );
}

/// Accept over a new, empty rough is refused with its reason, and the app runs on.
fn accept_after_the_rough_changed_is_refused_and_says_why(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let Some(wizard) = open_wizard(ctx, &planner) else {
        return;
    };
    planner.global::<RoughPlanModel>().invoke_new_model();
    pump(200);
    wizard.invoke_accept_result();
    pump(200);
    ctx.check_health("Rough Color accept after the rough changed");
    let reading = rough_color::read();
    ctx.expect(
        reading.as_ref().is_some_and(|r| {
            r.error == "The Rough Planner no longer holds this rough. Open the wizard again."
                && !r.fit_shown()
        }),
        "accept-refused",
        format!(
            "the refusal is not shown, the error line says {:?}",
            reading.map_or_default(|r| r.error)
        ),
    );
}

/// The pick of the rig in use keeps the prepared photos with their brush marks.
fn a_rig_change_asks_before_it_drops_brush_marks(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let Some(wizard) = open_wizard(ctx, &planner) else {
        return;
    };
    if !prepare_synthetic_photos(ctx, &wizard) {
        return;
    }
    wizard.invoke_go_step(MASKS_STEP);
    wizard.set_brush_mode(1);
    wizard.invoke_canvas_clicked(0.5, 0.5);
    wizard.invoke_rig_selected(0);
    pump(100);
    let views = rough_color::read().map(|r| r.original_views);
    ctx.expect(
        views == Some(2),
        "rig-pick-keeps-photos",
        format!("the pick of the rig in use left {views:?} prepared views"),
    );
    ctx.expect(
        !wizard.get_question_open(),
        "rig-pick-asks-nothing",
        "the pick of the rig in use opened a question",
    );
}
