//! The coordinator window's pages and dialogs. Each module exposes
//! `wire(window: &AppWindow, backend: &ActiveBackend)`, called once by `gui::app`.

use crate::gui::{
    app::{AppWindow, ShellState},
    util::timer,
};
use slint::ComponentHandle;
use std::rc::Rc;

/// The ids of the pages that take their snapshot from the one status feed.
pub const OVERVIEW: &str = "overview";
/// The Devices page.
pub const DEVICES: &str = "devices";
/// The Jobs page.
pub const JOBS: &str = "jobs";
/// The Library page.
pub const LIBRARY: &str = "library";
/// The Log page.
pub const LOG: &str = "log";
/// The Render computers page.
pub const RENDER: &str = "render";
/// The Settings page.
pub const SETTINGS: &str = "settings";
/// The Help another coordinator page.
pub const WORKER_MODE: &str = "worker_mode";
/// The Tools page.
pub const TOOLS: &str = "tools";

/// The feed id of the page with number `page` in `ShellState.page`; `None` for a page that
/// does not take part in the feed (it keeps its own refresh).
#[must_use]
pub const fn feed_page(page: i32) -> Option<&'static str> {
    match page {
        0 => Some(OVERVIEW),
        1 => Some(DEVICES),
        2 => Some(RENDER),
        3 => Some(JOBS),
        4 => Some(LIBRARY),
        5 => Some(SETTINGS),
        6 => Some(LOG),
        7 => Some(WORKER_MODE),
        8 => Some(TOOLS),
        _ => None,
    }
}

/// Tells the status feed which page is shown, by reading `ShellState.page` when a tick is
/// planned: a hidden page is never handed a snapshot.
pub fn wire_page_source(window: &AppWindow) {
    let weak = window.as_weak();
    timer::set_page_source(Rc::new(move || {
        weak.upgrade()
            .and_then(|window| feed_page(window.global::<ShellState>().get_page()))
    }));
}

pub mod devices;
pub mod jobs;
pub mod library;
pub mod log;
pub mod overview;
pub mod pair;
pub mod picker;
pub mod render;
pub mod render_add;
pub mod render_rows;
pub mod restart_note;
pub mod settings;
pub mod settings_backup;
mod settings_fields;
pub mod settings_network;
pub mod settings_remote_admin;
#[cfg(test)]
mod shared_once_tests;
pub mod tools;
mod tools_command;
mod tools_output;
pub mod wizard;
pub mod wizard_setup;
mod worker_claim;
mod worker_join;
pub mod worker_mode;
mod worker_support;

#[cfg(test)]
mod tests {
    use super::*;

    /// Every page that refreshes from the status feed has its own id, so a hidden one
    /// is never handed a snapshot.
    #[test]
    fn each_feed_page_has_its_own_id() {
        let ids: Vec<_> = (0..9).filter_map(feed_page).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(ids.len(), 9);
        assert_eq!(sorted.len(), 9);
        assert_eq!(feed_page(9), None);
        assert_eq!(feed_page(5), Some(SETTINGS));
        assert_eq!(feed_page(8), Some(TOOLS));
    }

    /// The source of every page and dialog driver that shows rows, runs actions or uses the
    /// clipboard.
    const SOURCES: [(&str, &str); 14] = [
        ("devices.rs", include_str!("devices.rs")),
        ("jobs.rs", include_str!("jobs.rs")),
        ("library.rs", include_str!("library.rs")),
        ("log.rs", include_str!("log.rs")),
        ("overview.rs", include_str!("overview.rs")),
        ("pair.rs", include_str!("pair.rs")),
        ("pair/answers.rs", include_str!("pair/answers.rs")),
        ("render.rs", include_str!("render.rs")),
        ("render_add.rs", include_str!("render_add.rs")),
        ("settings.rs", include_str!("settings.rs")),
        (
            "settings_remote_admin.rs",
            include_str!("settings_remote_admin.rs"),
        ),
        ("tools.rs", include_str!("tools.rs")),
        ("wizard.rs", include_str!("wizard.rs")),
        ("worker_mode.rs", include_str!("worker_mode.rs")),
    ];

    fn source(name: &str) -> &'static str {
        SOURCES
            .iter()
            .find(|(file, _)| *file == name)
            .map_or("", |(_, text)| *text)
    }

    /// `sync_rows` and the action runner exist once, in `gui/util`. Fails when a
    /// page defines its own again or stops using the shared one.
    #[test]
    fn rows_and_actions_have_one_shared_implementation() {
        for (file, text) in SOURCES {
            assert!(
                !text.contains("fn sync_rows"),
                "{file} has its own sync_rows"
            );
            assert!(!text.contains("fn run_action"), "{file} has its own runner");
        }
        for file in ["devices.rs", "jobs.rs"] {
            assert!(source(file).contains("run_action("), "{file}");
            assert!(source(file).contains("sync_rows("), "{file}");
        }
        assert!(source("overview.rs").contains("sync_rows("));
    }

    /// Every page copies and reads through the one holder on the clipboard thread.
    /// Fails when a page opens a clipboard or holder of its own, or starts a clipboard tool.
    #[test]
    fn every_page_uses_the_one_clipboard_holder() {
        for (file, text) in SOURCES {
            for own in [
                "arboard::Clipboard::new",
                "ClipboardHolder::",
                "xclip",
                "wl-copy",
                "pbcopy",
            ] {
                assert!(!text.contains(own), "{file} uses {own}");
            }
        }
        for file in ["devices.rs", "log.rs", "tools.rs"] {
            assert!(
                source(file).contains("clipboard_thread::copy_text("),
                "{file}"
            );
        }
    }

    /// The wizard's tests make their folders with the unique `TempDir`. Fails when a
    /// fixed name below the system's temp folder comes back.
    #[test]
    fn the_wizard_tests_use_unique_temp_folders() {
        for text in [source("wizard.rs"), include_str!("wizard_setup/tests.rs")] {
            assert!(text.contains("TempDir::new("), "no temp folder found");
            assert!(
                !text.contains(concat!("env::temp", "_dir")),
                "a shared temp path"
            );
        }
    }
}
