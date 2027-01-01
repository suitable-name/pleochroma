//! `navigator.storage`: the persistence grant and the estimate.

use pleochroma_web_core::library_record::StorageEstimate;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use super::js_text;
use crate::platform::{NO_STORAGE_MANAGER, Reply};

/// The browser's `StorageManager`.
fn manager() -> Result<web_sys::StorageManager, String> {
    let window = web_sys::window().ok_or_else(|| NO_STORAGE_MANAGER.to_owned())?;
    let navigator = window.navigator();
    let manager =
        js_sys::Reflect::get(&navigator, &JsValue::from_str("storage")).map_err(|e| js_text(&e))?;
    if manager.is_undefined() || manager.is_null() {
        return Err(NO_STORAGE_MANAGER.to_owned());
    }
    Ok(manager.unchecked_into())
}

/// Asks the browser to keep this site's data; whether it granted it.
pub fn persist() -> Reply<bool> {
    Box::pin(async {
        let promise = manager()?.persist().map_err(|e| js_text(&e))?;
        let granted = JsFuture::from(promise).await.map_err(|e| js_text(&e))?;
        Ok(granted.as_bool().unwrap_or(false))
    })
}

/// What the browser reports for this site's storage.
pub fn estimate() -> Reply<StorageEstimate> {
    Box::pin(async {
        let promise = manager()?.estimate().map_err(|e| js_text(&e))?;
        let value = JsFuture::from(promise).await.map_err(|e| js_text(&e))?;
        let number = |key: &str| {
            js_sys::Reflect::get(&value, &JsValue::from_str(key))
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
        };
        Ok(StorageEstimate {
            usage_bytes: number("usage"),
            quota_bytes: number("quota"),
        })
    })
}
