//! The readers of the texts the program said: its messages, panics and file dialog failures.
//!
//! These are the only functions of the harnesses that read such a text raw. Each gives a
//! [`Said`], which can be compared and shown only without private words; an empty text is left
//! out.

use crate::{
    MainWindow,
    harness_effects::route_rules::first_refusal,
    harness_privacy::Said,
    harness_support::{self, LoggedMessage},
};
use uiprobe::take_panics;

/// A message of the app with the window it went to.
pub struct SaidMessage {
    /// The window's Slint type name.
    pub window: &'static str,
    /// "info", "success", "warning" or "error".
    pub kind: String,
    /// What it says.
    pub said: Said,
}

fn said_message(message: LoggedMessage) -> Option<SaidMessage> {
    let said = Said::new("a message", message.text)?;
    Some(SaidMessage {
        window: message.window,
        kind: message.kind,
        said,
    })
}

/// The toast of the main window; `None` while none is shown.
#[must_use]
pub fn toast(ui: &MainWindow) -> Option<Said> {
    if !ui.get_toast_visible() {
        return None;
    }
    Said::new("a toast", ui.get_toast_message().as_str())
}

/// The messages of every window since `mark`, in arrival order.
#[must_use]
pub fn messages(mark: usize) -> Vec<SaidMessage> {
    harness_support::messages_since(mark)
        .into_iter()
        .filter_map(said_message)
        .collect()
}

/// The first warning or error the app showed since `mark`, as the app's reason.
#[must_use]
pub fn refusal(mark: usize) -> Option<Said> {
    let messages = harness_support::messages_since(mark);
    first_refusal(
        messages
            .iter()
            .map(|message| (message.kind.as_str(), message.text.as_str())),
    )
    .and_then(|text| Said::new("the app's reason", text))
}

/// The first message since `mark` that abandons a video.
#[must_use]
pub fn failed_message(mark: usize) -> Option<SaidMessage> {
    let messages = harness_support::messages_since(mark);
    harness_support::first_problem(&messages)
        .cloned()
        .and_then(said_message)
}

/// The newest warning or error that a window still shows.
#[must_use]
pub fn shown_card() -> Option<SaidMessage> {
    let problem = harness_support::shown_problem()?;
    said_message(LoggedMessage {
        window: problem.window,
        kind: problem.kind,
        text: problem.text,
    })
}

/// Takes the recorded panics, leaving out those that `expected` accepts.
#[must_use]
pub fn panics(expected: &mut dyn FnMut(&str) -> bool) -> Vec<Said> {
    take_panics()
        .into_iter()
        .filter(|text| !expected(text))
        .filter_map(|text| Said::new("a panic message", text))
        .collect()
}

/// Takes the failures of the file dialogs.
#[must_use]
pub fn picker_failures() -> Vec<Said> {
    harness_support::take_picker_failures()
        .into_iter()
        .filter_map(|text| Said::new("a file dialog failure", text))
        .collect()
}

/// Each text without private words, joined with "; ".
#[must_use]
pub fn joined(said: &[Said], words: &[String]) -> String {
    said.iter()
        .map(|said| said.safe(words))
        .collect::<Vec<_>>()
        .join("; ")
}
