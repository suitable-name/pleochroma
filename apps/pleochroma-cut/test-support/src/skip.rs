//! Reports a test that cannot run on this machine.

use std::io::Write as _;

/// Reports a test that cannot run on this machine: `skipped: <test>: <why>`.
///
/// Written to standard error itself: the runner hides what `eprintln!` of a passed test prints.
///
/// # Panics
///
/// When the line cannot be written: a skip nobody hears of would read as a pass.
pub fn report(test: &str, why: &str) {
    let written = writeln!(std::io::stderr(), "{}", line(test, why));
    assert!(written.is_ok(), "the skip of {test} could not be reported");
}

/// The line that [`report`] writes.
fn line(test: &str, why: &str) -> String {
    format!("skipped: {test}: {why}")
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn a_skip_line_names_the_test_and_the_reason() {
        assert_eq!(line("a_test", "no pwsh"), "skipped: a_test: no pwsh");
    }
}
