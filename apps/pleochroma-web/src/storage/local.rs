//! `localStorage` for small string keys: settings, guide state, cutting marks, GPU
//! admission records.
//!
//! The store is shared by every tab of the origin and kept across restarts.
//!
//! Failures (blocked storage, private mode, quota) are swallowed: a read returns `None`,
//! a write returns `false`. Callers decide whether to fall back (see [`super::small_get`])
//! or to log.

use crate::platform::{Area, small};

/// Reads `key`, or `None` when absent or storage is unavailable.
#[must_use]
pub fn get(key: &str) -> Option<String> {
    small::get(Area::Local, key)
}

/// Writes `value` under `key`; `false` when storage is unavailable or full.
pub fn set(key: &str, value: &str) -> bool {
    small::set(Area::Local, key, value)
}

/// Removes `key` (a missing key or unavailable storage is not an error).
pub fn remove(key: &str) {
    small::remove(Area::Local, key);
}
