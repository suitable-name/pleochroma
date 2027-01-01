//! The search boxes of the header, the glossary and the help window keep the keyboard.

use super::{super::secondary_windows::wait_open, Scenario, existing_install};
use crate::support::{
    Ctx, SecondaryWindow, WindowView,
    app::{pump, wait_until},
    driving::{stroke_for, stroke_held, type_text},
};
use pleochroma_cut::{
    HelpModel, HelpWindow, KeyboardHolder, LibraryModel,
    harness_support::{self, keyboard_holder},
};
use slint::{ComponentHandle, Model, platform::Key, private_unstable_api::re_exports::WindowInner};
use std::time::Duration;
use uiprobe::AccessibleRole;

pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_search_boxes_of_the_app_keep_the_keyboard",
        seed: existing_install,
        run: the_search_boxes_keep_the_keyboard,
    }]
}

fn the_search_boxes_keep_the_keyboard(ctx: &mut Ctx<'_>) {
    header_box(ctx);
    glossary_box(ctx);
    help_window_box(ctx);
}

/// The box holds a line field again after its clear button went away.
fn expect_line(ctx: &mut Ctx<'_>, window: &slint::Window, place: &str) {
    let held = keyboard_holder(window);
    ctx.expect(
        held == KeyboardHolder::Line,
        "search-box-keeps-the-keyboard",
        format!("{place}: {held:?} holds the keyboard after the box was cleared"),
    );
}

fn header_box(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ctx.press("Ctrl+F");
    pump(150);
    type_text(ui.window(), "abc");
    ctx.press("Tab");
    ctx.press("Space");
    pump(150);
    ctx.expect(
        ui.global::<LibraryModel>().get_search_text().is_empty(),
        "header-search-clear",
        "Space did not clear the library search",
    );
    expect_line(ctx, ui.window(), "header");
}

fn glossary_box(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let help = ui.global::<HelpModel>();
    help.invoke_open_glossary("".into());
    pump(150);
    type_text(ui.window(), "table");
    ctx.press("Tab");
    ctx.press("Space");
    pump(150);
    expect_line(ctx, ui.window(), "glossary");
    ctx.press("Escape");
    pump(150);
}

/// Whether the item that holds the keyboard starts inside the button labelled `label`.
fn holds_button(window: &HelpWindow, label: &str) -> bool {
    let focused = WindowInner::from_pub(window.window())
        .focus_item
        .borrow()
        .upgrade();
    let Some(item) = focused else {
        return false;
    };
    let origin = item.map_to_window(item.geometry().origin);
    WindowView::of("HelpWindow", window)
        .by_label(label)
        .into_iter()
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .any(|element| {
            let (at, size) = (element.absolute_position(), element.size());
            (at.x - 0.5..at.x + size.width).contains(&origin.x)
                && (at.y - 0.5..at.y + size.height).contains(&origin.y)
        })
}

/// Where the headings of the page that are on screen stand.
fn heading_places(window: &HelpWindow) -> Vec<(String, f32)> {
    let view = WindowView::of("HelpWindow", window);
    let blocks = window.global::<HelpModel>().get_blocks();
    blocks
        .iter()
        .filter(|block| block.kind == 1 && !block.plain.is_empty())
        .flat_map(|block| {
            let text = block.plain.to_string();
            view.by_label(&text)
                .into_iter()
                .filter(|element| {
                    element.accessible_role() == Some(AccessibleRole::Text)
                        && element.absolute_position().x >= 260.0
                })
                .map(move |element| (text.clone(), element.absolute_position().y))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Types "facet" into the manual's search box and waits for the results.
fn search_the_manual(ctx: &mut Ctx<'_>, window: &HelpWindow) -> bool {
    stroke_held(window.window(), Key::Control, "f", 150);
    type_text(window.window(), "facet");
    let model = window.global::<HelpModel>();
    let found = wait_until(Duration::from_secs(30), || {
        model.get_searching() && model.get_hits().row_count() > 0
    });
    ctx.expect(found, "help-search-hits", "searching the manual for \"facet\" gave no hit")
}

fn help_window_box(ctx: &mut Ctx<'_>) {
    ctx.press("F1");
    let opened = wait_open(SecondaryWindow::Help, true, 10);
    ctx.expect(opened, "help-opens-f1", "F1 did not open the Help window");
    let Some(window) = harness_support::help_window().filter(|_| opened) else {
        return;
    };
    let model = window.global::<HelpModel>();
    if !ctx.wait_for("the help manual loads", Duration::from_secs(60), || {
        model.get_blocks().row_count() > 0
    }) || !search_the_manual(ctx, &window)
    {
        return;
    }
    stroke_for(window.window(), Key::Tab, 120);
    stroke_for(window.window(), " ", 150);
    ctx.expect(
        model.get_search_text().is_empty(),
        "help-search-clear",
        "Space did not clear the manual's search",
    );
    expect_line(ctx, window.window(), "help window");

    if !search_the_manual(ctx, &window) {
        return;
    }
    let Some(hit) = model.get_hits().row_data(0) else {
        return;
    };
    let label = if hit.section.is_empty() {
        hit.chapter.to_string()
    } else {
        format!("{}, {}", hit.chapter, hit.section)
    };
    // Every chapter of the list on the left stands between the box and the first result.
    let presses = model.get_nav().row_count() + 20;
    let reached = (0..presses).any(|_| {
        stroke_for(window.window(), Key::Tab, 120);
        holds_button(&window, &label)
    });
    if !ctx.expect(reached, "help-hit-reached", format!("Tab never reaches {label}")) {
        return;
    }
    stroke_for(window.window(), Key::Return, 150);
    let before = heading_places(&window);
    stroke_for(window.window(), Key::PageDown, 150);
    if heading_places(&window) == before {
        // The result is at the end of its chapter.
        stroke_for(window.window(), Key::PageUp, 150);
    }
    ctx.expect(
        !model.get_searching() && heading_places(&window) != before,
        "help-page-keys-after-a-result",
        "the page did not move under the keys after a result was opened",
    );
    // The first Escape empties the search box, the second closes the window.
    stroke_for(window.window(), Key::Escape, 150);
    stroke_for(window.window(), Key::Escape, 150);
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::Help),
        "help-escape-closes",
        "Escape did not close the Help window after a result was opened",
    );
}
