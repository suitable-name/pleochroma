//! The saved variants of a design.

use super::{
    COUNTER_VARIANTS, StoreResult, key_value, next_counter, range, side_from_value, side_get,
    side_put, thumbnail_value, thumbnails::read_thumbnails, with_store,
};
use crate::{
    platform::Mode,
    storage::{
        LocalFuture,
        idb::{STORE_META, STORE_SIDE, STORE_THUMBS},
        library_record::{
            SideKind, StoreError, VariantRecord, check_thumbnail, clean_note, require_design_id,
            side_key, variant_prefix_bounds, variant_summaries, variant_thumbnail_key,
        },
    },
};
use pleochroma_vault::model::design_variant::{DesignVariant, NewVariant, VariantSummary};

/// Saves a variant of a design and returns its list row.
///
/// The design need not have an entry. The parent, when given, must be a variant of the same
/// design. A thumbnail is cached beside it when `new.thumbnail_png` is non-empty.
///
/// # Errors
///
/// The id is not a UUID, the name or design text is blank, the parent does not exist, the
/// thumbnail is not an acceptable PNG, `IndexedDB` is unavailable, or the write failed.
pub fn save_variant<'a>(
    design_id: &'a str,
    new: &'a NewVariant<'_>,
) -> LocalFuture<'a, StoreResult<VariantSummary>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        let thumbnail = new.thumbnail_png.filter(|png| !png.is_empty());
        if let Some(png) = thumbnail {
            check_thumbnail(png)?;
        }
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE, STORE_THUMBS, STORE_META], Mode::Write)?;
            let side = tx.store(STORE_SIDE)?;
            if let Some(parent) = new.parent_variant_id {
                let parent_key = side_key(&id, SideKind::Variant, Some(parent));
                if side_get::<VariantRecord>(&side, &parent_key)
                    .await?
                    .is_none()
                {
                    return Err(StoreError::invalid(
                        "the parent variant does not belong to this design",
                    ));
                }
            }
            let variant_id = next_counter(&tx.store(STORE_META)?, COUNTER_VARIANTS).await?;
            let record = VariantRecord::from_new(new, variant_id)?;
            side_put(&side, &id, SideKind::Variant, Some(variant_id), &record)?;
            if let Some(png) = thumbnail {
                tx.store(STORE_THUMBS)?.put(
                    thumbnail_value(png, ""),
                    &key_value(&variant_thumbnail_key(&id, variant_id)),
                )?;
            }
            tx.done().await?;
            Ok(record.summary(&id))
        })
        .await
    })
}

/// The variants of a design in id order (a parent that was deleted reads as `None`).
///
/// # Errors
///
/// The id is not a UUID or `IndexedDB` is unavailable. An unreadable record is skipped.
pub fn list_variants(design_id: &str) -> LocalFuture<'_, StoreResult<Vec<VariantSummary>>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        let values = with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Read)?;
            let fence = range(&variant_prefix_bounds(&id));
            Ok(tx.store(STORE_SIDE)?.get_all(Some(&fence)).await?)
        })
        .await?;
        let id = require_design_id(design_id)?;
        let records = values
            .iter()
            .filter_map(|value| side_from_value::<VariantRecord>(value).ok())
            .collect();
        Ok(variant_summaries(&id, records))
    })
}

/// One variant with its design text, `Ok(None)` when there is none.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the record is unreadable.
pub fn load_variant(
    design_id: &str,
    variant_id: i64,
) -> LocalFuture<'_, StoreResult<Option<DesignVariant>>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        let key = side_key(&id, SideKind::Variant, Some(variant_id));
        let record = with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Read)?;
            side_get::<VariantRecord>(&tx.store(STORE_SIDE)?, &key).await
        })
        .await?;
        Ok(record.map(|stored| stored.into_variant(&id)))
    })
}

/// The cached thumbnail PNG of a variant, `Ok(None)` when there is none.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the record is unreadable.
pub fn variant_thumbnail(
    design_id: &str,
    variant_id: i64,
) -> LocalFuture<'_, StoreResult<Option<Vec<u8>>>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        let key = variant_thumbnail_key(&id, variant_id);
        Ok(read_thumbnails(vec![key])
            .await?
            .into_iter()
            .next()
            .map(|(_, thumbnail)| thumbnail.png))
    })
}

/// Edits one stored variant record; `false` when there is none.
fn edit_variant<'a, F>(
    design_id: &'a str,
    variant_id: i64,
    edit: F,
) -> LocalFuture<'a, StoreResult<bool>>
where
    F: FnOnce(&mut VariantRecord) -> StoreResult<()> + 'a,
{
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Write)?;
            let side = tx.store(STORE_SIDE)?;
            let key = side_key(&id, SideKind::Variant, Some(variant_id));
            let Some(mut record) = side_get::<VariantRecord>(&side, &key).await? else {
                return Ok(false);
            };
            edit(&mut record)?;
            side_put(&side, &id, SideKind::Variant, Some(variant_id), &record)?;
            tx.done().await?;
            Ok(true)
        })
        .await
    })
}

/// Renames a variant; `false` when there is none.
///
/// # Errors
///
/// The id is not a UUID, the trimmed name is blank, `IndexedDB` is unavailable, or the write
/// failed.
pub fn rename_variant<'a>(
    design_id: &'a str,
    variant_id: i64,
    name: &'a str,
) -> LocalFuture<'a, StoreResult<bool>> {
    Box::pin(async move {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(StoreError::invalid("a variant needs a name"));
        }
        edit_variant(design_id, variant_id, move |record| {
            record.name = name;
            Ok(())
        })
        .await
    })
}

/// Sets or clears (blank) the note of a variant; `false` when there is none.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the write failed.
pub fn set_variant_note<'a>(
    design_id: &'a str,
    variant_id: i64,
    note: Option<&'a str>,
) -> LocalFuture<'a, StoreResult<bool>> {
    Box::pin(async move {
        let note = clean_note(note);
        edit_variant(design_id, variant_id, move |record| {
            record.note = note;
            Ok(())
        })
        .await
    })
}

/// Deletes a variant and its thumbnail; `false` when there was none. Variants made from it
/// stay and read as having no parent.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the transaction failed.
pub fn delete_variant(design_id: &str, variant_id: i64) -> LocalFuture<'_, StoreResult<bool>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE, STORE_THUMBS], Mode::Write)?;
            let side = tx.store(STORE_SIDE)?;
            let key = key_value(&side_key(&id, SideKind::Variant, Some(variant_id)));
            let existed = side.get(&key).await?.is_some();
            side.delete(&key)?;
            tx.store(STORE_THUMBS)?
                .delete(&key_value(&variant_thumbnail_key(&id, variant_id)))?;
            tx.done().await?;
            Ok(existed)
        })
        .await
    })
}
