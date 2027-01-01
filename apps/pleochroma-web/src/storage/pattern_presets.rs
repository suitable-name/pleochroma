//! The saved Color Pattern presets in `IndexedDB`, the browser counterpart of the desktop
//! vault's pattern presets.
//!
//! One object store (`pattern_presets`, created by the version 5 upgrade in [`super::idb`]),
//! keyed by the preset's stored name, holding the `encode_pattern` text of the pattern. The
//! page's `editor::color_pattern::presets` reads and writes it for the gallery's My Presets
//! section. Each function opens the database for the call, resolves when its transaction has
//! completed, and reports a failure as `Err(String)` for the caller to log. Nothing here
//! touches the autosave, the library or the custom-material stores.

use super::{
    LocalFuture,
    idb::{STORE_PATTERN_PRESETS, with_db},
};
use crate::platform::{Key, Mode, Value};

/// The `(name, pattern text)` rows of the store's keys and values.
fn rows_of(keys: Vec<Key>, texts: Vec<Value>) -> Vec<(String, String)> {
    keys.into_iter()
        .zip(texts)
        .filter_map(|(key, text)| match (key, text) {
            (Key::Text(name), Value::Text(text)) => Some((name, text)),
            _ => None,
        })
        .collect()
}

/// Every stored preset as `(name, pattern text)`, in stored-name order.
///
/// # Errors
///
/// `IndexedDB` is unavailable or the read failed.
pub fn list() -> LocalFuture<'static, Result<Vec<(String, String)>, String>> {
    Box::pin(async move {
        let (keys, texts) = with_db(|db| async move {
            let tx = db.transaction(&[STORE_PATTERN_PRESETS], Mode::Read)?;
            let presets = tx.store(STORE_PATTERN_PRESETS)?;
            let key_reply = presets.get_all_keys(None);
            let text_reply = presets.get_all(None);
            let keys = key_reply.await?;
            let texts = text_reply.await?;
            Ok((keys, texts))
        })
        .await?;
        Ok(rows_of(keys, texts))
    })
}

/// Stores `text` under `name` in place of every preset of that name in any letter case.
///
/// One read-write transaction reads those rows, hands them to `check`, puts the new record and
/// deletes the other spellings: all of it happens or none.
///
/// # Errors
///
/// The sentence of `check` when it refuses what is stored, or `IndexedDB` is unavailable or the
/// write failed (quota included). Nothing is changed then.
pub fn replace(
    name: String,
    text: String,
    check: impl FnOnce(&[(String, String)]) -> Result<(), String> + 'static,
) -> LocalFuture<'static, Result<(), String>> {
    Box::pin(async move {
        with_db(move |db| async move {
            let tx = db.transaction(&[STORE_PATTERN_PRESETS], Mode::Write)?;
            let presets = tx.store(STORE_PATTERN_PRESETS)?;
            let key_reply = presets.get_all_keys(None);
            let text_reply = presets.get_all(None);
            let mut stored = rows_of(key_reply.await?, text_reply.await?);
            stored.retain(|(existing, _)| existing.eq_ignore_ascii_case(&name));
            check(&stored)?;
            let written = presets
                .put(Value::Text(text), &Key::Text(name.clone()))
                .and_then(|()| {
                    stored
                        .into_iter()
                        .filter(|(existing, _)| *existing != name)
                        .try_for_each(|(existing, _)| presets.delete(&Key::Text(existing)))
                });
            if let Err(error) = written {
                tx.abort();
                return Err(error);
            }
            tx.done().await
        })
        .await
    })
}

/// Deletes the preset stored under `name` (nothing happens when there is none).
///
/// # Errors
///
/// `IndexedDB` is unavailable or the transaction failed.
pub fn delete(name: String) -> LocalFuture<'static, Result<(), String>> {
    Box::pin(async move {
        with_db(move |db| async move {
            let tx = db.transaction(&[STORE_PATTERN_PRESETS], Mode::Write)?;
            tx.store(STORE_PATTERN_PRESETS)?.delete(&Key::Text(name))?;
            tx.done().await
        })
        .await
    })
}
