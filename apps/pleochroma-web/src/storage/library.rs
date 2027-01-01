//! The browser design library: the async `IndexedDB` store behind it.
//!
//! The pure record shapes, keys, error classes and the import plan live in
//! [`super::library_record`] (native-testable); this module moves them in and out of the
//! stores that [`super::idb`] creates.
//!
//! # Layout
//!
//! | store | key | value |
//! |---|---|---|
//! | `entries` | design id | `{ design_id, url, updated_ms, summary: <LibraryEntry JSON> }` |
//! | `files` | design id | `{ attachments: [{ name, url, content: Uint8Array }] }` |
//! | `thumbs` | design id, or a variant key | `{ png: Uint8Array, stamp: string }` |
//! | `side` | `<design id>/variant/<id>`, `/cut`, `/lighting`, `/planner` | `{ design_id, kind, json }` |
//! | `side` | `lighting-hdr/<sha>` | the raw `.hdr` map bytes, once per hash |
//! | `meta` | counter name | the counter as a decimal string |
//!
//! A listing reads `entries` only: attachment bytes and thumbnails are separate records so
//! a library of hundreds of designs lists without loading a byte of design text. Side data is
//! keyed by the design id whether or not the design has an entry, like the desktop vault's
//! side tables (a design opened from disk can have variants).
//!
//! # Async shape
//!
//! Every call is asynchronous (a function returning a boxed [`LocalFuture`], `update_entry`,
//! or a callback run from `spawn_local` as the planner's functions do), opens the database
//! for the call and closes it again, and resolves when its transaction has completed. All of
//! them return `Result<_, StoreError>`. None shows anything to the user, and none touches the
//! autosave record. A read-modify-write (a counter, a tag edit, a mark) runs inside one
//! `readwrite` transaction. Its chained requests need that transaction to stay active across
//! the microtask that resumes each `.await`.

mod entries;
mod planner;
mod progress;
mod thumbnails;
mod variants;

use super::{
    LocalFuture,
    library_record::{
        LibraryEntry, SideKind, StorageEstimate, StoreError, StoreErrorKind, StoredFiles,
        Thumbnail, side_key,
    },
};
use crate::platform::{
    Key, KeyRange, NO_STORAGE_MANAGER, Value,
    db::{self, Db, Store},
    quota,
};
pub use entries::{delete_design, get_design, get_files, list_entries, put_design, update_entry};
pub use planner::{
    load_planner_measures, planner_measures, set_planner_excluded, store_planner_measures,
};
use pleochroma_vault::model::file::AttachedFile;
pub use progress::{
    clear_design_lighting, design_lighting, lighting_hdr, set_design_lighting, set_lighting_hdr,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{future::Future, rc::Rc};
pub use thumbnails::{delete_thumbnail, get_thumbnails, put_thumbnail};
pub use variants::{
    delete_variant, list_variants, load_variant, rename_variant, save_variant, set_variant_note,
    variant_thumbnail,
};

/// The counter that numbers entries (`LibraryEntry::item.id`).
const COUNTER_ENTRIES: &str = "entries";
/// The counter that numbers variants.
const COUNTER_VARIANTS: &str = "variants";

/// The result of a store call.
pub type StoreResult<T> = Result<T, StoreError>;

/// What [`list_entries`] read.
#[derive(Debug, Clone)]
pub struct EntryList {
    /// Every readable entry, in key (design id) order; sort them for display.
    pub entries: Vec<LibraryEntry>,
    /// Records that could not be read back in this build's shape (skipped, not deleted).
    pub unreadable: usize,
}

/// A design's entry with its attachments, read together.
#[derive(Debug, Clone)]
pub struct StoredDesignRecord {
    /// The summary record.
    pub entry: LibraryEntry,
    /// The attachments (the design file among them).
    pub files: StoredFiles,
}

// ---------------------------------------------------------------------------------------
// Database plumbing
// ---------------------------------------------------------------------------------------

/// Opens the database, runs `work`, closes the database.
pub(super) fn with_store<'a, T, F, Fut>(work: F) -> LocalFuture<'a, StoreResult<T>>
where
    T: 'a,
    F: FnOnce(Rc<Db>) -> Fut + 'a,
    Fut: Future<Output = StoreResult<T>> + 'a,
{
    Box::pin(async move {
        let db = Rc::new(db::open().await?);
        let outcome = work(Rc::clone(&db)).await;
        db.close();
        outcome
    })
}

/// A string field.
fn field_string(record: &Value, key: &str) -> Option<String> {
    record.field(key)?.as_text().map(str::to_owned)
}

/// A byte-array field.
fn field_bytes(record: &Value, key: &str) -> Option<Vec<u8>> {
    record.field(key)?.as_bytes().map(<[u8]>::to_vec)
}

/// A record of `fields`.
fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Record(
        fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

/// A string value.
fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

/// The key of a string.
fn key_value(key: &str) -> Key {
    Key::Text(key.to_owned())
}

/// A key range over `[low, high)`.
fn range(bounds: &(String, String)) -> KeyRange {
    KeyRange {
        lower: Some(key_value(&bounds.0)),
        lower_open: false,
        upper: Some(key_value(&bounds.1)),
        upper_open: true,
    }
}

/// The next number of a counter, written in the same transaction.
pub(super) fn next_counter<'a>(
    meta: &'a Store,
    name: &'a str,
) -> LocalFuture<'a, StoreResult<i64>> {
    Box::pin(async move {
        let current = meta
            .get(&key_value(name))
            .await?
            .and_then(|value| value.as_text().and_then(|text| text.parse::<i64>().ok()))
            .unwrap_or(0);
        let next = current.saturating_add(1);
        meta.put(Value::Text(next.to_string()), &key_value(name))?;
        Ok(next)
    })
}

