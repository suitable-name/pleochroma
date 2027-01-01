//! Finds PowerShell for the tests that run a script of the app.

use std::{path::PathBuf, process::Command};

/// The absolute path of a working `pwsh`, so that a test can start it with an empty `PATH`.
///
/// No working `pwsh` on `PATH` is a reported skip and `None`.
///
/// # Panics
///
/// Panics when no working `pwsh` is found and `PLEOCHROMA_REQUIRE_PWSH` is set.
pub fn pwsh() -> Option<PathBuf> {
    let found = Command::new("pwsh")
        .args(["-NoProfile", "-Command", "(Get-Process -Id $PID).Path"])
        .output()
        .ok()
        .filter(|probe| probe.status.success())
        .map(|probe| String::from_utf8_lossy(&probe.stdout).trim().to_owned())
        .filter(|path| !path.is_empty());
    if found.is_none() {
        assert!(
            std::env::var_os("PLEOCHROMA_REQUIRE_PWSH").is_none(),
            "PLEOCHROMA_REQUIRE_PWSH is set but no working pwsh was found"
        );
        // The runner names the thread after the test.
        crate::skip::report(
            std::thread::current()
                .name()
                .unwrap_or("a PowerShell test"),
            "no working pwsh on PATH",
        );
    }
    found.map(PathBuf::from)
}
