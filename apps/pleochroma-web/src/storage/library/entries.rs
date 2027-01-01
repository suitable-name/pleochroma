//! The library's entries and their attachments.

use super::{
    COUNTER_ENTRIES, EntryList, StoreResult, StoredDesignRecord, entry_from_value, entry_value,
    files_from_value, files_value, key_value, next_counter, range, with_store,
};
use crate::{
    platform::{self, Mode},
    storage::{
        LocalFuture,
        idb::{STORE_ENTRIES, STORE_FILES, STORE_META, STORE_SIDE, STORE_THUMBS},
        library_record::{
            LibraryEntry, RECORD_VERSION, StoredFiles, design_prefix_bounds, require_design_id,
        },
    },
};
use pleochroma_vault::model::file::AttachedFile;

/// Every entry of the library.
///
/// # Errors
///
/// `IndexedDB` is unavailable or the read failed. An unreadable record is not an error: it
/// is skipped and counted in [`EntryList::unreadable`].
pub fn list_entries() -> LocalFuture<'static, StoreResult<EntryList>> {
    Box::pin(async {
        let values = with_store(|db| async move {
            let tx = db.transaction(&[STORE_ENTRIES], Mode::Read)?;
            let entries = tx.store(STORE_ENTRIES)?;
            Ok(entries.get_all(None).await?)
        })
        .await?;
        let mut list = EntryList {
            entries: Vec::new(),
            unreadable: 0,
        };
        for value in &values {
            match entry_from_value(value) {
                Ok(entry) => list.entries.push(entry),
                Err(_) => list.unreadable += 1,
            }
        }
        Ok(list)
    })
}

/// The attachments of `design_id`, `Ok(None)` when there are none.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the record is unreadable.
pub fn get_files(design_id: &str) -> LocalFuture<'_, StoreResult<Option<StoredFiles>>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        let value = with_store(|db| async move {
            let tx = db.transaction(&[STORE_FILES], Mode::Read)?;
            Ok(tx.store(STORE_FILES)?.get(&key_value(&id)).await?)
        })
        .await?;
        let Some(value) = value else {
            return Ok(None);
        };
        files_from_value(&value).map(Some)
    })
}

/// The entry and its attachments of `design_id`, read in one transaction (what Open and
/// Export need); `Ok(None)` when there is no entry.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or a record is unreadable. An entry
/// without a files record yields empty attachments.
pub fn get_design(design_id: &str) -> LocalFuture<'_, StoreResult<Option<StoredDesignRecord>>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        let (entry_record, files_record) = with_store(|db| async move {
            let tx = db.transaction(&[STORE_ENTRIES, STORE_FILES], Mode::Read)?;
            let key = key_value(&id);
            let entry_reply = tx.store(STORE_ENTRIES)?.get(&key);
            let files_reply = tx.store(STORE_FILES)?.get(&key);
            let entry_record = entry_reply.await?;
            let files_record = files_reply.await?;
            Ok((entry_record, files_record))
        })
        .await?;
        let Some(entry_record) = entry_record else {
            return Ok(None);
        };
        let files = match files_record {
            Some(files_record) => files_from_value(&files_record)?,
            None => Vec::new(),
        };
        Ok(Some(StoredDesignRecord {
            entry: entry_from_value(&entry_record)?,
            files,
        }))
    })
}

