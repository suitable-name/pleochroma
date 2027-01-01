//! Records harness messages even when the visible toast has already changed.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// A message the app sent to a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedMessage {
    /// The window's Slint type name.
    pub window: &'static str,
    pub kind: String,
    pub text: String,
}

static MESSAGES: Mutex<Vec<LoggedMessage>> = Mutex::new(Vec::new());

fn messages() -> MutexGuard<'static, Vec<LoggedMessage>> {
    MESSAGES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The position of the next message.
#[must_use]
pub fn message_mark() -> usize {
    messages().len()
}

/// The messages sent since the given mark, in arrival order.
#[must_use]
pub fn messages_since(mark: usize) -> Vec<LoggedMessage> {
    messages().get(mark..).unwrap_or_default().to_vec()
}

/// The first message after the mark whose kind matches and whose text starts with the sentence.
#[must_use]
pub fn message_after(mark: usize, kind: &str, sentence: &str) -> Option<LoggedMessage> {
    messages().get(mark..)?.iter()
        .find(|message| message.kind == kind && message.text.starts_with(sentence))
        .cloned()
}

pub fn note_message(window: &'static str, kind: &str, text: &str) {
    messages().push(LoggedMessage { window, kind: kind.to_owned(), text: text.to_owned() });
}

/// Whether a message of this kind (`MainWindow.toast_type`) abandons the video: an error or a
/// warning is a problem the lesson hid; an info or success message is the app talking.
#[must_use]
pub fn toast_fails_step(kind: &str) -> bool {
    matches!(kind, "error" | "warning")
}

/// The first message of `messages` that abandons a video.
#[must_use]
pub fn first_problem(messages: &[LoggedMessage]) -> Option<&LoggedMessage> {
    messages
        .iter()
        .find(|message| toast_fails_step(&message.kind))
}

/// `reason`, with what the app said meanwhile.
#[must_use]
pub fn with_message(reason: String, said: Option<&str>) -> String {
    match said {
        Some(said) => format!("{reason}; the app said: {said}"),
        None => reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logged(entries: &[(&str, &str)]) -> Vec<LoggedMessage> {
        entries
            .iter()
            .map(|&(kind, text)| LoggedMessage {
                window: "MainWindow",
                kind: kind.to_owned(),
                text: text.to_owned(),
            })
            .collect()
    }

    #[test]
    fn an_error_message_counts_after_a_later_notice() {
        type Case<'a> = (&'a [(&'a str, &'a str)], Option<&'a str>);
        let cases: [Case<'_>; 5] = [
            (&[("error", "a"), ("info", "b")], Some("a")),
            (&[("warning", "w")], Some("w")),
            (&[("info", "i"), ("success", "s")], None),
            (&[("info", "i"), ("warning", "w"), ("error", "e")], Some("w")),
            (&[], None),
        ];
        for (entries, expected) in cases {
            let list = logged(entries);
            let found = first_problem(&list).map(|message| message.text.as_str());
            assert_eq!(found, expected, "{entries:?}");
        }
    }

    #[test]
    fn only_error_and_warning_toasts_fail_a_step() {
        assert!(toast_fails_step("error"));
        assert!(toast_fails_step("warning"));
        assert!(!toast_fails_step("info"));
        assert!(!toast_fails_step("success"));
        assert!(!toast_fails_step(""));
    }

    #[test]
    fn a_failed_step_says_what_the_app_said() {
        let reason = || "the goal was not met".to_owned();
        assert_eq!(
            with_message(reason(), Some("Cannot save: disk full")),
            "the goal was not met; the app said: Cannot save: disk full"
        );
        assert_eq!(with_message(reason(), None), "the goal was not met");
    }

    #[test]
    fn the_message_log_answers_only_for_what_came_after_the_mark() {
        const WINDOW: &str = "MessageLogWindow";
        const START: &str = "Design Paths could not start";
        const REFUSED: &str =
            "Design Paths could not start: the worker thread could not be created (x).";
        note_message(WINDOW, "error", "Old text");
        let mark = message_mark();
        note_message(WINDOW, "info", "Saved");
        note_message(WINDOW, "error", "Cannot save: disk full");

        let entries: Vec<_> = messages_since(mark).into_iter()
            .filter(|message| message.window == WINDOW)
            .collect();
        assert_eq!(
            entries.iter().map(|message| (message.kind.as_str(), message.text.as_str())).collect::<Vec<_>>(),
            [("info", "Saved"), ("error", "Cannot save: disk full")]
        );
        assert_eq!(message_after(mark, "error", "Cannot save").as_ref(), entries.get(1));
        assert_eq!(message_after(mark, "error", "Old"), None);
        assert_eq!(message_after(mark, "info", "Cannot save"), None);
        assert_eq!(message_after(mark, "error", "disk full"), None);
        assert!(!messages_since(message_mark()).iter().any(|message| message.window == WINDOW));

        // A refusal that says nothing must not be answered by the text of the one before it.
        note_message(WINDOW, "error", REFUSED);
        let mark = message_mark();
        assert_eq!(message_after(mark, "error", START), None);
        note_message(WINDOW, "error", REFUSED);
        assert!(message_after(mark, "error", START).is_some());
    }
}
