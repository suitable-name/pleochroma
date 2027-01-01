//! What the page sends out: downloads (a `Blob` object URL and a synthetic `<a download>`
//! click), new tabs and the clipboard.
//!
//! The anchor is attached for the click (Firefox ignores a click on a detached anchor) and
//! removed at once; the object URL is revoked a little later, once the browser has started
//! reading it.

use std::time::Duration;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use super::ready;
use crate::platform::Reply;

/// How long after its click an object URL is kept before it is revoked.
const REVOKE_AFTER: Duration = Duration::from_secs(30);

fn js_error(context: &str, value: &JsValue) -> String {
    format!(
        "{context}: {}",
        value.as_string().unwrap_or_else(|| format!("{value:?}"))
    )
}

/// Offers `bytes` to the user as the download `name`.
///
/// # Errors
///
/// A readable message when the page has no document/body or the browser refuses to build
/// the `Blob` or its URL.
pub fn download(name: &str, mime: &str, bytes: &[u8]) -> Result<(), String> {
    let window = web_sys::window().ok_or("No browser window to download from.")?;
    let document = window.document().ok_or("No document to download from.")?;
    let body = document
        .body()
        .ok_or("No document body to download from.")?;

    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let options = web_sys::BlobPropertyBag::new();
    options.set_type(mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|e| js_error("Could not build the download", &e))?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|e| js_error("Could not create the download URL", &e))?;

    let anchor: web_sys::HtmlAnchorElement = document
        .create_element("a")
        .map_err(|e| js_error("Could not create the download link", &e))?
        .dyn_into()
        .map_err(|_| "The download link is not an anchor.".to_string())?;
    anchor.set_href(&url);
    anchor.set_download(name);
    body.append_child(&anchor)
        .map_err(|e| js_error("Could not attach the download link", &e))?;
    anchor.click();
    let _ = body.remove_child(&anchor);

    slint::Timer::single_shot(REVOKE_AFTER, move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    Ok(())
}

/// Opens the page `url` (relative to this page) in a new browser tab.
///
/// # Errors
///
/// A readable message when the page has no window or the browser refuses to open the tab.
pub fn open_tab(url: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("No browser window to open a tab in.")?;
    window
        .open_with_url_and_target_and_features(url, "_blank", "noopener")
        .map(|_| ())
        .map_err(|e| js_error("Could not open the page", &e))
}

/// Puts `text` on the clipboard through the async Clipboard API. The write starts within
/// this call, as a user gesture requires; the reply comes when the browser's write promise
/// settles, or is there already when there is no clipboard.
pub fn copy_text(text: &str) -> Reply<()> {
    let Some(window) = web_sys::window() else {
        return ready(Err("No browser window to copy from.".to_string()));
    };
    let navigator = window.navigator();
    let present: JsValue = navigator.clipboard().into();
    if !present.is_object() {
        return ready(Err(
            "This page has no clipboard here. Copying works on a secure (https) page with \
             the clipboard permission."
                .to_string(),
        ));
    }
    let promise = navigator.clipboard().write_text(text);
    Box::pin(async move {
        JsFuture::from(promise)
            .await
            .map(|_| ())
            .map_err(|error| format!("The browser refused the copy: {}", refusal_text(&error)))
    })
}

/// A readable sentence for a clipboard refusal: the error's own `message` when it has one,
/// else its text or its debug form.
fn refusal_text(error: &JsValue) -> String {
    js_sys::Reflect::get(error, &JsValue::from_str("message"))
        .ok()
        .and_then(|message| message.as_string())
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}
