//! The launcher as a program: it hands its guard to what it starts, and refuses to go on when
//! another launcher started it.
#![cfg(unix)]

use std::{os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

/// The variable the launcher sets on the program it starts.
const GUARD: &str = "PLEOCHROMA_CONSOLE_TWIN";

/// A folder of its own under the system's temporary folder, removed when it is dropped.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A second launcher level ends with an error before it starts anything, and the
/// program a first launcher starts carries the guard that makes it so. Fails when the guard is
/// not set on the child or not read at start.
#[test]
fn a_nested_launcher_stops_and_the_program_is_given_the_guard() {
    let folder = Folder(std::env::temp_dir().join(format!(
        "pleochroma-console-launcher-{}",
        std::process::id()
    )));
    std::fs::create_dir_all(&folder.0).expect("the test folder can be made");
    let launcher = folder.0.join("pleochroma-worker-console");
    std::fs::copy(env!("CARGO_BIN_EXE_pleochroma-worker-console"), &launcher)
        .expect("a copy of the launcher");
    let program = folder.0.join("pleochroma-worker");
    std::fs::write(
        &program,
        "#!/bin/sh\necho \"guard=$PLEOCHROMA_CONSOLE_TWIN\"\n",
    )
    .expect("the program beside the launcher");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
        .expect("the program can run");

    let first = Command::new(&launcher)
        .env_remove(GUARD)
        .output()
        .expect("the launcher starts");
    assert!(first.status.success(), "{first:?}");
    assert_eq!(String::from_utf8_lossy(&first.stdout), "guard=1\n");

    let nested = Command::new(&launcher)
        .env(GUARD, "1")
        .output()
        .expect("the launcher starts");
    assert!(!nested.status.success(), "{nested:?}");
    assert!(
        nested.stdout.is_empty(),
        "the program did not run: {nested:?}"
    );
    assert!(
        String::from_utf8_lossy(&nested.stderr).contains("another launcher"),
        "{nested:?}"
    );
}
