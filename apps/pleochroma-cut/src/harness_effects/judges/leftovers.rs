//! Which of the things a step of a click pass left behind are findings.

use std::collections::HashSet;

/// What a step of a click pass left behind.
#[derive(Clone, Debug, Default)]
pub struct Left {
    /// The panics the recorder caught.
    pub panics: Vec<String>,
    /// The file dialogs nobody answered.
    pub dialogs: Vec<String>,
    /// The messages the app sent, as (kind, text).
    pub messages: Vec<(String, String)>,
}

/// The findings a pass has told already, and the messages its state shows on purpose.
#[derive(Clone, Debug)]
pub struct Told {
    state: String,
    expects: &'static [&'static str],
    known: HashSet<(&'static str, String)>,
}

impl Told {
    /// Nothing told yet for `state`, which shows a message that starts like one of `expects` on
    /// purpose.
    #[must_use]
    pub fn new(state: impl Into<String>, expects: &'static [&'static str]) -> Self {
        Self {
            state: state.into(),
            expects,
            known: HashSet::new(),
        }
    }

    /// The findings of `step` as (check, text), each once per pass.
    ///
    /// Panics, file dialogs and the warnings and errors the state does not expect are findings.
    pub fn findings(&mut self, step: &str, left: Left) -> Vec<(&'static str, String)> {
        let expects = self.expects;
        let panics = left.panics.into_iter().map(|text| ("panic", text));
        let dialogs = left
            .dialogs
            .into_iter()
            .map(|text| ("unexpected-file-dialog", text));
        let messages = left
            .messages
            .into_iter()
            .filter(|(kind, text)| {
                matches!(kind.as_str(), "error" | "warning")
                    && !expects.iter().any(|start| text.starts_with(start))
            })
            .map(|(kind, text)| ("error-toast", format!("{kind}: {text}")));
        panics
            .chain(dialogs)
            .chain(messages)
            .filter(|found| self.known.insert(found.clone()))
            .map(|(check, text)| (check, format!("{}: {step}: {text}", self.state)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(values: &[&str]) -> Vec<String> {
        values.iter().map(|&value| value.to_owned()).collect()
    }

    fn messages(values: &[(&str, &str)]) -> Vec<(String, String)> {
        values
            .iter()
            .map(|&(kind, text)| (kind.to_owned(), text.to_owned()))
            .collect()
    }

    fn everything() -> Left {
        Left {
            panics: owned(&["boom"]),
            dialogs: owned(&["Open File"]),
            messages: messages(&[
                ("error", "It broke"),
                ("warning", "Careful"),
                ("info", "Copied"),
                ("success", "Saved"),
                ("error", "Could not read the file"),
            ]),
        }
    }

    fn only(kind: &str, text: &str) -> Left {
        Left {
            messages: messages(&[(kind, text)]),
            ..Left::default()
        }
    }

    #[test]
    fn what_an_opening_left_is_told_once_and_expected_messages_are_not() {
        const NONE: [(&str, String); 0] = [];
        let mut told = Told::new("Shortcuts", &["Could not read"]);
        assert_eq!(
            told.findings("opening", everything()),
            [
                ("panic", "Shortcuts: opening: boom".to_owned()),
                (
                    "unexpected-file-dialog",
                    "Shortcuts: opening: Open File".to_owned()
                ),
                (
                    "error-toast",
                    "Shortcuts: opening: error: It broke".to_owned()
                ),
                (
                    "error-toast",
                    "Shortcuts: opening: warning: Careful".to_owned()
                ),
            ]
        );
        assert_eq!(told.findings("touching the fields", everything()), NONE);
        assert_eq!(
            told.findings("opening", only("error", "Another one")),
            [(
                "error-toast",
                "Shortcuts: opening: error: Another one".to_owned()
            )]
        );
        assert_eq!(told.findings("opening", Left::default()), NONE);
        assert_eq!(
            Told::new("x", &[]).findings("opening", only("error", "Could not read the file")),
            [(
                "error-toast",
                "x: opening: error: Could not read the file".to_owned()
            )]
        );
    }
}
