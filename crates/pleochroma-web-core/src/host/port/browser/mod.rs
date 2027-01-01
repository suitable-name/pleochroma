//! The browser half of the pool's port: the page's event loop, clock, console, timers and
//! `blob:` URLs, and (in `worker`) its Workers.

use std::{cell::Cell, future::Future};

use wasm_bindgen::{JsCast, closure::Closure};

mod worker;

pub use worker::WorkerHandle;

/// Runs `task` on the page's event loop.
pub fn spawn_local(task: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(task);
}

/// `performance.now()` on the page, in milliseconds (0 when unavailable).
pub fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

/// A warning in the browser console.
pub fn warn(text: &str) {
    web_sys::console::warn_1(&text.into());
}

/// An error in the browser console.
pub fn error(text: &str) {
    web_sys::console::error_1(&text.into());
}

/// `navigator.hardwareConcurrency`; `None` when there is no `window`.
pub fn hardware_concurrency() -> Option<f64> {
    web_sys::window().map(|w| w.navigator().hardware_concurrency())
}

/// A browser timer, cleared when dropped.
///
/// The value owns the callback, so it must not be dropped from inside that callback: a
/// timer that may be running is [`Self::clear`]ed and kept instead.
pub struct Timer {
    id: i32,
    repeating: bool,
    armed: Cell<bool>,
    _call: Closure<dyn FnMut()>,
}

impl Timer {
    /// Calls `call` once after `ms` milliseconds; `None` when the page has no `window` or
    /// the browser refuses the timer.
    pub fn once(ms: u32, call: impl FnMut() + 'static) -> Option<Self> {
        let call = Closure::<dyn FnMut()>::new(call);
        let id = web_sys::window()?
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                call.as_ref().unchecked_ref(),
                i32::try_from(ms).unwrap_or(i32::MAX),
            )
            .ok()?;
        Some(Self {
            id,
            repeating: false,
            armed: Cell::new(true),
            _call: call,
        })
    }

    /// Calls `call` every `ms` milliseconds; `None` as for [`Self::once`].
    pub fn every(ms: u32, call: impl FnMut() + 'static) -> Option<Self> {
        let call = Closure::<dyn FnMut()>::new(call);
        let id = web_sys::window()?
            .set_interval_with_callback_and_timeout_and_arguments_0(
                call.as_ref().unchecked_ref(),
                i32::try_from(ms).unwrap_or(i32::MAX),
            )
            .ok()?;
        Some(Self {
            id,
            repeating: true,
            armed: Cell::new(true),
            _call: call,
        })
    }

    /// Stops the timer now and keeps its callback alive.
    pub fn clear(&self) {
        if self.armed.replace(false)
            && let Some(window) = web_sys::window()
        {
            if self.repeating {
                window.clear_interval_with_handle(self.id);
            } else {
                window.clear_timeout_with_handle(self.id);
            }
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A live `blob:` URL, revoked when dropped.
pub struct CancelUrl(String);

impl CancelUrl {
    /// A fresh URL, or `None` when the browser will not make one (the job then cannot be
    /// cancelled gracefully).
    pub fn create() -> Option<Self> {
        let blob = web_sys::Blob::new().ok()?;
        web_sys::Url::create_object_url_with_blob(&blob)
            .ok()
            .map(Self)
    }

    /// The URL to hand to the Worker.
    pub fn url(&self) -> &str {
        &self.0
    }
}

impl Drop for CancelUrl {
    fn drop(&mut self) {
        let _ = web_sys::Url::revoke_object_url(&self.0);
    }
}
