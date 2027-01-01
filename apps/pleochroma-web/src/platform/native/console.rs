//! The console. Warnings and errors go where the Worker pool's go
//! (`pleochroma_web_core::host::native::console`), so a test reads one list.

use std::cell::RefCell;

use pleochroma_web_core::host::native::console;
pub use pleochroma_web_core::host::native::console::warn;

thread_local! {
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// `console.info`.
pub fn info(text: &str) {
    LINES.with_borrow_mut(|lines| lines.push(text.to_owned()));
}

/// Every warning on this page, oldest first.
#[must_use]
pub fn warnings() -> Vec<String> {
    console::warnings()
}

/// Every info line on this page, oldest first.
#[must_use]
pub fn lines() -> Vec<String> {
    LINES.with_borrow(Clone::clone)
}
