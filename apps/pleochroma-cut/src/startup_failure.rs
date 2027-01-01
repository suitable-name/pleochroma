//! Says why the program could not start or had to close: in the log, in the crash log and in a
//! native message, because a release build has no console.

use std::path::{Path, PathBuf};

use crate::crash_log;

/// What the message says: the sentence of the failed stage, the causes, and where the report is.
fn message(error: &anyhow::Error, report: Option<&Path>) -> String {
    let causes: Vec<String> = error.chain().skip(1).map(ToString::to_string).collect();
    let report = report.map_or_else(
        || "No report could be written.".to_owned(),
        |path| format!("Details were written to {}.", path.display()),
    );
    let mut parts = vec![error.to_string()];
    if !causes.is_empty() {
        parts.push(causes.join("\n"));
    }
    parts.push(report);
    parts.join("\n\n")
}

/// Logs `error`, writes it to the crash log and shows it in a native message.
///
/// The message blocks the main thread on purpose: there is no event loop any more.
pub fn tell(error: &anyhow::Error) {
    tracing::error!("{error:#}");
    tell_with(error, crash_log::append, |text| {
        // For a start from a terminal.
        eprintln!("{text}");
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Pleochroma Cut")
            .set_description(text)
            .show();
    });
}

/// [`tell`] with the writer of the report and the way the text is shown.
fn tell_with(
    error: &anyhow::Error,
    record: impl FnOnce(&str) -> Option<PathBuf>,
    show: impl FnOnce(&str),
) {
    let report = record(&format!("{error:?}"));
    show(&message(error, report.as_deref()));
}

#[cfg(test)]
mod tests {
    use super::{message, tell_with};
    use std::path::{Path, PathBuf};

    const STAGE: &str = "Pleochroma Cut could not start. The main window could not be shown.";

    #[test]
    fn a_failed_start_is_recorded_and_shown_with_its_reason() {
        let error = anyhow::anyhow!("no adapter")
            .context("the surface was refused")
            .context(STAGE);
        let mut recorded = Vec::new();
        let mut shown = Vec::new();
        tell_with(
            &error,
            |text| {
                recorded.push(text.to_owned());
                Some(PathBuf::from("/logs/pleochroma-cut-panic.log"))
            },
            |text| shown.push(text.to_owned()),
        );
        assert_eq!(recorded.len(), 1);
        assert!(recorded[0].contains("no adapter"), "{}", recorded[0]);
        assert_eq!(
            shown,
            [format!(
                "{STAGE}\n\nthe surface was refused\nno adapter\n\n\
                 Details were written to /logs/pleochroma-cut-panic.log."
            )]
        );
    }

    #[test]
    fn a_failure_without_a_report_or_a_cause_still_says_what_happened() {
        let plain = anyhow::anyhow!("A");
        assert_eq!(message(&plain, None), "A\n\nNo report could be written.");
        assert_eq!(
            message(&anyhow::anyhow!("A").context("B"), None),
            "B\n\nA\n\nNo report could be written."
        );
        assert_eq!(
            message(&plain, Some(Path::new("/x"))),
            "A\n\nDetails were written to /x."
        );
    }
}
