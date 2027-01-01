//! The database: `IndexedDB` behind [`Db`], [`Tx`] and [`Store`].
//!
//! A request and its handlers are made when the method is called, so requests chained in
//! one transaction keep it active across the microtask that resumes each `.await`. A
//! write resolves when its transaction has completed, not when the request was queued.
//!
//! # The stored shapes
//!
//! Database `pleochroma` (`storage::idb`). Existing users' records must read back unchanged,
//! and a record written here must be readable by the released version.
//!
//! | store | key | field: JS type |
//! |---|---|---|
//! | `designs` | `"current"` | `bytes`: `Uint8Array`, `meta`: string (JSON) |
//! | `entries` | design id | `design_id`: string, `url`: string, `updated_ms`: number, `summary`: string (JSON) |
//! | `files` | design id | `attachments`: array of { `name`: string, `url`: string, `content`: `Uint8Array` } |
//! | `thumbs` | design id or variant key | `png`: `Uint8Array`, `stamp`: string |
//! | `side` | `<design id>/variant/<n>`, `/cut`, `/lighting`, `/planner` | `design_id`: string, `kind`: string, `json`: string |
//! | `side` | `lighting-hdr/<sha>` | the value itself: `Uint8Array` |
//! | `meta` | counter name | the value itself: string |
//! | `color_variants` | `user.<uuid>` | `key`, `material_name`, `label`, `variant_json`: string; `version`, `created_ms`, `updated_ms`: number |
//! | `custom_materials` | lower-cased name | the value itself: string (JSON) |
//! | `pattern_presets` | preset name | the value itself: string |
//! | `rough_plans` | plan number (number) | the value itself: string (JSON) |
//! | `plan_heads` | plan number (number) | the value itself: string (JSON) |
//! | `still_jobs` | job id (number) | the value itself: string (JSON) |
//! | `still_scenes` | job id (number) | the value itself: string (JSON) |
//! | `still_maps` | SHA-256 of the file | the value itself: `Uint8Array` |
//! | `still_ids` | `"next"` | the value itself: number |

use js_sys::{Array, Reflect};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    IdbDatabase, IdbKeyRange, IdbObjectStore, IdbOpenDbRequest, IdbRequest, IdbTransaction,
    IdbTransactionMode,
};

use super::{
    js_text, ready,
    value::{from_js, key_from_js, key_to_js, to_js},
};
use crate::{
    platform::{Key, KeyRange, Mode, Reply, Value},
    storage::idb::{
        DB_VERSION, INDEX_ENTRIES_UPDATED, INDEX_ENTRIES_URL, INDEX_SIDE_DESIGN, STORE_ENTRIES,
        STORE_SIDE, stores_for_upgrade,
    },
};

/// The database name.
const DB_NAME: &str = "pleochroma";

/// The failure text of an open that another tab's older connection holds up. It contains
/// "blocked", which `library_record::classify_error_text` maps to `Unavailable`.
const OPEN_BLOCKED_TEXT: &str = "blocked: another tab holds an older version of the library";

/// A `DOMException` as `"<Name>: <message>"`.
fn dom_text(error: &web_sys::DomException) -> String {
    format!("{}: {}", error.name(), error.message())
}

/// The failure text of a request that fired `error`.
fn request_error_text(request: &IdbRequest) -> String {
    request
        .error()
        .ok()
        .flatten()
        .map_or_else(|| "IndexedDB request failed".to_string(), |e| dom_text(&e))
}

/// A promise of the request's result.
fn request_promise(request: &IdbRequest) -> js_sys::Promise {
    js_sys::Promise::new(&mut |resolve: js_sys::Function, reject: js_sys::Function| {
        let ok_request = request.clone();
        let err_request = request.clone();
        let on_success = Closure::once_into_js(move || {
            let value = ok_request.result().unwrap_or(JsValue::UNDEFINED);
            let _ = resolve.call1(&JsValue::NULL, &value);
        });
        let on_error = Closure::once_into_js(move || {
            let text = JsValue::from_str(&request_error_text(&err_request));
            let _ = reject.call1(&JsValue::NULL, &text);
        });
        request.set_onsuccess(Some(on_success.unchecked_ref()));
        request.set_onerror(Some(on_error.unchecked_ref()));
    })
}

