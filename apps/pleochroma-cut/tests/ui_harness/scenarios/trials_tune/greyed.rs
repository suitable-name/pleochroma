//! The greyed tuning-order button in the real window: its tooltip says why it is off, and a
//! press on it reaches nothing behind it.

use super::{
    super::{
        Scenario,
        drag_gestures::{press_at, release_at},
        existing_install,
        design_helpers::open_tier_form,
        tooltips::{leave, opened_over},
    },
    listed_names, picked_tier,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, PreferencesModel, TuneModel};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

const FIRST: &str = "This tier is the first in the tuning order.";

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_greyed_compact_button_keeps_the_pointer",
        seed: existing_install,
        run: a_greyed_compact_button_keeps_the_pointer,
    }]
}

/// The first tier of the Tune list is picked: its greyed "Up" opens one tooltip with the
/// reason, and a press on it changes neither the picked tier nor the order.
fn a_greyed_compact_button_keeps_the_pointer(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    ui.global::<EditorModel>().set_inspector_tab(2);
    let tune = ui.global::<TuneModel>();
    tune.set_active(true);
    tune.invoke_mode_changed();
    pump(600);
    let Some(first) = tune.get_tiers().row_data(0) else {
        ctx.expect(false, "tune-tiers", "the Tune view lists no tier");
        return;
    };
    tune.invoke_select_tier(first.id);
    pump(500);
    let up = ctx.app.main_view().by_label("Up").into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::Button)
            && element.accessible_description().is_some_and(|text| &*text == FIRST)
    });
    let Some(up) = up else {
        ctx.expect(false, "tune-greyed-up", "no greyed Up names why it is off");
        return;
    };
    let tooltips = opened_over(&ui, &up);
    ctx.expect(
        tooltips == 1,
        "greyed-up-one-tooltip",
        format!("{tooltips} tooltips are open over the greyed Up"),
    );
    leave(&ui);

    let (picked, order) = (picked_tier(&tune), listed_names(&tune));
    let (at, size) = (up.absolute_position(), up.size());
    let (x, y) = (at.x + size.width / 2.0, at.y + size.height / 2.0);
    press_at(&ui, x, y);
    release_at(&ui, x, y);
    pump(400);
    ctx.expect(
        picked_tier(&tune) == picked && listed_names(&tune) == order,
        "greyed-up-reaches-nothing",
        format!(
            "picked {} (was {picked}), listed {:?}",
            picked_tier(&tune),
            listed_names(&tune)
        ),
    );
    ctx.check_health("greyed tuning-order button");
}
