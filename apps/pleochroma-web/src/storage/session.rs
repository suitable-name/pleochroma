//! `sessionStorage`: same-tab reload survival.
//!
//! It holds the autosaved current design (the reload fast path) and the fallback for small
//! keys when `localStorage` is blocked. It is cleared when the tab closes.
//!
//! Failures are swallowed exactly like [`super::local`]'s.

use crate::platform::{Area, small};

/// Reads `key`, or `None` when absent or storage is unavailable.
#[must_use]
pub fn get(key: &str) -> Option<String> {
    small::get(Area::Session, key)
}

/// Writes `value` under `key`; `false` when storage is unavailable or full.
pub fn set(key: &str, value: &str) -> bool {
    small::set(Area::Session, key, value)
}

/// Removes `key` (a missing key or unavailable storage is not an error).
pub fn remove(key: &str) {
    small::remove(Area::Session, key);
}
