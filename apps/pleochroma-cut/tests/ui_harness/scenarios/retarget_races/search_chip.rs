//! The Cancel on the status strip's chip of a Retarget search.

use super::super::{Scenario, editor::solved_template, existing_install};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{ActivityModel, RetargetModel};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_search_chip_cancels_in_the_same_turn",
        seed: existing_install,
        run: the_search_chip_cancels_in_the_same_turn,
    }]
}

/// The chip's Cancel ends the search before the event loop turns again.
fn the_search_chip_cancels_in_the_same_turn(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    pump(100);
    ctx.wait_for("the Retarget check ends", Duration::from_secs(60), || {
        retarget.get_validity_state() != 1
    });
    retarget.set_mode_index(1);
    retarget.invoke_proposal_changed();
    pump(100);
    ctx.wait_for("the Optimize check ends", Duration::from_secs(60), || {
        retarget.get_validity_state() != 1
    });
    retarget.invoke_search();
    let activity = ui.global::<ActivityModel>();
    let chip = activity
        .get_activities()
        .iter()
        .find(|item| item.label == "Retarget Optimize");
    let Some(chip) = chip else {
        ctx.expect(false, "search-chip", "no chip of the Retarget search");
        retarget.invoke_close();
        return;
    };
    activity.invoke_cancel(chip.id);
    ctx.expect(
        retarget.get_search_summary() == "The search was cancelled." && !retarget.get_is_busy(),
        "cancelled-in-the-same-turn",
        format!(
            "summary {:?}, busy {}",
            retarget.get_search_summary(),
            retarget.get_is_busy()
        ),
    );
    pump(50);
    ctx.expect(
        !activity
            .get_activities()
            .iter()
            .any(|item| item.label == "Retarget Optimize"),
        "search-chip-gone",
        "the chip of the cancelled search is still listed",
    );
    retarget.invoke_close();
    ctx.check_health("cancel a Retarget search on its chip");
}
