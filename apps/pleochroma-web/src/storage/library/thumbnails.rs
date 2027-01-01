//! The cached thumbnails of the library.

use super::{StoreResult, key_value, thumbnail_from_value, thumbnail_value, with_store};
use crate::{
    platform::{Mode, Value},
    storage::{
        LocalFuture,
        idb::STORE_THUMBS,
        library_record::{Thumbnail, check_thumbnail, require_design_id},
    },
};

/// Caches the thumbnail of a design (replacing the previous one).
///
/// `stamp` is text the page chooses to tell whether the picture is still current (a hash of
/// the design text); read it back with [`get_thumbnails`].
///
/// # Errors
///
/// The id is not a UUID, the PNG is empty, not a PNG or over 256 KiB, `IndexedDB` is
/// unavailable, or the write failed.
pub fn put_thumbnail<'a>(
    design_id: &'a str,
    png: &'a [u8],
    stamp: &'a str,
) -> LocalFuture<'a, StoreResult<()>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        check_thumbnail(png)?;
        write_thumbnail(id, thumbnail_value(png, stamp)).await
    })
}

/// Writes one thumbnail record under `key`.
fn write_thumbnail(key: String, record: Value) -> LocalFuture<'static, StoreResult<()>> {
    Box::pin(async move {
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_THUMBS], Mode::Write)?;
            tx.store(STORE_THUMBS)?.put(record, &key_value(&key))?;
            tx.done().await?;
            Ok(())
        })
        .await
    })
}

/// The cached thumbnails of several designs in one transaction; designs without one are
/// left out. The pairs come back in the order of `design_ids`.
///
/// # Errors
///
/// An id is not a UUID, `IndexedDB` is unavailable, or a record is unreadable.
pub fn get_thumbnails(
    design_ids: &[String],
) -> LocalFuture<'_, StoreResult<Vec<(String, Thumbnail)>>> {
    Box::pin(async move {
        let ids = design_ids
            .iter()
            .map(|id| require_design_id(id))
            .collect::<Result<Vec<_>, _>>()?;
        read_thumbnails(ids).await
    })
}

/// Reads the thumbnail records stored under `keys`.
pub(super) fn read_thumbnails(
    keys: Vec<String>,
) -> LocalFuture<'static, StoreResult<Vec<(String, Thumbnail)>>> {
    Box::pin(async move {
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_THUMBS], Mode::Read)?;
            let thumbs = tx.store(STORE_THUMBS)?;
            let requests: Vec<_> = keys.iter().map(|key| thumbs.get(&key_value(key))).collect();
            let mut found = Vec::new();
            for (key, request) in keys.into_iter().zip(requests) {
                if let Some(record) = request.await? {
                    found.push((key, thumbnail_from_value(&record)?));
                }
            }
            Ok(found)
        })
        .await
    })
}

/// Removes the cached thumbnail of a design (a missing one is fine).
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the transaction failed.
pub fn delete_thumbnail(design_id: &str) -> LocalFuture<'_, StoreResult<()>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        delete_key(STORE_THUMBS, id).await
    })
}

/// Deletes one key of one store.
pub(super) fn delete_key(
    store_name: &'static str,
    key: String,
) -> LocalFuture<'static, StoreResult<()>> {
    Box::pin(async move {
        with_store(|db| async move {
            let tx = db.transaction(&[store_name], Mode::Write)?;
            tx.store(store_name)?.delete(&key_value(&key))?;
            tx.done().await?;
            Ok(())
        })
        .await
    })
}
