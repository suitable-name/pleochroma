//! Scenarios of how a Paths run or look ends: a cancel says nothing, a refused press changes no
//! option, closing the window stops the run, and a changed light is reported without a timer.

use super::{
    super::{Scenario, existing_install},
    open_staged,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{MainWindow, PathsModel, SettingsModel, harness_support};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::time::Duration;

/// The longest wait for an answer of the app.
const ANSWER_WAIT: Duration = Duration::from_secs(120);

/// The longest a stopped worker may take to end.
const STOP_BOUND: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "cancelling_a_look_leaves_no_message",
            seed: existing_install,
            run: cancelled_look,
        },
        Scenario {
            name: "a_refused_run_leaves_the_options_alone",
            seed: existing_install,
            run: refused_keeps_options,
        },
        Scenario {
            name: "a_run_that_begins_switches_the_option_off",
            seed: existing_install,
            run: begun_switches_option,
        },
        Scenario {
            name: "a_closed_window_stops_a_paths_run",
            seed: existing_install,
            run: closed_window_stops_run,
        },
        Scenario {
            name: "refresh_pictures_is_offered_when_the_light_changes_and_withdrawn_when_it_returns",
            seed: existing_install,
            run: light_offers_pictures,
        },
    ]
}

/// The panel of `ui` with the Quick size.
fn quick(ui: &MainWindow) -> PathsModel<'_> {
    let model = ui.global::<PathsModel>();
    model.set_size(0);
    model.invoke_size_picked();
    pump(300);
    model
}

fn cancelled_look(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let model = quick(&ui);
    let mark = harness_support::message_mark();
    model.invoke_look_at_design();
    // The cancel may come too late; neither end is a problem.
    model.invoke_stop();
    if !ctx.wait_for("the cancelled look ends", ANSWER_WAIT, || {
        !model.get_looking()
    }) {
        return;
    }
    pump(300);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        model.get_status().is_empty()
            && !said
                .iter()
                .any(|message| message.text.contains("Base observation")),
        "paths-cancelled-look",
        format!("the box says {:?}; said {said:?}", model.get_status()),
    );
    ctx.check_health("Paths cancelled look");
}

fn refused_keeps_options(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let model = quick(&ui);
    model.set_keep_meet_points(true);
    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    model.invoke_explore_again_without_meet_points();
    pump(300);
    ctx.expect(
        model.get_keep_meet_points() && !model.get_running(),
        "paths-refused-option",
        format!(
            "after the refused press: keep {}, running {}",
            model.get_keep_meet_points(),
            model.get_running()
        ),
    );
    drop(held);
    ctx.check_health("Paths refused press");
}

fn begun_switches_option(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let model = quick(&ui);
    model.set_keep_meet_points(true);
    model.invoke_explore_again_without_meet_points();
    pump(300);
    ctx.expect(
        !model.get_keep_meet_points(),
        "paths-begun-option",
        "the run began with \"Keep Meet Points\" still on the screen",
    );
    model.invoke_stop();
    ctx.wait_for("the stopped run ends", ANSWER_WAIT, || !model.get_running());
    ctx.check_health("Paths run without meet points");
}

fn closed_window_stops_run(ctx: &mut Ctx<'_>) {
    // Release the scenario's own window handle before checking shutdown for leaks.
    {
        let Some(ui) = open_staged(ctx, 2) else {
            return;
        };
        // The longest size: such a run ends within the bound only because it was stopped.
        let model = ui.global::<PathsModel>();
        model.set_size(2);
        model.invoke_size_picked();
        pump(300);
        model.invoke_explore();
        pump(100);
        if !ctx.expect(
            model.get_running(),
            "paths-run-started",
            "no run is under way",
        ) {
            return;
        }
    }
    ctx.app.shutdown();
    let held: Vec<&str> = harness_support::live_holders()
        .into_iter()
        .filter(|name| name.contains("editor::explore"))
        .collect();
    ctx.expect(
        held.is_empty(),
        "paths-run-after-close",
        format!("the closed window left {held:?}"),
    );
    ctx.wait_for("the worker of the closed window ends", STOP_BOUND, || {
        !thread_runs("paths-run")
    });
}

/// Whether a thread of this process is named `name`. Read from the thread names Linux lists;
/// on a system without that list none is found.
fn thread_runs(name: &str) -> bool {
    std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
        .any(|task| {
            std::fs::read_to_string(task.path().join("comm"))
                .is_ok_and(|comm| comm.trim_end() == name)
        })
}

fn light_offers_pictures(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let model = ui.global::<PathsModel>();
    let settings = ui.global::<SettingsModel>();
    let made_under = settings.get_exposure_val();
    if !ctx.wait_for("no new pictures are offered", ANSWER_WAIT, || {
        !model.get_can_refresh_pictures()
    }) {
        return;
    }
    settings.set_exposure_val(2.5);
    settings.invoke_exposure_changed(2.5);
    if !ctx.wait_for("new pictures are offered", ANSWER_WAIT, || {
        model.get_can_refresh_pictures()
    }) {
        return;
    }
    settings.set_exposure_val(made_under);
    settings.invoke_exposure_changed(made_under);
    ctx.wait_for("the offer is taken back", ANSWER_WAIT, || {
        !model.get_can_refresh_pictures()
    });
    ctx.check_health("Paths pictures and a changed light");
}
