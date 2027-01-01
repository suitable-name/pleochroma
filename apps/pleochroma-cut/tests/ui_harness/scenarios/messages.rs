//! Messages follow the working window and lasting problems survive later information.

use std::time::Duration;

use pleochroma_cut::{ColorPatternModel, MessageModel, RoughPlanModel, harness_support};
use slint::ComponentHandle;

use super::{Scenario, existing_install};
use crate::support::{Ctx, app::pump};

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_message_shows_where_the_cutter_works",
            seed: existing_install,
            run: a_message_shows_where_the_cutter_works,
        },
        Scenario {
            name: "a_window_that_is_open_already_is_brought_forward",
            seed: existing_install,
            run: a_window_that_is_open_already_is_brought_forward,
        },
    ]
}

fn a_window_that_is_open_already_is_brought_forward(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    for _ in 0..2 {
        ui.invoke_open_user_manual();
        pump(300);
    }
    expect_raised_twice(ctx, "HelpWindow");

    harness_support::open_color_pattern_window(&ui);
    if !ctx.wait_for("the Color Pattern window opens", Duration::from_secs(10), || {
        harness_support::color_pattern_window().is_some()
    }) {
        return;
    }
    pump(300);
    harness_support::open_color_pattern_window(&ui);
    pump(300);
    expect_raised_twice(ctx, "ColorPatternWindow");

    // The second press is answered in the editor it brought forward.
    ctx.expect(
        harness_support::dismiss_message("Finish or cancel the open Color Pattern editor first."),
        "open-editor-says-so",
        "The open Color Pattern editor should say why nothing else opened.",
    );
    if let Some(window) = harness_support::color_pattern_window() {
        window.global::<ColorPatternModel>().invoke_cancel();
        pump(300);
    }
}

fn expect_raised_twice(ctx: &mut Ctx<'_>, window: &str) {
    let raised = harness_support::raised_windows();
    let last: Vec<_> = raised.iter().rev().take(2).map(String::as_str).collect();
    ctx.expect(
        last == [window, window],
        "window-raised",
        format!("The windows brought forward were {raised:?}."),
    );
}

fn a_message_shows_where_the_cutter_works(ctx: &mut Ctx<'_>) {
    let mark = harness_support::message_mark();
    if !route_through_planner(ctx) {
        return;
    }
    let relaunched = ctx.app.relaunch_observed(ctx.profile, &ctx.seed, |_| Ok(()), |ui| {
        harness_support::raise_message(ui, "info", "early");
    });
    if !ctx.expect(relaunched.is_ok(), "relaunch", format!("{relaunched:?}")) {
        return;
    }

    pump(3000);
    ctx.expect(
        ctx.app.ui().get_toast_visible() && ctx.app.ui().get_toast_message() == "early",
        "early-message-visible",
        "The message posted before the first pump should still be showing.",
    );
    let log = harness_support::messages_since(mark);
    let relevant: Vec<_> = log.iter().filter_map(|message| match message.text.as_str() {
        "x" | "y" | "z" | "early" => Some((message.window, message.kind.as_str(), message.text.as_str())),
        _ => None,
    }).collect();
    ctx.expect(
        relevant == [
            ("RoughPlannerWindow", "error", "x"),
            ("MainWindow", "error", "y"),
            ("MainWindow", "info", "z"),
            ("MainWindow", "info", "early"),
        ],
        "message-log",
        format!("Message routes were {relevant:?}."),
    );
    check_health_below_information(ctx);
}

fn route_through_planner(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    if !ctx.wait_for("the Rough Planner opens", Duration::from_secs(10), || {
        harness_support::rough_planner_window().is_some_and(|window| window.window().is_visible())
    }) {
        return false;
    }
    let Some(planner) = harness_support::rough_planner_window() else {
        return ctx.expect(false, "planner-message", "The Rough Planner closed before the message.");
    };
    if !ctx.expect(
        harness_support::work_in("RoughPlannerWindow"),
        "working-window",
        "The Rough Planner should be joined.",
    ) {
        return false;
    }

    harness_support::raise_message(&ui, "error", "x");
    ctx.expect(
        planner.global::<MessageModel>().get_text() == "x" && !ui.get_toast_visible(),
        "planner-message",
        "The planner should show the error while the main window stays clear.",
    );
    check_clear_preserves_main(ctx);
    let hidden = planner.hide();
    drop(planner);
    if !ctx.expect(hidden.is_ok(), "planner-closes", format!("{hidden:?}")) {
        return false;
    }

    harness_support::raise_message(&ui, "error", "y");
    harness_support::raise_message(&ui, "info", "z");
    pump(0);
    pump(4000);
    ctx.expect(
        ui.get_toast_visible()
            && ui.get_toast_message() == "y"
            && ctx.app.main_view().has("Error: y"),
        "main-message",
        "The main window should keep its error on screen after the information card expires.",
    );
    true
}

fn check_clear_preserves_main(ctx: &mut Ctx<'_>) {
    ctx.expect(harness_support::work_in("MainWindow"), "main-joined", "The main window should be joined.");
    harness_support::raise_message(ctx.app.ui(), "info", "Main window information");
    ctx.app.clear_notice();
    ctx.expect(
        harness_support::shown_problem().is_none()
            && ctx.app.ui().get_toast_message() == "Main window information",
        "clear-secondary-problem",
        "Clearing the planner's error should keep the main window's information card.",
    );
    ctx.expect(
        harness_support::work_in("RoughPlannerWindow"),
        "working-window",
        "The planner remains joined until it closes.",
    );
}

fn check_health_below_information(ctx: &mut Ctx<'_>) {
    harness_support::raise_message(ctx.app.ui(), "error", "y");
    harness_support::raise_message(ctx.app.ui(), "info", "z");
    let ((first, count, second), report) = ctx.with_scratch_report(|inner| {
        let first = inner.check_health("under an info");
        let count = inner.report.findings().len();
        let second = inner.check_health("under an info");
        (first, count, second)
    });
    ctx.expect(
        !first && count == 1 && matches!(report.findings(), [finding]
            if finding.check == "error-toast" && finding.detail.ends_with("error: y")),
        "problem-below-information",
        format!("Health returned {first} with {:?}.", report.findings()),
    );
    ctx.expect(
        !second && report.findings().len() == count,
        "problem-reported-once",
        format!("The second health check returned {second} with {:?}.", report.findings()),
    );
    ctx.expect(harness_support::dismiss_message("y"), "dismiss-problem", "The error should be dismissible.");
}
