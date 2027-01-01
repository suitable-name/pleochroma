//! `localStorage` and `sessionStorage`.
//!
//! Failures (blocked storage, private mode, quota) are swallowed: a read returns `None`,
//! a write returns `false`. Callers decide whether to fall back or to log.

use crate::platform::Area;

fn storage(area: Area) -> Option<web_sys::Storage> {
    let window = web_sys::window()?;
    match area {
        Area::Local => window.local_storage(),
        Area::Session => window.session_storage(),
    }
    .ok()
    .flatten()
}

/// The value stored under `key`.
#[must_use]
pub fn get(area: Area, key: &str) -> Option<String> {
    storage(area)?.get_item(key).ok().flatten()
}

/// Stores `value` under `key`; `false` when the storage is unavailable or full.
pub fn set(area: Area, key: &str, value: &str) -> bool {
    storage(area).is_some_and(|storage| storage.set_item(key, value).is_ok())
}

/// Removes `key` (a missing key or unavailable storage is not an error).
pub fn remove(area: Area, key: &str) {
    if let Some(storage) = storage(area) {
        let _ = storage.remove_item(key);
    }
}

/// Every key of the storage; none when it is unavailable.
#[must_use]
pub fn keys(area: Area) -> Vec<String> {
    let Some(storage) = storage(area) else {
        return Vec::new();
    };
    let Ok(len) = storage.length() else {
        return Vec::new();
    };
    (0..len)
        .filter_map(|index| storage.key(index).ok().flatten())
        .collect()
}