/// A promise that resolves once the transaction has completed (data durable) and rejects
/// when it aborts.
///
/// A failed request aborts its transaction (nothing here calls `preventDefault`), so the
/// abort carries the cause (`QuotaExceededError`, `ConstraintError`, ...) in
/// `transaction.error`.
fn completion_promise(tx: &IdbTransaction) -> js_sys::Promise {
    js_sys::Promise::new(&mut |resolve: js_sys::Function, reject: js_sys::Function| {
        let on_complete = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let abort_tx = tx.clone();
        let on_abort = Closure::once_into_js(move || {
            let text = abort_tx.error().map_or_else(
                || "IndexedDB transaction aborted".to_string(),
                |e| dom_text(&e),
            );
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str(&text));
        });
        tx.set_oncomplete(Some(on_complete.unchecked_ref()));
        tx.set_onabort(Some(on_abort.unchecked_ref()));
    })
}

/// The reply of the request just made, its result read by `read`.
fn answer<T: 'static>(
    made: Result<IdbRequest, JsValue>,
    read: impl FnOnce(&JsValue) -> T + 'static,
) -> Reply<T> {
    match made {
        Ok(request) => {
            let promise = request_promise(&request);
            Box::pin(async move {
                JsFuture::from(promise)
                    .await
                    .map(|value| read(&value))
                    .map_err(|e| js_text(&e))
            })
        }
        Err(error) => ready(Err(js_text(&error))),
    }
}

/// Creates the stores and indexes added after schema `old_version` (all of them for a new
/// database, which has version 0).
///
/// Runs inside the version-change transaction. A create for a store that already exists
/// fails and is ignored, so an upgraded database keeps its records. Each store is created
/// behind its own guard so one failure cannot stop the others, and `designs` is created first.
/// The stores and the version that adds each are
/// `pleochroma_web_core::custom_material_store`'s table ([`stores_for_upgrade`]), the rule the
/// native double follows too. A step that must change existing data is keyed on
/// `old_version` and goes here.
fn create_schema(db: &IdbDatabase, old_version: u32) {
    for name in stores_for_upgrade(old_version) {
        if name == STORE_ENTRIES {
            if let Ok(entries) = db.create_object_store(name) {
                let _ = entries.create_index_with_str(INDEX_ENTRIES_URL, "url");
                let _ = entries.create_index_with_str(INDEX_ENTRIES_UPDATED, "updated_ms");
            }
        } else if name == STORE_SIDE {
            if let Ok(side) = db.create_object_store(name) {
                let _ = side.create_index_with_str(INDEX_SIDE_DESIGN, "design_id");
            }
        } else {
            let _ = db.create_object_store(name);
        }
    }
}

/// The `oldVersion` of an `upgradeneeded` event; 0, which creates every missing store, when
/// it cannot be read.
fn old_version(event: &JsValue) -> u32 {
    Reflect::get(event, &JsValue::from_str("oldVersion"))
        .ok()
        .and_then(|version| version.as_f64())
        // A whole number is written without a point or an exponent.
        .and_then(|version| format!("{version:.0}").parse().ok())
        .unwrap_or(0)
}

