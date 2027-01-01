//! `fetch`.

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::platform::Reply;

/// The text at `url`.
///
/// The failure says what went wrong: `HTTP {status}` for an answer that is not OK, else
/// `no browser window`, `request failed`, `response could not be read`,
/// `text could not be read` or `file was not text`.
pub fn fetch_text(url: &str) -> Reply<String> {
    let url = url.to_owned();
    Box::pin(async move {
        let window = web_sys::window().ok_or_else(|| "no browser window".to_owned())?;
        let response = JsFuture::from(window.fetch_with_str(&url))
            .await
            .map_err(|_| "request failed".to_owned())?;
        let response: web_sys::Response = response
            .dyn_into()
            .map_err(|_| "response could not be read".to_owned())?;
        if !response.ok() {
            return Err(format!("HTTP {}", response.status()));
        }
        let text = JsFuture::from(
            response
                .text()
                .map_err(|_| "text could not be read".to_owned())?,
        )
        .await
        .map_err(|_| "text could not be read".to_owned())?;
        text.as_string()
            .ok_or_else(|| "file was not text".to_owned())
    })
}
