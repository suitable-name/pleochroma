//! Per-stone cutting marks (Cutting Mode): one JSON blob per stone key under
//! `pleochroma.marks.<stone>.v1`, stored through the small-key policy
//! ([`super::small_set`]).
//!
//! This module moves text, and writes any `serde` type as JSON. Cutting Mode's blob is
//! [`keys::StoredMarks`] (step key to fingerprint), read and written through
//! [`load_marks`] and [`save_marks`]. Its stone key comes from [`keys::mark_keys`]: the
//! design id when saved, else a hash of the design's text. The marks stay in this browser.

use super::{keys, small_get, small_remove, small_set};
use pleochroma_web_core::cutting_progress::Slot;
use serde::Serialize;
use std::collections::BTreeMap;

/// The stored marks text of `stone`, or `None` when absent.
#[must_use]
pub fn get(stone: &str) -> Option<String> {
    small_get(&keys::marks_key(stone))
}

/// Stores `json` as the marks of `stone`; `false` when no storage took it.
pub fn set(stone: &str, json: &str) -> bool {
    small_set(&keys::marks_key(stone), json)
}

/// Forgets the marks of `stone`.
pub fn remove(stone: &str) {
    small_remove(&keys::marks_key(stone));
}

/// Stores `value` as JSON; `false` when it does not serialize or no storage took it.
pub fn set_json<T: Serialize>(stone: &str, value: &T) -> bool {
    serde_json::to_string(value).is_ok_and(|json| set(stone, &json))
}

/// The cutting marks stored under `stone`: step key to the fingerprint it was marked at.
/// Stored text that does not parse is left in place and told apart from no entry.
#[must_use]
pub fn load_marks(stone: &str) -> Slot {
    get(stone).map_or(Slot::Absent, |json| {
        serde_json::from_str::<keys::StoredMarks>(&json)
            .map_or(Slot::Unreadable, |stored| Slot::Marks(stored.marks))
    })
}

/// Stores `marks` under `stone`. An empty set is stored as such, so that an older record
/// under the text's hash does not come back. `false` when no storage took the write.
pub fn save_marks(stone: &str, marks: &BTreeMap<String, String>) -> bool {
    set_json(stone, &keys::StoredMarks::new(marks.clone()))
}
