//! The keyboard goes to the page of a path and back to the card that was left, in the main window
//! and in the pop-out window.

use super::{Scenario, open_staged_gallery, pop_out};
use crate::support::{Ctx, ElementHandle, WindowView, app::pump};
use pleochroma_cut::{MainWindow, PathsModel, harness_routes::control::Control, harness_support};
use slint::{ComponentHandle, LogicalSize, Model, platform::PointerEventButton};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_path_page_returns_to_its_card",
        seed: super::existing_install,
        run: the_path_page_returns_to_its_card,
    }]
}

fn page_button<C: ComponentHandle>(
    view: &'static str,
    ui: &C,
    label: &str,
) -> Option<ElementHandle> {
    Control::named(label)
        .role(AccessibleRole::Button)
        .inside_component("PathDetail")
        .find_all(&WindowView::of(view, ui))
        .into_iter()
        .next()
}

fn card_more<C: ComponentHandle>(
    view: &'static str,
    ui: &C,
    slot: usize,
    title: &str,
) -> Option<ElementHandle> {
    let (view, card) = gallery_card(view, ui, slot)?;
    let link = format!("More about {title}");
    Control::named(&link)
        .role(AccessibleRole::Button)
        .find_all(&WindowView::subtree("PathCard", card, view.size))
        .into_iter()
        .next()
}

fn gallery_card<C: ComponentHandle>(
    name: &'static str,
    ui: &C,
    slot: usize,
) -> Option<(WindowView, ElementHandle)> {
    let view = WindowView::of(name, ui);
    // Staged paths can share a title; use the card's position within this gallery.
    let card = Control::starting("Path ")
        .role(AccessibleRole::ListItem)
        .inside_component("PathsGallery")
        .find_all(&view)
        .into_iter()
        .nth(slot)?;
    Some((view, card))
}

fn click(element: Option<ElementHandle>) -> bool {
    element.is_some_and(|element| {
        element.mock_single_click(PointerEventButton::Left);
        pump(300);
        true
    })
}

fn holds<C: ComponentHandle>(ui: &C, element: Option<ElementHandle>) -> bool {
    element.is_some_and(|element| harness_support::focus_is_in(ui.window(), &element))
}

/// Opens card 0, returns by the keyboard, then goes to card 1 through Next Path and returns there.
fn walk<C: ComponentHandle>(
    ctx: &mut Ctx<'_>,
    view: &'static str,
    ui: &C,
    paths: &PathsModel<'_>,
    titles: &[String; 2],
) {
    let [first, second] = titles;
    let more = |slot, title| card_more(view, ui, slot, title);
    let button = |label| page_button(view, ui, label);
    if !ctx.expect(
        click(more(0, first))
            && paths.get_detail_open()
            && paths.get_selected() == 0
            && holds(ui, button("All Paths")),
        "paths-keyboard-to-page",
        format!("{view}: the first card did not open its page and hand focus to All Paths"),
    ) {
        return;
    }
    pleochroma_cut_ui_units::keys(ui, "Space");
    pump(300);
    if !ctx.expect(
        !paths.get_detail_open() && holds(ui, more(0, first)),
        "paths-keyboard-to-card",
        format!("{view}: the first card's More link lacks focus after All Paths"),
    ) {
        return;
    }
    pleochroma_cut_ui_units::keys(ui, "Space");
    pump(300);
    if !ctx.expect(
        paths.get_detail_open()
            && paths.get_selected() == 0
            && click(button("Next Path"))
            && paths.get_selected() == 1
            && paths.get_detail_counter() == "2 of 3"
            && click(button("All Paths")),
        "paths-page-steps",
        format!("{view}: Next Path did not lead to the second path and back to the gallery"),
    ) {
        return;
    }
    if ctx.expect(
        !paths.get_detail_open()
            && paths.get_selected() == 1
            && holds(ui, more(1, second))
            && !holds(ui, more(0, first)),
        "paths-keyboard-to-card",
        format!("{view}: the second card's More link lacks focus after Next Path and All Paths"),
    ) {
        select_cards(ctx, view, ui, paths);
    }
}

fn select_cards<C: ComponentHandle>(
    ctx: &mut Ctx<'_>,
    view: &'static str,
    ui: &C,
    paths: &PathsModel<'_>,
) {
    let selection_holds_focus = || {
        let picker = Control::named("Path Selection")
            .role(AccessibleRole::Groupbox)
            .inside_component("PathsGallery")
            .find_all(&WindowView::of(view, ui))
            .into_iter()
            .next();
        holds(ui, picker)
    };
    let reached = (0..24).any(|_| {
        pleochroma_cut_ui_units::keys(ui, "Shift+Tab");
        pump(50);
        selection_holds_focus()
    });
    if !ctx.expect(
        reached,
        "paths-card-focus",
        format!("{view}: the gallery's selection control did not take keyboard focus"),
    ) {
        return;
    }

    // Clear the fixture's selection without scrolling, then let the focused card select itself.
    paths.set_selected(-1);
    let preview = paths.get_previewed();
    pleochroma_cut_ui_units::keys(ui, "Space");
    pump(200);
    if !ctx.expect(
        paths.get_selected() == 0 && paths.get_previewed() == preview && !paths.get_detail_open(),
        "paths-card-keyboard-selection",
        format!("{view}: Space did not select the first path without previewing it"),
    ) {
        return;
    }

    let acted = gallery_card(view, ui, 1).is_some_and(|(_, card)| {
        card.invoke_accessible_default_action();
        pump(200);
        true
    });
    ctx.expect(
        acted
            && paths.get_selected() == 1
            && paths.get_previewed() == preview
            && !paths.get_detail_open(),
        "paths-card-accessible-selection",
        format!("{view}: the second card's accessible action did not select it without previewing"),
    );
}

/// The titles of the first two cards.
fn titles(ui: &MainWindow) -> Option<[String; 2]> {
    let cards = ui.global::<PathsModel>().get_cards();
    Some([
        cards.row_data(0)?.title.to_string(),
        cards.row_data(1)?.title.to_string(),
    ])
}

fn the_path_page_returns_to_its_card(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged_gallery(ctx, 3) else {
        return;
    };
    let Some(titles) = titles(&ui) else {
        ctx.expect(
            false,
            "paths-cards",
            "the staged result has fewer than two cards",
        );
        return;
    };
    walk(ctx, "MainWindow", &ui, &ui.global::<PathsModel>(), &titles);
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    window.window().set_size(LogicalSize::new(1100.0, 1100.0));
    pump(300);
    let held = harness_support::focus_path(ui.window());
    walk(
        ctx,
        "PathsWindow",
        &window,
        &window.global::<PathsModel>(),
        &titles,
    );
    ctx.expect(
        harness_support::focus_path(ui.window()) == held,
        "paths-main-keyboard",
        "the pop-out window moved the main window's keyboard",
    );
    ctx.check_health("Paths page from the keyboard");
}