/// A promise of the open request, which can also be *blocked*: an upgrade waits for every
/// other connection to close and fires `blocked` while one stays open. The rejection stops
/// the library screen and the autosave from waiting forever. A connection that arrives
/// later is closed at once, since nobody is waiting for it.
fn open_promise(open: &IdbOpenDbRequest) -> js_sys::Promise {
    js_sys::Promise::new(&mut |resolve: js_sys::Function, reject: js_sys::Function| {
        let ok_request = open.clone();
        let err_request = open.clone();
        let late_request = open.clone();
        let reject_blocked = reject.clone();
        let on_success = Closure::once_into_js(move || {
            let value = ok_request.result().unwrap_or(JsValue::UNDEFINED);
            let _ = resolve.call1(&JsValue::NULL, &value);
        });
        let on_error = Closure::once_into_js(move || {
            let text = JsValue::from_str(&request_error_text(&err_request));
            let _ = reject.call1(&JsValue::NULL, &text);
        });
        let on_blocked = Closure::once_into_js(move || {
            let _ = reject_blocked.call1(&JsValue::NULL, &JsValue::from_str(OPEN_BLOCKED_TEXT));
            // Replace the success handler: a connection that arrives after the refusal is closed.
            let close_late = Closure::once_into_js({
                let late = late_request.clone();
                move || {
                    if let Ok(db) = late.result().and_then(JsCast::dyn_into::<IdbDatabase>) {
                        db.close();
                    }
                }
            });
            late_request.set_onsuccess(Some(close_late.unchecked_ref()));
        });
        open.set_onsuccess(Some(on_success.unchecked_ref()));
        open.set_onerror(Some(on_error.unchecked_ref()));
        open.set_onblocked(Some(on_blocked.unchecked_ref()));
    })
}

/// Opens the `pleochroma` database, creating or upgrading it as needed.
///
/// A tab holding an older connection blocks the upgrade. The open then fails with
/// [`OPEN_BLOCKED_TEXT`] instead of never settling. The connection closes itself when
/// another tab requests a newer version, so it never blocks an upgrade.
pub fn open() -> Reply<Db> {
    Box::pin(async {
        let factory = web_sys::window()
            .ok_or_else(|| "no window".to_string())?
            .indexed_db()
            .map_err(|e| js_text(&e))?
            .ok_or_else(|| "IndexedDB is unavailable".to_string())?;
        let open = factory
            .open_with_u32(DB_NAME, DB_VERSION)
            .map_err(|e| js_text(&e))?;
        let upgrade_request = open.clone();
        let on_upgrade = Closure::once_into_js(move |event: JsValue| {
            if let Ok(result) = upgrade_request.result() {
                create_schema(&result.unchecked_into::<IdbDatabase>(), old_version(&event));
            }
        });
        open.set_onupgradeneeded(Some(on_upgrade.unchecked_ref()));
        let result = JsFuture::from(open_promise(&open))
            .await
            .map_err(|e| js_text(&e))?;
        let db = result
            .dyn_into::<IdbDatabase>()
            .map_err(|_| "IndexedDB open returned no database".to_string())?;
        let closing = db.clone();
        let on_version_change = Closure::once_into_js(move || closing.close());
        db.set_onversionchange(Some(on_version_change.unchecked_ref()));
        Ok(Db { db })
    })
}

/// An open connection.
pub struct Db {
    db: IdbDatabase,
}

impl Db {
    /// Starts a transaction over `stores`.
    ///
    /// # Errors
    ///
    /// The connection is closing, or a store does not exist.
    pub fn transaction(&self, stores: &[&str], mode: Mode) -> Result<Tx, String> {
        let mode = match mode {
            Mode::Read => IdbTransactionMode::Readonly,
            Mode::Write => IdbTransactionMode::Readwrite,
        };
        let opened = if let [only] = stores {
            self.db.transaction_with_str_and_mode(only, mode)
        } else {
            let names = Array::new();
            for name in stores {
                names.push(&JsValue::from_str(name));
            }
            self.db.transaction_with_str_sequence_and_mode(&names, mode)
        };
        opened.map(|tx| Tx { tx }).map_err(|e| js_text(&e))
    }

    /// Closes the connection once its transactions have finished.
    pub fn close(&self) {
        self.db.close();
    }
}

/// A transaction.
pub struct Tx {
    tx: IdbTransaction,
}

impl Tx {
    /// The object store `name` of this transaction.
    ///
    /// # Errors
    ///
    /// The transaction is finished, or `name` is not one of its stores.
    pub fn store(&self, name: &str) -> Result<Store, String> {
        self.tx
            .object_store(name)
            .map(|store| Store { store })
            .map_err(|e| js_text(&e))
    }

