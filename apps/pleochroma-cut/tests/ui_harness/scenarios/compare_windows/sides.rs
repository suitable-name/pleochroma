//! Scenarios: the Retarget pane traces only the sides that are there, repaints its pattern maps
//! in the palette that is on, and offers the divider and the figures.

use super::{Scenario, existing_install, pane_shown};
use crate::{
    scenarios::editor::{Card, template_design},
    support::{Ctx, app::pump},
};
use pleochroma_cut::{CompareModel, PreferencesModel, RetargetModel};
use slint::{ComponentHandle, Image, Model};
use std::time::Duration;

/// The rating of the pattern is done.
const RATED: i32 = 3;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_waiting_side_is_not_traced",
            seed: existing_install,
            run: the_waiting_side_is_not_traced,
        },
        Scenario {
            name: "a_high_contrast_switch_repaints_the_pattern_maps",
            seed: existing_install,
            run: a_high_contrast_switch_repaints_the_maps,
        },
        Scenario {
            name: "the_retarget_pane_offers_the_divider_and_the_figures",
            seed: existing_install,
            run: the_pane_offers_the_divider_and_the_figures,
        },
    ]
}

/// Opens Retarget on the template design and waits for the pictures of its pane.
fn open_retarget(ctx: &mut Ctx<'_>) -> bool {
    if !template_design(ctx, Card::First) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    let main = ui.global::<CompareModel>();
    ctx.wait_for(
        "the pane has its pictures",
        Duration::from_secs(60),
        || retarget.get_validity_state() != 1 && pane_shown(&main),
    )
}

fn the_waiting_side_is_not_traced(ctx: &mut Ctx<'_>) {
    if !open_retarget(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let main = ui.global::<CompareModel>();
    ui.global::<RetargetModel>().set_mode_index(1);
    main.invoke_open_retarget_embedded();
    pump(300);
    main.set_renderer_index(1);
    main.invoke_renderer_changed(1);
    let mut statuses = Vec::new();
    ctx.wait_for("the one side is traced", Duration::from_mins(5), || {
        statuses.push(main.get_status().to_string());
        main.get_status().contains("Traced (48 spp)")
    });
    ctx.expect(
        statuses.iter().all(|status| !status.contains("of 2"))
            && main.get_after_waiting()
            && main.get_after_image().size().width == 0,
        "one-side-traced",
        format!("statuses {statuses:?}"),
    );
    ui.global::<RetargetModel>().invoke_close();
    pump(400);
    ctx.check_health("a traced pane with one side");
}

/// The bytes of the before side's static pattern map.
fn map_bytes(image: &Image) -> Option<Vec<u8>> {
    image.to_rgba8().map(|pixels| pixels.as_bytes().to_vec())
}

fn a_high_contrast_switch_repaints_the_maps(ctx: &mut Ctx<'_>) {
    if !open_retarget(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let main = ui.global::<CompareModel>();
    if !ctx.wait_for("the pattern is rated", Duration::from_mins(10), || {
        main.get_pattern_state() == RATED
    }) {
        return;
    }
    let preferences = ui.global::<PreferencesModel>();
    let shown = || map_bytes(&main.get_pattern_before_static());
    let standard = shown();
    preferences.invoke_high_contrast_changed(true);
    pump(300);
    let strong = shown();
    preferences.invoke_high_contrast_changed(false);
    pump(300);
    ctx.expect(
        standard.is_some() && strong != standard && shown() == standard,
        "maps-follow-high-contrast",
        "the pattern maps did not follow the High Contrast switch",
    );
    ui.global::<RetargetModel>().invoke_close();
    pump(400);
    ctx.check_health("pattern maps over a High Contrast switch");
}

fn the_pane_offers_the_divider_and_the_figures(ctx: &mut Ctx<'_>) {
    if !open_retarget(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let main = ui.global::<CompareModel>();
    ctx.wait_for("the figures are measured", Duration::from_mins(5), || {
        main.get_metric_rows().row_count() >= 6
    });
    pump(300);
    let view = ctx.app.main_view();
    let divider = !view.by_label("Split Slider").is_empty();
    let figures = view.has("Contrast");
    ctx.expect(
        divider && figures,
        "divider-and-figures",
        format!("divider {divider}, figures {figures}"),
    );
    ui.global::<RetargetModel>().invoke_close();
    pump(400);
    ctx.check_health("the divider and the figures of the Retarget pane");
}
