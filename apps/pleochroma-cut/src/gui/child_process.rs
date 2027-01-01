//! Starting the console programs the app uses.
//!
//! Use [`console_command`] for a program that reads and writes text and has no window of its
//! own. The app has no console, so Windows would open one for each such program.

use std::{ffi::OsStr, process::Command};

/// The Windows process creation flag that starts a console program without opening a console
/// window over the app.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The command for `program`, a console program that must not open a console window on Windows.
pub(in crate::gui) fn console_command(program: impl AsRef<OsStr>) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let mut command = Command::new(program);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    Command::new(program)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn a_console_command_runs_its_program() {
        let this = std::env::current_exe().expect("this test program");
        let output = console_command(this)
            .args(["--list", "--format", "terse"])
            .output()
            .expect("the program runs");
        assert!(output.status.success());
        let listed = String::from_utf8_lossy(&output.stdout);
        assert!(
            listed.contains("a_console_command_runs_its_program: test"),
            "{listed}"
        );

        let missing = console_command("pleochroma-no-such-program")
            .output()
            .expect_err("there is no such program");
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }
}
