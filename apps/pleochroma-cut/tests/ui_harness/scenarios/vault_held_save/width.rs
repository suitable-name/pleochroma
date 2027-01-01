//! Scenario: another girdle width is set while the design library is held.

use pleochroma_cut::{EditorModel, harness_support};
use slint::ComponentHandle;

use super::{
    super::{
        Scenario,
        editor::{Card, show_edit_tab, template_design},
        existing_install,
        hdr_lighting::WAIT,
    },
    HOLD_LIMIT, event_loop_marker, expect_no_window_thread_work,
};
use crate::support::{Ctx, app::pump};

/// The material whose zones scale with the stone.
const SCALING: &str = "Harness Scaling Melon";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_width_change_does_not_wait_for_the_library",
        seed: existing_install,
        run: a_width_change_does_not_wait_for_the_library,
    }]
}

/// Restarts the app on a fresh profile whose library holds [`SCALING`]; `false` records the
/// finding.
fn restart_with_the_material(ctx: &mut Ctx<'_>) -> bool {
    ctx.relaunch_seeded("relaunch with a zoned material", |_| {
        harness_support::seed_relative_zoned_material(SCALING)
            .map_err(|e| format!("cannot seed the library: {e}"))
    })
}

/// The zones of the material take the new width while the library is held. Fails when they are
/// read from the library again.
fn a_width_change_does_not_wait_for_the_library(ctx: &mut Ctx<'_>) {
    if !restart_with_the_material(ctx) {
        return;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let taken = editor.invoke_apply_named_material(SCALING.into(), 0.0) == 0;
    let sized = editor.invoke_commit_stone_width("7".into());
    ctx.expect(
        taken && sized.is_empty(),
        "fixtures",
        format!("the design did not take the material or the width: {sized}"),
    );
    if !ctx.wait_for("the solve of the design ends", WAIT, || {
        !editor.get_solve_running()
    }) {
        return;
    }
    pump(1500);
    let narrow = harness_support::render_material();
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    let refused = editor.invoke_commit_stone_width("14".into());
    let marker = event_loop_marker(ctx);
    let wide = harness_support::render_material();
    ctx.expect(
        refused.is_empty() && marker && hold.still_held(),
        "width-window-thread",
        format!("the width change waited for the design library, or was refused: {refused}"),
    );
    ctx.expect(
        wide != narrow,
        "width-zones",
        format!("the zones kept their size while the library was held: {wide:?}"),
    );
    expect_no_window_thread_work(ctx);
    drop(hold);
    ctx.check_health("a girdle width with the library held");
}
