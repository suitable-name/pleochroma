//! The autosaved current design and the names of the database's stores.
//!
//! One database (`pleochroma`, version 8). Store `designs` holds one record under the key
//! `"current"`: `{ bytes, meta }` where `bytes` is the `.psdd` design file text
//! (attachments included) and `meta` a JSON [`DesignMeta`]. The whole file is stored in one
//! record. The library stores (`entries`, `files`, `thumbs`, `side`, `meta`; see
//! [`super::library`]), `color_variants` (see [`super::color_variants`]),
//! `custom_materials` (see [`super::custom_materials`]), `pattern_presets` (see
//! [`super::pattern_presets`]), `rough_plans` and `plan_heads` (see [`super::rough_plans`])
//! and the still
//! queue's `still_jobs`, `still_scenes`, `still_maps` and `still_ids` (see
//! [`super::still_jobs`]) sit beside it and the autosave never touches them. `platform::db` creates the schema and talks to the
//! browser.
//!
//! Every failure (no `IndexedDB` in private mode, a blocked open, quota, an aborted
//! transaction) is returned as `Err(String)` for the caller to log. The text is
//! `"<Name>: <message>"` for a `DOMException`, which the library classifies by name.
//! Nothing here shows the user anything. A write resolves when its transaction has
//! completed, not when the request was queued.
//!
//! # The autosave is never the library's casualty
//!
//! The autosave functions open the same database but only use their own store, in their
//! own transactions. A library write that runs out of quota aborts its own transaction and
//! leaves `designs/current` as it was. Each library store is created behind its own guard,
//! so a failure there cannot stop the `designs` store from existing.

use std::{future::Future, rc::Rc};

pub use pleochroma_web_core::custom_material_store::stores_for_upgrade;
/// The store of the saved plans' heads; see [`super::rough_plans`].
pub use pleochroma_web_core::plan_heads::STORE_PLAN_HEADS;
/// The stores of the still queue; see [`super::still_jobs`] and
/// `pleochroma_web_core::still_queue::record`.
pub use pleochroma_web_core::still_queue::record::{
    STORE_STILL_IDS, STORE_STILL_JOBS, STORE_STILL_MAPS, STORE_STILL_SCENES,
};
use serde::{Deserialize, Serialize};

use super::LocalFuture;
use crate::platform::{
    Key, Mode, Value,
    db::{self, Db},
};

/// The schema version (bump only with an `onupgradeneeded` migration).
///
/// 1: the `designs` store. 2: the library stores. 3: the `color_variants` store. 4: the
/// `custom_materials` store. 5: the `pattern_presets` store. 6: the `rough_plans` store. 7:
/// the still queue's four stores. 8: the `plan_heads` store. The version and the store list
/// of every version live in
/// `pleochroma_web_core::custom_material_store` (see [`stores_for_upgrade`]).
pub const DB_VERSION: u32 = pleochroma_web_core::custom_material_store::DB_VERSION;
/// The object store holding the autosaved design.
pub const STORE_DESIGNS: &str = "designs";
/// The library's summary records, keyed by design id.
pub const STORE_ENTRIES: &str = "entries";
/// The library's attachment bytes, keyed by design id.
pub const STORE_FILES: &str = "files";
/// The library's thumbnails (PNG bytes), keyed by design id or variant key.
pub const STORE_THUMBS: &str = "thumbs";
/// The library's side data (variants, cut progress, lighting, planner measurements), keyed
/// `<design id>/<kind>...`.
pub const STORE_SIDE: &str = "side";
/// The library's counters.
pub const STORE_META: &str = "meta";
/// The cutter's saved color variants, keyed by variant key (`user.<uuid>`); see
/// [`super::color_variants`].
pub const STORE_COLOR_VARIANTS: &str = "color_variants";
/// The cutter's custom-material library, keyed by the material's lower-cased name; see
/// [`super::custom_materials`] and `pleochroma_web_core::custom_material_store`.
pub const STORE_CUSTOM_MATERIALS: &str = "custom_materials";
/// The cutter's saved Color Pattern presets, keyed by the preset's stored name, holding the
/// `encode_pattern` text; see [`super::pattern_presets`].
pub const STORE_PATTERN_PRESETS: &str = "pattern_presets";
/// The saved Rough Planner plans, keyed by plan number, holding the `.psrd` text; see
/// [`super::rough_plans`].
pub const STORE_ROUGH_PLANS: &str = "rough_plans";
/// The index of [`STORE_ENTRIES`] on the entry's `url`.
pub const INDEX_ENTRIES_URL: &str = "by_url";
/// The index of [`STORE_ENTRIES`] on `updated_ms`.
pub const INDEX_ENTRIES_UPDATED: &str = "by_updated";
/// The index of [`STORE_SIDE`] on `design_id`.
pub const INDEX_SIDE_DESIGN: &str = "by_design";
/// The key of the autosaved current design.
pub const CURRENT_KEY: &str = "current";

