//! Retirement after a real temporary-library Close refusal.

use super::{
    Card, ComponentHandle, Ctx, LibrarySessionModel, SAVE_WAIT, WAIT,
    consent_to_temporary_library, harness_support, seed_newer_library, show_edit_tab,
    template_design, wait_until,
};

pub(super) fn refused_close_retires_workers(ctx: &mut Ctx<'_>) {
    const CHECK: &str = "refused-close-workers";
    const REFUSAL: &str = "Finish or cancel the temporary library export first.";
    const ROLES: &[&str] = &[
        "design-checks",
        "display",
        "library-search",
        "metrics",
        "render",
        "solid-plan",
        "solid-render",
        "tray-shadow",
        "vault-read",
        "vault-write",
    ];

    if seed_newer_library(ctx).is_none() {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<LibrarySessionModel>();
    if !consent_to_temporary_library(ctx, &ui, &model) {
        return;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let all_started = wait_until(SAVE_WAIT, || {
        let roles = ctx.app.view_worker_roles();
        // Baseline can finish and join through its timer, or hand over its cancelled handle.
        // Either way the required set is exact and the shutdown below drains every tracked job.
        roles.strip_prefix(&["baseline-deltas"]).unwrap_or(&roles) == ROLES
    });
    if !ctx.expect(
        all_started,
        CHECK,
        format!("the live design started view worker roles {:?}", ctx.app.view_worker_roles()),
    ) {
        return;
    }

    let picker = harness_support::FILE_DIALOGS.block();
    let mark = harness_support::message_mark();
    harness_support::queue_picker_cancel();
    model.invoke_export_copy();
    if !ctx.wait_for("the export keeps the window busy", WAIT, || {
        model.get_busy() && picker.waiting() == 1
    }) {
        return;
    }
    let weak = ui.as_weak();
    drop(ui);
    ctx.app.shutdown();
    ctx.expect(
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.kind == "warning" && message.text == REFUSAL),
        CHECK,
        "the real Close refusal must explain the busy temporary library export",
    );
    ctx.expect_message(mark, "warning", REFUSAL);
    let problems = ctx.app.take_shutdown_problems();
    ctx.expect(
        problems == ["close_all_windows left the main window open"],
        CHECK,
        format!("the real close refusal must remain a shutdown finding, got {problems:?}"),
    );
    ctx.expect(
        ctx.app.view_workers_drained()
            && weak.upgrade().is_none()
            && harness_support::database_released()
            && picker.waiting() == 1,
        CHECK,
        "the refused window, its database and its actual view threads must retire while the unrelated picker is held",
    );
    picker.release();
    ctx.wait_for("the held export picker leaves its gate", WAIT, || picker.waiting() == 0);
}
