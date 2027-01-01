//! The cutter's custom-material library in `IndexedDB`, the browser counterpart of the desktop
//! vault's custom-material tables.
//!
//! One object store (`custom_materials`, created by the version 4 upgrade in [`super::idb`]),
//! keyed by the material's lower-cased name (`pleochroma_web_core::custom_material_store::store_key`),
//! with one JSON text record per material, encoded and decoded by
//! `pleochroma_web_core::custom_material_store` (`StoredCustomMaterial`): the material's
//! library record plus its Color Pattern and color zones, so one write stands for the desktop's
//! one transaction.
//!
//! The library is shared by every tab, so each write names the record it expects under its key
//! and reads it in the same read-write transaction
//! (`custom_material_store::commit::check_expected`): anything else there, also a record this
//! build cannot read, refuses the write and stays.
//!
//! `updated_ms` is stamped here with `Date.now()` on every write; the value the caller holds is
//! replaced, and the record as committed is returned. Each function opens the database for the
//! call, resolves when its transaction has completed, and reports a failure for the caller to
//! log or show. Nothing here touches the autosave or the design library stores.

use super::{
    LocalFuture,
    idb::{STORE_CUSTOM_MATERIALS, with_db},
};
use crate::platform::{self, Key, Mode, Value, db::Store};
use pleochroma_web_core::custom_material_store::{
    StoredCustomMaterial,
    commit::{WriteRefusal, check_expected},
    decode, encode, store_key,
};

/// What [`load_all`] reads.
#[derive(Debug, Default)]
pub struct Library {
    /// The records this build can read, in key order.
    pub records: Vec<StoredCustomMaterial>,
    /// The key and the reason of every record it cannot read; they stay in the store.
    pub unreadable: Vec<(String, String)>,
}

/// `stored` with `updated_ms` stamped to the current time.
fn stamped(stored: &StoredCustomMaterial) -> StoredCustomMaterial {
    let mut record = stored.clone();
    record.updated_ms = platform::epoch_ms();
    record
}

/// The record a stored value holds, or why it cannot be read.
fn read(value: &Value) -> Result<StoredCustomMaterial, String> {
    value
        .as_text()
        .map_or_else(|| Err("The stored value is not text.".to_owned()), decode)
}

/// Checks in the running transaction that `materials` holds `expected` under `name`.
fn verify<'a>(
    materials: &'a Store,
    name: &'a str,
    expected: Option<&'a StoredCustomMaterial>,
) -> LocalFuture<'a, Result<(), WriteRefusal>> {
    Box::pin(async move {
        let found = materials.get(&Key::Text(store_key(name))).await?;
        check_expected(name, found.as_ref().map(read), expected)
    })
}

/// Every stored custom material, and the ones this build cannot read (a newer version,
/// damaged JSON), which stay in the store.
///
/// # Errors
///
/// `IndexedDB` is unavailable or the read failed.
pub fn load_all() -> LocalFuture<'static, Result<Library, String>> {
    Box::pin(async move {
        let (keys, values) = with_db(|db| async move {
            let tx = db.transaction(&[STORE_CUSTOM_MATERIALS], Mode::Read)?;
            let materials = tx.store(STORE_CUSTOM_MATERIALS)?;
            // Both requests are made at once, so they see one state of the store.
            let keys = materials.get_all_keys(None);
            let values = materials.get_all(None);
            Ok::<_, String>((keys.await?, values.await?))
        })
        .await?;
        let mut library = Library::default();
        for (key, value) in keys.into_iter().zip(&values) {
            match read(value) {
                Ok(record) => library.records.push(record),
                Err(reason) => {
                    let key = match key {
                        Key::Text(text) => text,
                        Key::Number(number) => number.to_string(),
                    };
                    tracing::warn!("a stored custom material was skipped: {reason}");
                    library.unreadable.push((key, reason));
                }
            }
        }
        Ok(library)
    })
}

/// Writes `stored` under its material's lower-cased name, where `expected` is what the store
/// holds now (`None`: nothing), and returns the record as committed.
///
/// # Errors
///
/// The store holds something else, or `IndexedDB` is unavailable or the write failed (quota
/// included). Nothing is changed then.
pub fn put<'a>(
    stored: &'a StoredCustomMaterial,
    expected: Option<&'a StoredCustomMaterial>,
) -> LocalFuture<'a, Result<StoredCustomMaterial, WriteRefusal>> {
    Box::pin(async move {
        let record = stamped(stored);
        let name = record.record.name.clone();
        let text = encode(&record);
        with_db(|db| async move {
            let tx = db.transaction(&[STORE_CUSTOM_MATERIALS], Mode::Write)?;
            let materials = tx.store(STORE_CUSTOM_MATERIALS)?;
            if let Err(refusal) = verify(&materials, &name, expected).await {
                return Ok(Err(refusal));
            }
            materials.put(Value::Text(text), &Key::Text(store_key(&name)))?;
            tx.done().await?;
            Ok::<_, String>(Ok(()))
        })
        .await??;
        Ok(record)
    })
}

/// Deletes the custom material `expected`; a record already gone counts as deleted.
///
/// # Errors
///
/// The store holds another version of it or one that cannot be read, or the transaction
/// failed. Nothing is changed then.
pub fn delete(expected: &StoredCustomMaterial) -> LocalFuture<'_, Result<(), WriteRefusal>> {
    Box::pin(async move {
        let name = expected.record.name.as_str();
        with_db(|db| async move {
            let tx = db.transaction(&[STORE_CUSTOM_MATERIALS], Mode::Write)?;
            let materials = tx.store(STORE_CUSTOM_MATERIALS)?;
            match verify(&materials, name, Some(expected)).await {
                Ok(()) => {}
                Err(WriteRefusal::Changed { current: None, .. }) => return Ok(Ok(())),
                Err(refusal) => return Ok(Err(refusal)),
            }
            materials.delete(&Key::Text(store_key(name)))?;
            tx.done().await?;
            Ok::<_, String>(Ok(()))
        })
        .await?
    })
}

/// Renames the custom material `old`, as the store holds it, to `stored`'s material name.
///
/// One read-write transaction checks both keys, puts `stored` under its new lower-cased name
/// and deletes the old key. Returns the record as committed.
///
/// # Errors
///
/// The old record changed, the new name is taken, or the transaction failed. Nothing is
/// changed then.
pub fn rename<'a>(
    old: &'a StoredCustomMaterial,
    stored: &'a StoredCustomMaterial,
) -> LocalFuture<'a, Result<StoredCustomMaterial, WriteRefusal>> {
    Box::pin(async move {
        let record = stamped(stored);
        let new_name = record.record.name.clone();
        let text = encode(&record);
        with_db(|db| async move {
            let old_name = old.record.name.as_str();
            let (old_key, new_key) = (store_key(old_name), store_key(&new_name));
            let tx = db.transaction(&[STORE_CUSTOM_MATERIALS], Mode::Write)?;
            let materials = tx.store(STORE_CUSTOM_MATERIALS)?;
            if let Err(refusal) = verify(&materials, old_name, Some(old)).await {
                return Ok(Err(refusal));
            }
            if old_key != new_key
                && let Err(refusal) = verify(&materials, &new_name, None).await
            {
                return Ok(Err(refusal));
            }
            materials.put(Value::Text(text), &Key::Text(new_key.clone()))?;
            if old_key != new_key {
                materials.delete(&Key::Text(old_key))?;
            }
            tx.done().await?;
            Ok::<_, String>(Ok(()))
        })
        .await??;
        Ok(record)
    })
}