/// The small record stored beside the design bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignMeta {
    /// The design's title (`[meta] title`, else its display name).
    pub title: String,
    /// When it was written, milliseconds since the Unix epoch (`Date.now()`).
    pub saved_at_ms: f64,
    /// `EditorSession::current_generation` at write time.
    pub generation: u64,
    /// The design's recorded `.asc` name, if any.
    #[serde(default)]
    pub design_name: Option<String>,
    /// Whether the design had changes no save had captured.
    #[serde(default)]
    pub unsaved: bool,
}

/// What [`load_design`] reads back.
#[derive(Debug, Clone)]
pub struct StoredDesign {
    /// The `.psdd` file bytes (UTF-8 text).
    pub bytes: Vec<u8>,
    /// The meta record (default-filled when the stored one was unreadable).
    pub meta: Option<DesignMeta>,
}

/// Opens the database, runs `work` with it and closes it again, whatever `work` returned.
///
/// # Errors
///
/// The open failed, or `work` did.
pub(super) fn with_db<'a, T, F, Fut>(work: F) -> LocalFuture<'a, Result<T, String>>
where
    T: 'a,
    F: FnOnce(Rc<Db>) -> Fut + 'a,
    Fut: Future<Output = Result<T, String>> + 'a,
{
    Box::pin(async move {
        let db = Rc::new(db::open().await?);
        let outcome = work(Rc::clone(&db)).await;
        db.close();
        outcome
    })
}

/// The key of the autosave record.
fn current_key() -> Key {
    Key::Text(CURRENT_KEY.to_owned())
}

/// Writes the autosaved design, replacing the previous one.
///
/// # Errors
///
/// `IndexedDB` is unavailable, the open was blocked, the value could not be built, or the
/// transaction failed (quota included).
pub fn save_design<'a>(
    bytes: &'a [u8],
    meta: &'a DesignMeta,
) -> LocalFuture<'a, Result<(), String>> {
    Box::pin(async move {
        let meta_json = serde_json::to_string(meta).map_err(|e| e.to_string())?;
        let value = Value::Record(vec![
            ("bytes".to_owned(), Value::Bytes(bytes.to_vec())),
            ("meta".to_owned(), Value::Text(meta_json)),
        ]);

        with_db(|db| async move {
            let tx = db.transaction(&[STORE_DESIGNS], Mode::Write)?;
            tx.store(STORE_DESIGNS)?.put(value, &current_key())?;
            tx.done().await
        })
        .await
    })
}

/// Reads the autosaved design, `Ok(None)` when there is none.
///
/// # Errors
///
/// `IndexedDB` is unavailable or the read failed. A record that is present but not shaped
/// like ours is an `Err` too (the caller treats it as "no usable design").
pub fn load_design() -> LocalFuture<'static, Result<Option<StoredDesign>, String>> {
    Box::pin(async {
        let record = with_db(|db| async move {
            let tx = db.transaction(&[STORE_DESIGNS], Mode::Read)?;
            let designs = tx.store(STORE_DESIGNS)?;
            designs.get(&current_key()).await
        })
        .await?;
        let Some(record) = record else {
            return Ok(None);
        };
        let bytes = record
            .field("bytes")
            .and_then(Value::as_bytes)
            .ok_or_else(|| "stored design has no byte array".to_string())?
            .to_vec();
        let meta = record
            .field("meta")
            .and_then(Value::as_text)
            .and_then(|text| serde_json::from_str::<DesignMeta>(text).ok());
        Ok(Some(StoredDesign { bytes, meta }))
    })
}
