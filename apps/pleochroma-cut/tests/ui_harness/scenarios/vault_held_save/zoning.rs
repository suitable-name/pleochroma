//! Scenario: a typical zoning and Edit Zones are asked while the design library is held.

use pleochroma_cut::{EditorModel, Zoning, harness_support};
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
use crate::support::{Ctx, SecondaryWindow, app::pump};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "zoning_a_stone_does_not_wait_for_the_library",
        seed: existing_install,
        run: zoning_a_stone_does_not_wait_for_the_library,
    }]
}

/// A typical zoning and Edit Zones return while the library is held, and both arrive during
/// the hold. Fails when the saved colors are read on the window thread.
fn zoning_a_stone_does_not_wait_for_the_library(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let taken = editor.invoke_apply_named_material("Sapphire".into(), 0.0) == 0;
    ctx.expect(taken, "fixtures", "the design did not take Sapphire");
    pump(1500);
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    let zoning = ui.global::<Zoning>();
    zoning.invoke_apply_typical_pattern(1);
    zoning.invoke_edit_stone_pattern();
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held(),
        "zoning-window-thread",
        "the zoning clicks waited for the design library",
    );
    expect_no_window_thread_work(ctx);
    let arrived = ctx.wait_for("the pattern and the zone editor arrive", WAIT, || {
        zoning.get_typical_pattern_index() == 1
            && harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    ctx.expect(
        !arrived || hold.still_held(),
        "zoning-during-hold",
        "the answers came only after the hold",
    );
    drop(hold);
    ctx.check_health("zoning a stone with a held library");
}
