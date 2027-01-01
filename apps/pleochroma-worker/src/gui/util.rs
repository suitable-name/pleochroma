//! Small helpers the window and its pages share.
//!
//! - [`text`]: relative times, spans, grouped digits, byte sizes and percentages.
//! - [`rows`]: one keyed `sync_rows` for every row model.
//! - [`action`]: the action runner whose answer names its target and coordinator.
//! - [`clipboard`]: the clipboard holder (and the secret copy that skips the history).
//! - [`clipboard_thread`]: the clipboard on a thread of its own, so a handler never waits for it.
//! - [`code_life`]: the life of a one-time code a dialog shows (the three code dialogs share it).
//! - [`shown`]: which coordinator a page showed last, to notice a switch.
//! - [`timer`]: the page refresh timers.
//! - [`window_worker`]: a helper thread a window owns; it ends and is joined with the window.

pub mod action;
pub mod claims;
pub mod clipboard;
pub mod clipboard_thread;
pub mod code_life;
pub mod ring;
pub mod rows;
pub mod shown;
pub mod text;
pub mod timer;
pub mod window_worker;
pub mod work;
pub mod write_queue;

pub use clipboard::copy_secret;

// The one lock helper of the worker (`blocks::lock`); the window reaches it through here.
pub use crate::blocks::lock::lock;

use crate::blocks::thread_start::{SystemThreads, ThreadStarter};
use std::{path::Path, time::Duration};

/// The program that opens a file or folder with the system's choice of application on this
/// platform; the one definition the folder buttons and the Tools page share.
#[must_use]
pub fn opener() -> &'static str {
    opener_of(std::env::consts::OS)
}

/// [`opener`] of the system `os` (as [`std::env::consts::OS`] names it).
fn opener_of(os: &str) -> &'static str {
    match os {
        "windows" => "explorer",
        "macos" => "open",
        _ => "xdg-open",
    }
}

/// Opens `dir` in the system's file manager, creating it first when it is missing.
///
/// Never blocks the caller: the file manager is started and waited for on a thread of its own,
/// and a failure is logged. Only for a folder on this computer; a page showing a remote
/// coordinator must not call it with that coordinator's paths.
pub fn open_folder(dir: &Path) {
    open_folder_with(&SystemThreads, opener(), dir);
}

/// [`open_folder`] with the thread start and the program given.
fn open_folder_with<S: ThreadStarter>(starter: &S, program: &'static str, dir: &Path) {
    let dir = dir.to_path_buf();
    let spawned = starter.start("open-folder", move || {
        // The folder may be on a network share: it is made here, not on the caller.
        let _ = std::fs::create_dir_all(&dir);
        // `explorer` answers with a non-zero status even when it worked, so only a
        // failure to start the program is reported.
        if let Err(e) = std::process::Command::new(program).arg(&dir).status() {
            tracing::warn!("could not open {}: {e}", dir.display());
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("could not start the folder opener: {e}");
    }
}

/// `m:ss`, rounded up to whole seconds.
#[must_use]
pub fn clock_text(remaining: Duration) -> String {
    let secs = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// The link with its code replaced by dots, for the screen. The addresses stay visible.
#[must_use]
pub fn mask_link(link: &str) -> String {
    link.find("&t=").map_or_else(
        || "pleochroma://pair?\u{2026}".to_owned(),
        |at| {
            format!(
                "{}&t=\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}",
                &link[..at]
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folder is made on the helper thread, never on the caller. Fails
    /// when `create_dir_all` moves back before the thread start: a refused start would still
    /// leave the folder behind.
    #[test]
    fn open_folder_makes_the_folder_on_its_own_thread_only() {
        use crate::{
            blocks::thread_start::{InlineThreads, RefusingThreads},
            test_support::TempDir,
        };
        let dir = TempDir::new("open-folder");
        let target = dir.join("made-by-the-opener");
        open_folder_with(
            &RefusingThreads::always(),
            "pleochroma-no-such-opener",
            &target,
        );
        assert!(
            !target.exists(),
            "the folder was made on the caller's thread"
        );
        // The control: the job that the thread runs makes the folder.
        open_folder_with(&InlineThreads, "pleochroma-no-such-opener", &target);
        assert!(target.is_dir(), "the job did not make the folder");
    }

    /// The opener is named once here; the Tools page defines none of its own and the
    /// program is the platform's.
    #[test]
    fn the_opener_has_one_definition_and_names_the_platform_program() {
        for (os, program) in [
            ("windows", "explorer"),
            ("macos", "open"),
            ("linux", "xdg-open"),
        ] {
            assert_eq!(opener_of(os), program, "{os}");
        }
        assert_eq!(opener(), opener_of(std::env::consts::OS));
        let own = format!("fn {}()", "opener");
        for (name, source) in [
            ("tools.rs", include_str!("pages/tools.rs")),
            ("tools_output.rs", include_str!("pages/tools_output.rs")),
        ] {
            assert!(!source.contains(&own), "{name} defines its own opener");
        }
    }

    /// The one home of the clock text (the pages no longer test it each). Fails if the
    /// rounding goes down instead of up, or the seconds lose their leading zero.
    #[test]
    fn the_clock_rounds_up_to_whole_seconds() {
        assert_eq!(clock_text(Duration::ZERO), "0:00");
        assert_eq!(clock_text(Duration::from_millis(1)), "0:01");
        assert_eq!(clock_text(Duration::from_secs(9)), "0:09");
        assert_eq!(clock_text(Duration::from_millis(59_001)), "1:00");
        assert_eq!(clock_text(Duration::from_secs(600)), "10:00");
        assert_eq!(clock_text(Duration::from_secs(3_725)), "62:05");
    }

    /// The one home of the link mask. Fails if the code stays visible, the address is
    /// masked, or a text with no code field is passed through whole.
    #[test]
    fn a_masked_link_keeps_its_address_and_hides_its_code() {
        let link = "pleochroma://pair?v=1&r=admin&n=Garage&a=192.168.1.2:7878&e=7879&t=GW1-SECRET";
        let masked = mask_link(link);
        assert!(
            !masked.contains("GW1-") && !masked.contains("SECRET"),
            "{masked}"
        );
        assert!(masked.contains("192.168.1.2:7878"), "{masked}");
        assert!(masked.ends_with("&t=\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}"));
        assert_eq!(
            mask_link("GW1-SECRET only"),
            "pleochroma://pair?\u{2026}",
            "text with no code field shows no part of itself"
        );
    }
}
