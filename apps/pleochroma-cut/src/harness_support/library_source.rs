//! The library source of the main window built last, so a scenario can browse a remote
//! library without one that answers the probe.

use crate::bridge::library::source::LibrarySource;
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, Weak},
};

thread_local! {
    /// The source of the main window built last (UI thread only), held weakly so that
    /// remembering it keeps nothing alive.
    static SOURCE: RefCell<Weak<Mutex<LibrarySource>>> = const { RefCell::new(Weak::new()) };
}

/// Called by `gui::build_main_window` where the source is made.
pub fn register_library_source(source: &Arc<Mutex<LibrarySource>>) {
    SOURCE.with(|cell| *cell.borrow_mut() = Arc::downgrade(source));
}

/// The source of the main window built last, while it lives.
pub(super) fn registered_source() -> Option<Arc<Mutex<LibrarySource>>> {
    SOURCE.with(|cell| cell.borrow().upgrade())
}

/// Browses the library of the coordinator at `address` in `ui`, without the probe.
///
/// Returns `false` when no window's library source is registered. UI thread only.
#[must_use]
pub fn browse_remote_library(ui: &crate::MainWindow, address: &str) -> bool {
    let Some(source) = SOURCE.with(|cell| cell.borrow().upgrade()) else {
        return false;
    };
    crate::gui::harness_browse_remote_library(ui, &source, address);
    true
}
