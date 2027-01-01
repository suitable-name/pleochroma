//! A design's lighting choice and the browser's HDR maps.

use super::{StoreResult, key_value, side_get, side_put, thumbnails::delete_key, with_store};
use crate::{
    platform::{Mode, Value},
    storage::{
        LocalFuture,
        idb::STORE_SIDE,
        library_record::{LightingRecord, SideKind, StoreError, require_design_id, side_key},
    },
};
use pleochroma_vault::model::design_lighting::DesignLighting;

/// The lighting a design was last shown under, `Ok(None)` when none was stored.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the record is unreadable.
pub fn design_lighting(design_id: &str) -> LocalFuture<'_, StoreResult<Option<DesignLighting>>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        let key = side_key(&id, SideKind::Lighting, None);
        let record = with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Read)?;
            side_get::<LightingRecord>(&tx.store(STORE_SIDE)?, &key).await
        })
        .await?;
        Ok(record.map(DesignLighting::from))
    })
}

/// Stores the lighting of a design (replacing the previous choice) and, in the same
/// transaction, the HDR map it names (`map`: its SHA-256 and bytes).
///
/// # Errors
///
/// The id is not a UUID, the preset name is blank, `IndexedDB` is unavailable, or the write
/// failed (quota included); then neither the row nor the map is stored.
pub fn set_design_lighting<'a>(
    design_id: &'a str,
    lighting: &'a DesignLighting,
    map: Option<(&'a str, &'a [u8])>,
) -> LocalFuture<'a, StoreResult<()>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        if lighting.preset_name.trim().is_empty() {
            return Err(StoreError::invalid("a lighting choice needs a preset name"));
        }
        let record = LightingRecord::from(lighting);
        let map = map.map(|(sha, bytes)| (lighting_hdr_key(sha), Value::Bytes(bytes.to_vec())));
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Write)?;
            let side = tx.store(STORE_SIDE)?;
            if let Some((key, data)) = map {
                side.put(data, &key_value(&key))?;
            }
            side_put(&side, &id, SideKind::Lighting, None, &record)?;
            tx.done().await?;
            Ok(())
        })
        .await
    })
}

/// Forgets the lighting choice of a design.
///
/// # Errors
///
/// The id is not a UUID, `IndexedDB` is unavailable, or the transaction failed.
pub fn clear_design_lighting(design_id: &str) -> LocalFuture<'_, StoreResult<()>> {
    Box::pin(async move {
        let id = require_design_id(design_id)?;
        delete_key(STORE_SIDE, side_key(&id, SideKind::Lighting, None)).await
    })
}

/// The side-store key of a browser HDR map: `lighting-hdr/<sha>`.
fn lighting_hdr_key(sha: &str) -> String {
    format!("lighting-hdr/{sha}")
}

/// The browser's stored `.hdr` map bytes with SHA-256 `sha`, `Ok(None)` when no such map is
/// stored (for example after the site data was cleared).
///
/// Each map's bytes live once per hash in the library's side store under `lighting-hdr/<sha>`,
/// so a design's saved lighting (which names the map by its hash) can light the scene again.
///
/// # Errors
///
/// `IndexedDB` is unavailable, the read failed, or the stored record is not bytes.
pub fn lighting_hdr(sha: &str) -> LocalFuture<'static, StoreResult<Option<Vec<u8>>>> {
    let key = lighting_hdr_key(sha);
    Box::pin(async move {
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Read)?;
            match tx.store(STORE_SIDE)?.get(&key_value(&key)).await? {
                None => Ok(None),
                Some(Value::Bytes(bytes)) => Ok(Some(bytes)),
                Some(_) => Err(StoreError::corrupt(
                    "a stored lighting HDR map is not bytes",
                )),
            }
        })
        .await
    })
}

/// Stores the browser's `.hdr` map `bytes` under its SHA-256 `sha`, replacing an earlier copy
/// of the same map.
///
/// # Errors
///
/// `IndexedDB` is unavailable, or the write failed (quota included).
pub fn set_lighting_hdr(sha: &str, bytes: &[u8]) -> LocalFuture<'static, StoreResult<()>> {
    let key = lighting_hdr_key(sha);
    let data = Value::Bytes(bytes.to_vec());
    Box::pin(async move {
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Write)?;
            tx.store(STORE_SIDE)?.put(data, &key_value(&key))?;
            tx.done().await?;
            Ok(())
        })
        .await
    })
}
