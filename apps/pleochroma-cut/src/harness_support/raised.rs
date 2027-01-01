//! Which windows the app brought in front, for the UI harness.

use std::sync::{Mutex, PoisonError};

static RAISED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Notes a window brought forward by the name of its type, without the module path.
pub fn note_raised(type_name: &str) {
    let name = type_name.rsplit("::").next().unwrap_or(type_name);
    RAISED.lock().unwrap_or_else(PoisonError::into_inner).push(name.to_owned());
}

/// The type names of every window brought forward so far, oldest first.
#[must_use]
pub fn raised_windows() -> Vec<String> {
    RAISED.lock().unwrap_or_else(PoisonError::into_inner).clone()
}