// ---------------------------------------------------------------------------------------
// Record <-> stored value
// ---------------------------------------------------------------------------------------

/// The `entries` record of `entry`.
fn entry_value(entry: &LibraryEntry) -> StoreResult<Value> {
    let json = serde_json::to_string(entry).map_err(|e| StoreError::invalid(e.to_string()))?;
    Ok(record([
        ("design_id", text(&entry.design_id)),
        ("url", text(&entry.item.url)),
        ("updated_ms", Value::Number(entry.updated_ms)),
        ("summary", Value::Text(json)),
    ]))
}

/// The entry in an `entries` record.
fn entry_from_value(value: &Value) -> StoreResult<LibraryEntry> {
    let json = field_string(value, "summary")
        .ok_or_else(|| StoreError::corrupt("an entry record has no summary"))?;
    serde_json::from_str(&json)
        .map_err(|e| StoreError::corrupt(format!("an entry record is unreadable: {e}")))
}

/// The `files` record of `files`.
fn files_value(files: &[AttachedFile]) -> Value {
    let attachments = files
        .iter()
        .map(|file| {
            record([
                ("name", text(&file.name)),
                ("url", text(&file.url)),
                ("content", Value::Bytes(file.content.clone())),
            ])
        })
        .collect();
    record([("attachments", Value::List(attachments))])
}

/// The attachments in a `files` record.
fn files_from_value(value: &Value) -> StoreResult<StoredFiles> {
    let Some(Value::List(attachments)) = value.field("attachments") else {
        return Err(StoreError::corrupt("a files record has no attachments"));
    };
    attachments
        .iter()
        .map(|item| {
            Ok(AttachedFile {
                name: field_string(item, "name")
                    .ok_or_else(|| StoreError::corrupt("an attachment has no name"))?,
                url: field_string(item, "url").unwrap_or_default(),
                content: field_bytes(item, "content")
                    .ok_or_else(|| StoreError::corrupt("an attachment has no bytes"))?,
            })
        })
        .collect()
}

/// A thumbnail record.
fn thumbnail_value(png: &[u8], stamp: &str) -> Value {
    record([("png", Value::Bytes(png.to_vec())), ("stamp", text(stamp))])
}

/// The thumbnail in a record.
fn thumbnail_from_value(value: &Value) -> StoreResult<Thumbnail> {
    Ok(Thumbnail {
        png: field_bytes(value, "png")
            .ok_or_else(|| StoreError::corrupt("a preview image has no bytes"))?,
        stamp: field_string(value, "stamp").unwrap_or_default(),
    })
}

/// A side-data record holding `value` as JSON.
fn side_value<T: Serialize>(design_id: &str, kind: SideKind, value: &T) -> StoreResult<Value> {
    let json = serde_json::to_string(value).map_err(|e| StoreError::invalid(e.to_string()))?;
    Ok(record([
        ("design_id", text(design_id)),
        ("kind", text(kind.name())),
        ("json", Value::Text(json)),
    ]))
}

/// The value in a side-data record.
fn side_from_value<T: DeserializeOwned>(record: &Value) -> StoreResult<T> {
    let json = field_string(record, "json")
        .ok_or_else(|| StoreError::corrupt("a side record has no json"))?;
    serde_json::from_str(&json)
        .map_err(|e| StoreError::corrupt(format!("a side record is unreadable: {e}")))
}

/// Reads one side record; `None` when absent.
fn side_get<'a, T: DeserializeOwned + 'a>(
    side: &'a Store,
    key: &'a str,
) -> LocalFuture<'a, StoreResult<Option<T>>> {
    Box::pin(async move {
        let Some(record) = side.get(&key_value(key)).await? else {
            return Ok(None);
        };
        side_from_value(&record).map(Some)
    })
}

/// Queues a write of one side record.
fn side_put<T: Serialize>(
    side: &Store,
    design_id: &str,
    kind: SideKind,
    sub: Option<i64>,
    value: &T,
) -> StoreResult<()> {
    side.put(
        side_value(design_id, kind, value)?,
        &key_value(&side_key(design_id, kind, sub)),
    )
    .map_err(StoreError::from)
}

// ---------------------------------------------------------------------------------------
// Availability, quota, persistence
// ---------------------------------------------------------------------------------------

/// Opens and closes the database once: the library's "is this browser able to keep one".
///
/// # Errors
///
/// `IndexedDB` is missing or blocked (the library screen then says so and hides itself),
/// or the upgrade is blocked by another tab.
pub fn probe() -> LocalFuture<'static, StoreResult<()>> {
    with_store(|_db| async { Ok(()) })
}

/// The failure of a quota call: a browser without a `StorageManager` cannot keep a library.
fn quota_error(text: String) -> StoreError {
    if text == NO_STORAGE_MANAGER {
        StoreError::new(StoreErrorKind::Unavailable, text)
    } else {
        StoreError::from(text)
    }
}

/// Asks the browser to keep this site's data (`navigator.storage.persist()`).
///
/// Returns whether the browser granted it. Call it when the first design is saved to the
/// library, not at page load: some browsers grant it only after user interaction.
///
/// # Errors
///
/// The browser has no `StorageManager` or the request failed.
pub fn request_persistence() -> LocalFuture<'static, StoreResult<bool>> {
    Box::pin(async { quota::persist().await.map_err(quota_error) })
}

/// What the browser reports for this site's storage (`navigator.storage.estimate()`).
///
/// # Errors
///
/// The browser has no `StorageManager` or the request failed.
pub fn storage_estimate() -> LocalFuture<'static, StoreResult<StorageEstimate>> {
    Box::pin(async { quota::estimate().await.map_err(quota_error) })
}
