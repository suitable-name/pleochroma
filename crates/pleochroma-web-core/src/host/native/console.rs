//! What the pool wrote to the browser console, kept for the thread.

use std::cell::RefCell;

thread_local! {
    static WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static ERRORS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// `console.warn`.
pub fn warn(text: &str) {
    WARNINGS.with_borrow_mut(|lines| lines.push(text.to_owned()));
}

/// `console.error`.
pub fn error(text: &str) {
    ERRORS.with_borrow_mut(|lines| lines.push(text.to_owned()));
}

/// Every warning written on this thread, oldest first.
#[must_use]
pub fn warnings() -> Vec<String> {
    WARNINGS.with_borrow(Clone::clone)
}

/// Every error written on this thread, oldest first.
#[must_use]
pub fn errors() -> Vec<String> {
    ERRORS.with_borrow(Clone::clone)
}
