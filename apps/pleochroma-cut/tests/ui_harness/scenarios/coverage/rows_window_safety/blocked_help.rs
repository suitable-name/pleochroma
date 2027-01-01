//! The wired blocked start: the shortcut list, the palette, the glossary and F1's page, and
//! the close that leaves no window behind.

use super::{WAIT, seed_newer_library};
use crate::support::{
    Ctx, SecondaryWindow,
    app::pump,
    driving::{KEY_SETTLE_MS, stroke, stroke_held, type_text},
};
use pleochroma_cut::{
    CommandModel, CommandPaletteModel, HelpModel, LibrarySessionModel, ManualState,
    ShortcutsModel, gui::help::manual, harness_support,
};
use slint::{
    ComponentHandle, Model,
    platform::{Key, WindowEvent},
};

const CHECK: &str = "blocked-help";

pub(super) fn palette_shortcuts_and_glossary(ctx: &mut Ctx<'_>) {
    if seed_newer_library(ctx).is_none() {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<LibrarySessionModel>();
    if !ctx.expect(model.get_blocked(), CHECK, "the start is not blocked") {
        return;
    }

    ui.global::<CommandModel>()
        .invoke_run("help.shortcuts".into());
    let shortcuts = ui.global::<ShortcutsModel>();
    ctx.expect(
        shortcuts.get_open() && shortcuts.get_shortcuts().row_count() > 0,
        CHECK,
        "the shortcut list did not open with its rows",
    );
    shortcuts.set_open(false);
    pump(150);

    stroke_held(ui.window(), Key::Control, "k", KEY_SETTLE_MS);
    let palette = ui.global::<CommandPaletteModel>();
    if !ctx.expect(palette.get_open(), CHECK, "Ctrl+K did not open the palette") {
        return;
    }
    type_text(ui.window(), "glossary");
    pump(150);
    stroke(ui.window(), Key::Return);
    let help = ui.global::<HelpModel>();
    if !ctx.wait_for("the glossary", WAIT, || help.get_glossary_open()) {
        return;
    }
    help.set_glossary_open(false);
    pump(150);

    ui.global::<CommandModel>()
        .invoke_run("help.context".into());
    let shown = || {
        harness_support::help_window().filter(|window| {
            let page = window.global::<HelpModel>();
            page.get_manual_state() == ManualState::Ready && page.get_blocks().row_count() > 0
        })
    };
    if !ctx.wait_for("the page of F1", WAIT, || shown().is_some()) {
        return;
    }
    let title = shown().map(|window| window.global::<HelpModel>().get_chapter_title());
    let contents = manual::chapters()
        .first()
        .map(|chapter| chapter.label.as_str());
    ctx.expect(
        title.as_deref() == contents,
        CHECK,
        format!("F1 shows {title:?}, not the contents page"),
    );

    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ctx.expect(
        !ui.window().is_visible() && !harness_support::is_window_open(SecondaryWindow::Help),
        CHECK,
        "a window stays open after the main window is closed",
    );
}
