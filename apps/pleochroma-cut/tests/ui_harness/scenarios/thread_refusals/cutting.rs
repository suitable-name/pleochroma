//! The rows of Cutting Mode's threads. A refused drawing thread leaves the page up, names the
//! cause and draws the next step. A refused preparation is tried again by itself. A refused
//! library thread names what was not done, and the next try does it.

use super::{
    super::{Scenario, editor::solved_template, existing_install},
    CAUSE, STEP_BOUND, read_messages, toast_says,
};
use crate::support::Ctx;
use pleochroma_cut::{CuttingModeModel, harness_support};
use slint::ComponentHandle;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_refused_picture_thread_leaves_the_page_and_draws_the_next_step",
            seed: existing_install,
            run: a_refused_picture_thread_leaves_the_page_and_draws_the_next_step,
        },
        Scenario {
            name: "a_refused_steps_thread_is_tried_again_by_itself",
            seed: existing_install,
            run: a_refused_steps_thread_is_tried_again_by_itself,
        },
        Scenario {
            name: "a_refused_progress_thread_names_what_was_not_done",
            seed: existing_install,
            run: a_refused_progress_thread_names_what_was_not_done,
        },
    ]
}

fn a_refused_steps_thread_is_tried_again_by_itself(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    let fault = harness_support::refuse_next_thread("cutting-mode-steps");
    model.invoke_open_cutting_mode();
    let told = ctx.wait_for("the refused preparation is told", STEP_BOUND, || {
        model.get_error().contains(CAUSE)
    });
    if !ctx.expect(
        told && fault.reached(),
        "refused-steps-told",
        format!("error {:?}", model.get_error()),
    ) {
        return;
    }
    ctx.wait_for("the steps come by themselves", STEP_BOUND, || {
        model.get_error().is_empty() && !model.get_busy() && model.get_step_count() > 0
    });
    model.invoke_close();
    ctx.check_health("refused preparation thread");
}

/// Ends the library worker, refuses the start of the next one, runs `start` and waits until
/// `said`.
fn refused_worker(
    ctx: &mut Ctx<'_>,
    what: &str,
    start: impl FnOnce(),
    said: impl Fn() -> bool,
) -> bool {
    harness_support::end_cutting_worker();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("cutting-mode-progress");
    start();
    let seen = ctx.wait_for(what, STEP_BOUND, said);
    let reached = fault.reached();
    let told = ctx.expect(
        seen && reached,
        "refused-progress-told",
        format!("{what}: refusal taken: {reached}"),
    );
    read_messages(ctx, mark, |text| text.contains(CAUSE));
    told
}

fn a_refused_progress_thread_names_what_was_not_done(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    let unread = "Your cutting progress could not be read";
    if !refused_worker(
        ctx,
        "the refused read is told",
        || model.invoke_open_cutting_mode(),
        || model.get_error().contains(unread) && model.get_error().contains(CAUSE),
    ) || !ctx.wait_for("the page comes by itself", STEP_BOUND, || {
        model.get_error().is_empty() && !model.get_busy() && model.get_step_count() > 0
    }) {
        return;
    }
    if !refused_worker(
        ctx,
        "the refused mark is told",
        || model.invoke_toggle_done(),
        || toast_says(&ui, "Your mark could not be saved"),
    ) {
        return;
    }
    ctx.expect(
        model.get_done_count() == 0 && !model.get_busy(),
        "refused-mark-kept-page",
        "a mark that was never written shows on the page",
    );
    model.invoke_toggle_done();
    if !ctx.wait_for("the next mark is stored", STEP_BOUND, || {
        model.get_done_count() == 1
    }) {
        return;
    }
    if !refused_worker(
        ctx,
        "the refused reset is told",
        || model.invoke_reset_confirmed(),
        || toast_says(&ui, "Your cutting progress could not be reset"),
    ) {
        return;
    }
    model.invoke_reset_confirmed();
    ctx.wait_for("the next reset clears the marks", STEP_BOUND, || {
        model.get_done_count() == 0
    });
    model.invoke_close();
    ctx.check_health("refused progress thread");
}

fn a_refused_picture_thread_leaves_the_page_and_draws_the_next_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    let fault = harness_support::refuse_next_thread("cutting-mode-picture");
    model.invoke_open_cutting_mode();
    let told = ctx.wait_for("the refused picture thread is told", STEP_BOUND, || {
        model.get_stone_problem().contains(CAUSE)
    });
    if !ctx.expect(
        told && fault.reached() && model.get_heading().starts_with("Step 1 of"),
        "refused-picture-told",
        format!(
            "heading {:?}, problem {:?}",
            model.get_heading(),
            model.get_stone_problem()
        ),
    ) {
        return;
    }
    model.invoke_next();
    ctx.wait_for("the next step draws", STEP_BOUND, || {
        model.get_stone_drawn() && model.get_stone_problem().is_empty()
    });
    model.invoke_close();
    ctx.check_health("refused picture thread");
}
