//! Harness access to the message boards displayed by the app's windows.

use crate::{MainWindow, MessageModel, gui::messages::seams};
use slint::ComponentHandle;

use super::LoggedMessage;

pub fn dismiss_logged(message: &LoggedMessage) {
    seams::dismiss_logged(message.window, &message.kind, &message.text);
}

pub fn read_notice(ui: &MainWindow) -> Option<(String, String)> {
    if let Some(problem) = shown_problem() {
        return Some((problem.kind, problem.text));
    }
    ui.get_toast_visible().then(|| (ui.get_toast_type().to_string(), ui.get_toast_message().to_string()))
}

pub fn clear_notice(ui: &MainWindow) {
    if let Some(problem) = shown_problem() {
        seams::dismiss_card(problem.card);
    } else if ui.get_toast_visible() {
        ui.global::<MessageModel>().invoke_dismiss_newest();
    }
}

/// Sends a message through the app's working-window route.
pub fn raise_message(ui: &MainWindow, kind: &str, text: &str) {
    seams::raise(ui, kind, text);
}

/// Selects a joined window by its Slint type name.
#[must_use]
pub fn work_in(name: &str) -> bool {
    seams::work_in(name)
}

/// Dismisses the latest matching message.
#[must_use]
pub fn dismiss_message(text: &str) -> bool {
    seams::dismiss_text(text)
}

/// Dismisses every card of the visible stacks, so that the newest text is empty until the next
/// message, even one that says the same as a card before it.
pub fn clear_messages() {
    seams::dismiss_visible();
}

/// A warning or error card held by a visible stack.
pub struct ShownProblem {
    pub card: i32,
    pub window: &'static str,
    pub kind: String,
    pub text: String,
}

/// The newest warning or error, including cards below a stack's visible rows.
#[must_use]
pub fn shown_problem() -> Option<ShownProblem> {
    seams::visible_problem().map(|card| ShownProblem {
        card: card.id,
        window: card.window,
        kind: card.kind.as_slint().to_owned(),
        text: card.text,
    })
}

/// The text of every card held by a visible stack.
#[must_use]
pub fn shown_messages() -> Vec<String> {
    seams::visible_cards().into_iter().map(|card| card.text).collect()
}
