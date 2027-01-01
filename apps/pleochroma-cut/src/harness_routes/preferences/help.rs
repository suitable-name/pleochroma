//! The Help menu and F1: the shortcut list, the manual, context help and the glossary.

use super::super::{
    control::Control,
    menu_bar::menu_bar_item,
    operator::{Operator, Pause},
    table::Step,
};
use crate::{
    HelpModel, ShortcutsModel, gui::help::topics, harness_support,
    harness_support::SecondaryWindow,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// Presses `?`, requires the list of shortcuts, and closes it with Escape.
///
/// # Errors
///
/// The list did not open with its heading, or did not close.
pub fn show_shortcuts(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let shortcuts = ui.global::<ShortcutsModel>();
    op.keys("?")?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || shortcuts.get_open()) {
        return Err(
            "pressing ? did not open the shortcuts list; no text box may have the keyboard"
                .to_owned(),
        );
    }
    let heading = Control::named("Keyboard Shortcuts")
        .role(AccessibleRole::Text)
        .inside_component("ShortcutOverlay");
    if !op.shows(heading) {
        return Err("the Keyboard Shortcuts list has no visible heading".into());
    }
    op.pause(Pause::Result)?;
    op.keys("Escape")?;
    if shortcuts.get_open() {
        return Err("Escape did not close the shortcuts list".into());
    }
    Ok(())
}

/// Chooses Help > User Manual and requires the Help window on its contents page.
///
/// # Errors
///
/// The window did not open on the contents page.
pub fn open_manual(op: &mut dyn Operator) -> Result<(), String> {
    menu_bar_item(op, "Help", "User Manual")?;
    op.attach(SecondaryWindow::Help)?;
    let help = harness_support::help_window()
        .ok_or("User Manual menu item did not leave a Help window open")?;
    let model = help.global::<HelpModel>();
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        model.get_chapter_title().as_str() == "Contents" && !model.get_searching()
    }) {
        return Err(format!(
            "Help > User Manual did not open the Contents page: chapter={:?}, searching={}",
            model.get_chapter_title(),
            model.get_searching()
        ));
    }
    op.pause(Pause::Result)
}

/// The topic of the page the contents list marks as open.
fn current_topic(model: &HelpModel<'_>) -> Option<String> {
    model
        .get_nav()
        .iter()
        .find(|row| row.current)
        .map(|row| row.topic.to_string())
}

/// Opens the Cutting Instructions tab, presses F1 and requires the manual's page for it.
///
/// # Errors
///
/// The tab did not show, or F1 did not open its page.
pub fn open_context_help(op: &mut dyn Operator) -> Result<(), String> {
    op.press(Control::named("Cutting Instructions").role(AccessibleRole::Tab))?;
    if op.ui().get_active_tab() != 1 {
        return Err("Cutting Instructions tab did not activate".into());
    }
    op.keys("F1")?;
    op.attach(SecondaryWindow::Help)?;
    let help = harness_support::help_window().ok_or("F1 did not leave a Help window open")?;
    let model = help.global::<HelpModel>();
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        !model.get_searching()
            && !model.get_scroll_pending()
            && current_topic(&model).as_deref() == Some(topics::CUTTING_TABLE)
    }) {
        return Err(format!(
            "F1 did not open the page of the Cutting Instructions place: topic={:?}, searching={}, scroll_pending={}",
            current_topic(&model),
            model.get_searching(),
            model.get_scroll_pending()
        ));
    }
    op.pause(Pause::Result)
}

/// Help > Glossary, a word typed into its search box, and Escape.
pub(super) fn glossary(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    menu_bar_item(op, "Help", "Glossary")?;
    let ui = op.ui();
    let help = ui.global::<HelpModel>();
    if !help.get_glossary_open() {
        return Err("Help > Glossary did not open the glossary".into());
    }
    op.type_into(
        Control::named("Search the Terms").role(AccessibleRole::TextInput),
        "mast",
    )?;
    if help.get_glossary_query() != "mast" {
        return Err("glossary search did not read back mast".into());
    }
    op.credit("HelpModel.glossary_search");
    op.pause(Pause::Result)?;
    op.keys("Escape")?;
    if help.get_glossary_open() {
        return Err("Escape did not close the glossary".into());
    }
    Ok(())
}
