//! Runs an example's program entry as a real process, from that example's own test binary.
//!
//! A test starts its test binary again, filtered to one entry test, with a scenario in the
//! child's environment. The entry test reads it with [`scenario`], runs the program entry and
//! ends the process with the entry's exit status, so the parent sees the status and the two
//! output streams the program really produced.

use std::{io, path::Path, process::Command};

/// The environment variable that carries the scenario to the child.
const SCENARIO: &str = "PLEOCHROMA_EXAMPLE_SCENARIO";

/// What a child run produced.
#[derive(Debug)]
pub struct ChildRun {
    /// The exit status, `None` when a signal ended the process.
    pub status: Option<i32>,
    /// The standard output, the test harness's opening lines included.
    pub stdout: String,
    /// The standard error.
    pub stderr: String,
}

/// The scenario of this process when it is a child started by [`run`].
#[must_use]
pub fn scenario() -> Option<String> {
    std::env::var(SCENARIO).ok()
}

/// Starts the current test binary on the test `entry_test` (its full name) with `scenario`, in
/// `directory` when given.
///
/// # Errors
///
/// The failure to find or start the test binary.
pub fn run(entry_test: &str, scenario: &str, directory: Option<&Path>) -> io::Result<ChildRun> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args([entry_test, "--exact", "--nocapture", "--test-threads=1"])
        .env(SCENARIO, scenario);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let output = command.output()?;
    Ok(ChildRun {
        status: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}
