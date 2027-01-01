//! The browser half of `platform`: the only code of the app that names the browser's
//! bindings.
//!
//! The signatures are the table in the module doc of the native half. The native half has
//! more: items only its test double offers (a transaction's abort, index lookups and
//! clearing a store) have no caller in the app and are left out here.

pub mod console;
pub mod db;
pub mod files;
pub mod locks;
pub mod net;
pub mod out;
pub mod page;
pub mod quota;
pub mod small;
mod value;

use std::time::Duration;

use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
pub use wasm_bindgen_futures::spawn_local;

use crate::platform::Reply;

/// `Date.now()`, in milliseconds.
#[must_use]
pub fn epoch_ms() -> f64 {
    js_sys::Date::now()
}

/// The given instant as shown by the browser's local clock, expressed in Unix seconds.
#[must_use]
pub fn wall_seconds(unix_seconds: i64) -> i64 {
    let ms = unix_seconds as f64 * 1_000.0;
    let minutes = js_sys::Date::new(&JsValue::from_f64(ms)).get_timezone_offset();
    let offset = pleochroma::cast::f64_to_i64(minutes * 60.0);
    unix_seconds.saturating_sub(offset)
}

/// The time since the page's time origin (`performance.now()`; `std::time::Instant` panics
/// on this target). Zero if `performance` is missing.
#[must_use]
pub fn monotonic() -> Duration {
    let ms = web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now());
    Duration::from_secs_f64((ms / 1000.0).max(0.0))
}

/// 16 random bytes: `crypto.getRandomValues` where the page has it, `Math.random`
/// otherwise (an id needs to be unlikely to collide, not secret).
#[must_use]
pub fn random_bytes() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    let filled = web_sys::window()
        .and_then(|window| window.crypto().ok())
        .is_some_and(|crypto| crypto.get_random_values_with_u8_array(&mut bytes).is_ok());
    if !filled {
        for byte in &mut bytes {
            // The top eight bits of the fraction of a number uniformly random in [0, 1).
            let fraction = js_sys::Math::random().to_bits() >> 44;
            *byte = u8::try_from(fraction & 0xff).unwrap_or_default();
        }
    }
    bytes
}

/// Resolves after a timer of `ms` milliseconds: one browser task or later.
pub fn delay(ms: u32) -> Reply<()> {
    Box::pin(async move {
        let promise =
            js_sys::Promise::new(
                &mut |resolve: js_sys::Function, _reject| match web_sys::window() {
                    Some(window) => {
                        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                            &resolve,
                            i32::try_from(ms).unwrap_or(i32::MAX),
                        );
                    }
                    None => {
                        let _ = resolve.call0(&JsValue::NULL);
                    }
                },
            );
        JsFuture::from(promise)
            .await
            .map(|_| ())
            .map_err(|error| js_text(&error))
    })
}

/// A reply that is there already.
fn ready<T: 'static>(value: Result<T, String>) -> Reply<T> {
    Box::pin(std::future::ready(value))
}

/// A JS error value as text: `"<Name>: <message>"` for a `DOMException`.
fn js_text(value: &JsValue) -> String {
    if let Some(text) = value.as_string() {
        return text;
    }
    let field = |key: &str| {
        js_sys::Reflect::get(value, &JsValue::from_str(key))
            .ok()
            .and_then(|v| v.as_string())
    };
    match (field("name"), field("message")) {
        (Some(name), Some(message)) if !message.is_empty() => format!("{name}: {message}"),
        (_, Some(message)) if !message.is_empty() => message,
        (Some(name), _) => name,
        _ => "unknown IndexedDB error".to_string(),
    }
}
