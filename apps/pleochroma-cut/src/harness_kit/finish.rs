//! The end of a harness run: the check of the allow list and the exit code.

use crate::harness_effects::allow_use::{run_succeeds, unneeded_entries};
use std::process::ExitCode;
use uiprobe::report::Report;

/// Adds a finding for each entry of `allow` that excused nothing and gives the run's exit code.
///
/// The report files are written again only when such a finding was added.
#[must_use = "return the exit code from `main`, otherwise the findings do not fail the run"]
pub fn finish_run(mut report: Report, allow: &[(&str, &str)]) -> ExitCode {
    let unneeded = unneeded_entries(&report.render_json(), allow);
    if !unneeded.is_empty() {
        for sentence in unneeded {
            report.add_simple("-", "coverage", sentence);
        }
        report.finish();
    }
    let allowed = std::env::var_os("UIPROBE_ALLOW_FAIL").is_some();
    if !run_succeeds(report.len(), allowed) {
        return ExitCode::FAILURE;
    }
    if !report.is_empty() {
        println!(
            "uiprobe: {} finding(s) allowed by UIPROBE_ALLOW_FAIL, exit code 0",
            report.len()
        );
    }
    ExitCode::SUCCESS
}
