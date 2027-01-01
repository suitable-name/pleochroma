//! What the open Export dialog has to show.

/// What stands in the open Export dialog.
///
/// `start` is `None` without a button "Start Export", else whether it is enabled.
#[derive(Clone, Copy, Debug)]
pub struct ExportDialogShown {
    /// Whether the dialog draws its title.
    pub title: bool,
    /// The button "Start Export".
    pub start: Option<bool>,
}

/// Why this is not the Export dialog, ready to start; `None` when it is.
#[must_use]
pub fn export_dialog_problem(route: &str, shown: Option<ExportDialogShown>) -> Option<String> {
    let Some(shown) = shown else {
        return Some(format!("{route}: the Export dialog did not open"));
    };
    let problem = match (shown.title, shown.start) {
        (false, _) => "the dialog has no title \"Export High-Resolution Render\"",
        (true, None) => "the dialog has no button \"Start Export\"",
        (true, Some(false)) => "\"Start Export\" is off although nothing runs",
        (true, Some(true)) => return None,
    };
    Some(format!("{route}: {problem}"))
}

#[cfg(test)]
mod tests {
    use super::{ExportDialogShown, export_dialog_problem};

    #[test]
    fn a_dialog_without_its_start_button_is_named() {
        let of = |title, start| Some(ExportDialogShown { title, start });
        let untitled = "toolbar: the dialog has no title \"Export High-Resolution Render\"";
        let cases = [
            (None, Some("toolbar: the Export dialog did not open")),
            (of(false, Some(true)), Some(untitled)),
            (of(true, None), Some("toolbar: the dialog has no button \"Start Export\"")),
            (
                of(true, Some(false)),
                Some("toolbar: \"Start Export\" is off although nothing runs"),
            ),
            (of(true, Some(true)), None),
            (of(false, None), Some(untitled)),
        ];
        for (shown, expected) in cases {
            assert_eq!(
                export_dialog_problem("toolbar", shown).as_deref(),
                expected,
                "{shown:?}"
            );
        }
    }
}
