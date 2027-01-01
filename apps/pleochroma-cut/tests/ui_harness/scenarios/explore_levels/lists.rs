//! The lists keep their models while the panel is used, only the page on screen is traced, and
//! both maps of a page follow the palette together.

use super::{PAGE_WAIT, open_staged, page_complete, reveal_paths_control, show_paths_inspector};
use crate::{
    scenarios::{
        Scenario, existing_install, explore_window::pictures_settled, still_export::small_still_cpu_seed,
    },
    support::{Ctx, app::pump, driving},
};
use pleochroma_cut::{
    MainWindow, PathsModel, PreferencesModel, gui::harness_detail_asks,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Image, Model, Rgba8Pixel};

use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_tick_keeps_the_rows_of_the_lists",
            seed: small_still_cpu_seed,
            run: tick_keeps_rows,
        },
        Scenario {
            name: "only_the_page_on_screen_is_traced",
            seed: existing_install,
            run: only_the_shown_page,
        },
        Scenario {
            name: "the_maps_of_a_page_change_their_colors_together",
            seed: existing_install,
            run: maps_change_together,
        },
    ]
}

fn tick_keeps_rows(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 4) else {
        return;
    };
    let model = ui.global::<PathsModel>();
    if !show_paths_inspector(ctx, &ui)
        || !ctx.wait_for("the pictures are traced", PAGE_WAIT, || {
            pictures_settled(&model)
        })
    {
        return;
    }
    let Some(first) = model.get_cards().row_data(0) else {
        ctx.expect(false, "paths-list-card", "the result has no card");
        return;
    };
    // A click on the line picks the card and gives the list the keyboard.
    let line = Control::named(&first.title)
        .role(AccessibleRole::ListItem)
        .inside_component("PathsView");
    let clicked =
        reveal_paths_control(ctx, line).and_then(|()| driving::pointer_press(ctx.app, line));
    pump(300);
    let credit = match clicked {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "paths-list-line", why);
            return;
        }
    };
    let list = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_id("PathsView::path-focus")
        .find_first();
    let focused = model.get_selected() == 0
        && list.is_some_and(|list| harness_support::focus_is_in(ui.window(), &list));
    if !ctx.expect(
        focused,
        "paths-list-focus",
        "the first compact row did not take the keyboard",
    ) {
        credit.judge(false);
        return;
    }
    let (cards, pictures) = (model.get_cards(), model.get_card_pictures());
    for wanted in 1..=3 {
        ctx.press("Down");
        let selected = model.get_selected();
        if !ctx.expect(
            selected == wanted,
            "paths-list-down",
            format!("Down should select card {wanted}; card {selected} is selected"),
        ) {
            credit.judge(false);
            return;
        }
    }
    model.invoke_form_edited();
    pump(300);
    // The arrows move the selection only when the press gave the list the keyboard.
    credit.judge(model.get_selected() == 3);
    ctx.expect(
        model.get_selected() == 3,
        "paths-list-keyboard",
        format!(
            "three presses of Down selected card {}",
            model.get_selected()
        ),
    );
    ctx.expect(
        model.get_cards() == cards && model.get_card_pictures() == pictures,
        "paths-list-models",
        "a list got another model",
    );
    ctx.check_health("Paths lists kept");
}

fn only_the_shown_page(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 8) else {
        return;
    };
    let model = ui.global::<PathsModel>();
    model.invoke_open_detail(0);
    for _ in 0..5 {
        model.invoke_next_path();
    }
    if !ctx.wait_for("page 6 is complete", PAGE_WAIT, || page_complete(&model)) {
        return;
    }
    let asked = harness_detail_asks().len();
    for _ in 0..3 {
        model.invoke_previous_path();
    }
    if !ctx.wait_for("page 3 is complete", PAGE_WAIT, || page_complete(&model)) {
        return;
    }
    let asks = harness_detail_asks();
    ctx.expect(
        asks.iter().skip(asked).any(|parts| parts.contains(&"path")),
        "paths-page-asked-again",
        format!("page 3 was not asked again: {asks:?}"),
    );
    ctx.check_health("Paths pages stepped past");
}

/// Every pixel of a map. One pixel alone may have the same color in both palettes.
fn pixels(image: &Image) -> Option<Vec<Rgba8Pixel>> {
    image.to_rgba8().map(|buffer| buffer.as_slice().to_vec())
}

/// The base's and the path's static map.
fn static_maps(model: &PathsModel<'_>) -> [Option<Vec<Rgba8Pixel>>; 2] {
    [
        pixels(&model.get_map_base_static()),
        pixels(&model.get_map_path_static()),
    ]
}

/// Whether the two maps of the page differ from `before` (both of them).
fn both_changed(model: &PathsModel<'_>, before: &[Option<Vec<Rgba8Pixel>>; 2]) -> bool {
    let [base, path] = static_maps(model);
    base != before[0] && path != before[1]
}

fn set_high_contrast(ui: &MainWindow, on: bool) {
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_high_contrast(on);
    preferences.invoke_high_contrast_changed(on);
    pump(300);
}

fn maps_change_together(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let model = ui.global::<PathsModel>();
    model.invoke_open_detail(0);
    if !ctx.wait_for("the page is complete", PAGE_WAIT, || page_complete(&model)) {
        return;
    }
    let normal = static_maps(&model);
    let asked = harness_detail_asks().len();
    set_high_contrast(&ui, true);
    ctx.expect(
        both_changed(&model, &normal),
        "paths-maps-palette",
        "a map kept the normal colors",
    );
    ctx.expect(
        harness_detail_asks().len() == asked,
        "paths-maps-no-ask",
        "the switch asked for a trace",
    );
    model.invoke_next_path();
    if ctx.wait_for("the next page is complete", PAGE_WAIT, || {
        page_complete(&model)
    }) {
        ctx.expect(
            both_changed(&model, &normal),
            "paths-maps-next-page",
            "a map of the next page has the normal colors",
        );
    }
    set_high_contrast(&ui, false);
    ctx.check_health("Paths maps follow the palette");
}