/// Writes an entry and its attachments (replacing both under the same design id).
///
/// An entry whose `item.id` is `0` gets the id of the entry it replaces, else the next
/// number of the store's counter. The record version is set; `updated_ms` is kept as the
/// caller set it. Returns the entry as stored. Settling a file against the entry that holds its
/// design is the caller's job (`library_record::plan_import` with `library_record::LocalNames`).
///
/// # Errors
///
/// The design id is not a UUID, `IndexedDB` is unavailable, or the write failed (a
/// [`StoreErrorKind::Quota`](crate::storage::library_record::StoreErrorKind::Quota) error leaves the library as it was and never touches the
/// autosave).
pub fn put_design(
    mut entry: LibraryEntry,
    files: &[AttachedFile],
) -> LocalFuture<'_, StoreResult<LibraryEntry>> {
    Box::pin(async move {
        entry.design_id = require_design_id(&entry.design_id)?;
        entry.version = RECORD_VERSION;
        let files_record = files_value(files);
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_ENTRIES, STORE_FILES, STORE_META], Mode::Write)?;
            let entries = tx.store(STORE_ENTRIES)?;
            let key = key_value(&entry.design_id);
            if entry.item.id == 0 {
                let known = entries
                    .get(&key)
                    .await?
                    .and_then(|existing| entry_from_value(&existing).ok())
                    .map(|stored| stored.item.id)
                    .filter(|id| *id != 0);
                entry.item.id = match known {
                    Some(id) => id,
                    None => next_counter(&tx.store(STORE_META)?, COUNTER_ENTRIES).await?,
                };
            }
            entries.put(entry_value(&entry)?, &key)?;
            tx.store(STORE_FILES)?.put(files_record, &key)?;
            tx.done().await?;
            Ok(entry)
        })
        .await
    })
}

/// Edits one entry in place: `edit` runs on the stored entry and `updated_ms` becomes now.
///
/// To change a field the listing shows (title, shape, ratios), edit `entry.detail` or
/// `entry.item.title` and call `entry.refresh_item()` inside `edit`. Returns the entry as
/// stored, `Ok(None)` when there is none (nothing is written).
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, the record is unreadable, or the write
/// failed.
pub fn update_entry<'a, F>(
    design_id: &'a str,
    edit: F,
) -> LocalFuture<'a, StoreResult<Option<LibraryEntry>>>
where
    F: FnOnce(&mut LibraryEntry) + 'a,
{
    rewrite_entry(design_id, true, edit)
}

/// [`update_entry`] for a mark that is no edit of the design: `updated_ms` stays.
///
/// # Errors
///
/// As [`update_entry`].
pub(super) fn mark_entry<'a, F>(
    design_id: &'a str,
    mark: F,
) -> LocalFuture<'a, StoreResult<Option<LibraryEntry>>>
where
    F: FnOnce(&mut LibraryEntry) + 'a,
{
    rewrite_entry(design_id, false, mark)
}

/// Reads, changes and writes one entry in one transaction; `stamp` sets `updated_ms` to now.
fn rewrite_entry<'a, F>(
    design_id: &'a str,
    stamp: bool,
    edit: F,
) -> LocalFuture<'a, StoreResult<Option<LibraryEntry>>>
where
    F: FnOnce(&mut LibraryEntry) + 'a,
{
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_ENTRIES], Mode::Write)?;
            let entries = tx.store(STORE_ENTRIES)?;
            let key = key_value(&id);
            let Some(record) = entries.get(&key).await? else {
                return Ok(None);
            };
            let mut entry = entry_from_value(&record)?;
            edit(&mut entry);
            if stamp {
                entry.updated_ms = platform::epoch_ms();
            }
            entries.put(entry_value(&entry)?, &key)?;
            tx.done().await?;
            Ok(Some(entry))
        })
        .await
    })
}

/// Deletes a design completely: entry, attachments, thumbnails, variants, cut progress and
/// lighting. Deleting what is not there succeeds.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the transaction failed.
pub fn delete_design(design_id: &str) -> LocalFuture<'_, StoreResult<()>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        with_store(|db| async move {
            let tx = db.transaction(
                &[STORE_ENTRIES, STORE_FILES, STORE_THUMBS, STORE_SIDE],
                Mode::Write,
            )?;
            let key = key_value(&id);
            let bounds = design_prefix_bounds(&id);
            let fence = range(&bounds);
            tx.store(STORE_ENTRIES)?.delete(&key)?;
            tx.store(STORE_FILES)?.delete(&key)?;
            let thumbs = tx.store(STORE_THUMBS)?;
            thumbs.delete(&key)?;
            thumbs.delete_range(&fence)?;
            tx.store(STORE_SIDE)?.delete_range(&fence)?;
            tx.done().await?;
            Ok(())
        })
        .await
    })
}
