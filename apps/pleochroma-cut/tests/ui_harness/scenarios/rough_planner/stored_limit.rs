//! The Scan Plan Time Limit is the one input of the Rough Planner that survives a restart.

use super::{Scenario, open_planner};
use crate::support::{Ctx, SettingsSeed};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow};
use slint::ComponentHandle;

/// An existing install whose stored limit is 45 seconds.
fn a_stored_limit() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\nplan_time_limit_secs = 45\n\n[settings.update_check]\nenabled = false\n"
            .to_owned(),
    )
}

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_scan_plan_time_limit_survives_a_restart",
        seed: a_stored_limit,
        run: the_scan_plan_time_limit_survives_a_restart,
    }]
}

/// The limit and the width of the rough as the planner shows them.
fn shown(window: &RoughPlannerWindow) -> (String, String) {
    let model = window.global::<RoughPlanModel>();
    (
        model.get_time_limit_secs().into(),
        model.get_rough_x().into(),
    )
}

/// Fails when the limit is not read from the settings, when a typed size outlives the program,
/// or when closing the window drops it.
fn the_scan_plan_time_limit_survives_a_restart(ctx: &mut Ctx<'_>) {
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let first = shown(&window);
    ctx.expect(
        first == ("45".to_owned(), String::new()),
        "stored-limit-read",
        format!("a first opening shows {first:?}"),
    );
    window.global::<RoughPlanModel>().set_rough_x("18.4".into());
    let hidden = window.hide();
    ctx.expect(hidden.is_ok(), "planner-closes", format!("{hidden:?}"));
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let again = shown(&window);
    ctx.expect(
        again == ("45".to_owned(), "18.4".to_owned()),
        "inputs-kept-in-the-session",
        format!("a second opening shows {again:?}"),
    );
    if !ctx.restart("restart with a stored limit", || Ok(())) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let after = shown(&window);
    ctx.expect(
        after == ("45".to_owned(), String::new()),
        "only-the-limit-is-stored",
        format!("after a restart the planner shows {after:?}"),
    );
}
