//! A refused start of the new-version check.

use super::super::STEP_BOUND;
use crate::support::Ctx;
use pleochroma_cut::{UpdateModel, harness_support};
use slint::ComponentHandle;

/// "Check Now" whose thread is refused says so and leaves the button ready. The next press is
/// not made: it would ask GitHub.
pub(super) fn a_refused_update_check_ends_and_can_be_repeated(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let update = ui.global::<UpdateModel>();
    let fault = harness_support::refuse_next_thread("update-check");
    update.invoke_check_now();
    let told = ctx.wait_for("the refused update-check is told", STEP_BOUND, || {
        update.get_status_text().starts_with(
            "New versions could not be checked: the worker thread could not be created",
        ) && !update.get_checking()
    });
    let reached = fault.reached();
    ctx.expect(
        told && reached,
        "refused-thread-taken",
        format!("update-check: refusal taken: {reached}"),
    );
}