    /// Aborts the transaction: nothing it wrote is kept.
    pub fn abort(&self) {
        // Refused only for a transaction that has ended, which stays as it is.
        let _ = self.tx.abort();
    }

    /// Resolves when the transaction has committed; `Err` when it was aborted.
    pub fn done(self) -> Reply<()> {
        let promise = completion_promise(&self.tx);
        Box::pin(async move {
            JsFuture::from(promise)
                .await
                .map(|_| ())
                .map_err(|e| js_text(&e))
        })
    }
}

/// The key range of `range`; `None` when it has no bound at all.
fn key_range(range: &KeyRange) -> Result<Option<JsValue>, JsValue> {
    let bounds = match (&range.lower, &range.upper) {
        (Some(lower), Some(upper)) => IdbKeyRange::bound_with_lower_open_and_upper_open(
            &key_to_js(lower),
            &key_to_js(upper),
            range.lower_open,
            range.upper_open,
        ),
        (Some(lower), None) => {
            IdbKeyRange::lower_bound_with_open(&key_to_js(lower), range.lower_open)
        }
        (None, Some(upper)) => {
            IdbKeyRange::upper_bound_with_open(&key_to_js(upper), range.upper_open)
        }
        (None, None) => return Ok(None),
    };
    bounds.map(|range| Some(range.into()))
}

/// One object store of a transaction.
pub struct Store {
    store: IdbObjectStore,
}

impl Store {
    /// The record under `key`.
    pub fn get(&self, key: &Key) -> Reply<Option<Value>> {
        answer(self.store.get(&key_to_js(key)), |value| {
            (!(value.is_undefined() || value.is_null())).then(|| from_js(value))
        })
    }

    /// The records in `range` (all of them for `None`), in key order.
    pub fn get_all(&self, range: Option<&KeyRange>) -> Reply<Vec<Value>> {
        let made = range.map_or(Ok(None), key_range).and_then(|range| {
            range.map_or_else(
                || self.store.get_all(),
                |range| self.store.get_all_with_key(&range),
            )
        });
        answer(made, |values| {
            Array::from(values)
                .iter()
                .map(|value| from_js(&value))
                .collect()
        })
    }

    /// The keys in `range` (all of them for `None`), in order.
    pub fn get_all_keys(&self, range: Option<&KeyRange>) -> Reply<Vec<Key>> {
        let made = range.map_or(Ok(None), key_range).and_then(|range| {
            range.map_or_else(
                || self.store.get_all_keys(),
                |range| self.store.get_all_keys_with_key(&range),
            )
        });
        answer(made, |keys| {
            Array::from(keys)
                .iter()
                .map(|key| key_from_js(&key))
                .collect()
        })
    }

    /// Stores `value` under `key`.
    ///
    /// # Errors
    ///
    /// The transaction is finished or read-only, or `key` is not a key.
    pub fn put(&self, value: Value, key: &Key) -> Result<(), String> {
        let value = to_js(value)?;
        self.store
            .put_with_key(&value, &key_to_js(key))
            .map(|_| ())
            .map_err(|e| js_text(&e))
    }

    /// Deletes the record under `key`.
    ///
    /// # Errors
    ///
    /// As [`Self::put`].
    pub fn delete(&self, key: &Key) -> Result<(), String> {
        self.store
            .delete(&key_to_js(key))
            .map(|_| ())
            .map_err(|e| js_text(&e))
    }

    /// Deletes the records in `range`.
    ///
    /// # Errors
    ///
    /// The transaction is finished or read-only, or the bounds are not a range.
    pub fn delete_range(&self, range: &KeyRange) -> Result<(), String> {
        key_range(range)
            .and_then(|range| {
                range.map_or_else(|| self.store.clear(), |range| self.store.delete(&range))
            })
            .map(|_| ())
            .map_err(|e| js_text(&e))
    }
}
