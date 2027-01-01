//! The tab locks: `navigator.locks`, reached by name so that no unstable binding is needed.
//!
//! A browser without the API counts as the only tab.

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

use super::{js_text, ready};
use crate::platform::Reply;

/// A lock this page holds, until it is dropped.
#[derive(Debug)]
pub struct Held {
    /// Settles the promise the browser holds the lock for; `None` without the API.
    release: Option<Function>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(release) = &self.release {
            let _ = release.call0(&JsValue::NULL);
        }
    }
}

/// `navigator.locks` and its `request`, when the browser has them.
fn manager() -> Option<(JsValue, Function)> {
    let navigator = web_sys::window()?.navigator();
    let locks = Reflect::get(&navigator, &JsValue::from_str("locks")).ok()?;
    let request = Reflect::get(&locks, &JsValue::from_str("request"))
        .ok()?
        .dyn_into::<Function>()
        .ok()?;
    Some((locks, request))
}

/// Calls `locks.request(name, options, granted)`; `reject` hears when it fails.
fn request(name: &str, if_available: bool, granted: &JsValue, reject: &Function) {
    let Some((locks, request)) = manager() else {
        return;
    };
    let options = Object::new();
    // Setting a property of a new object cannot fail.
    let _ = Reflect::set(
        &options,
        &JsValue::from_str("ifAvailable"),
        &JsValue::from_bool(if_available),
    );
    match request.call3(&locks, &JsValue::from_str(name), &options, granted) {
        Ok(pending) => {
            let reject = reject.clone();
            let pending = Promise::from(pending);
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(error) = JsFuture::from(pending).await {
                    let _ = reject.call1(&JsValue::NULL, &error);
                }
            });
        }
        Err(error) => {
            let _ = reject.call1(&JsValue::NULL, &error);
        }
    }
}

/// Takes the lock `name` when nobody holds it (`ifAvailable`).
pub fn try_hold(name: &str) -> Reply<Option<Held>> {
    if manager().is_none() {
        return ready(Ok(Some(Held { release: None })));
    }
    let name = name.to_owned();
    Box::pin(async move {
        let promise = Promise::new(&mut |resolve: Function, reject: Function| {
            let granted = Closure::once_into_js(move |lock: JsValue| -> JsValue {
                if lock.is_null() || lock.is_undefined() {
                    let _ = resolve.call1(&JsValue::NULL, &JsValue::NULL);
                    return JsValue::UNDEFINED;
                }
                // The lock is held for as long as this promise is not settled.
                Promise::new(&mut |release: Function, _| {
                    let _ = resolve.call1(&JsValue::NULL, &release);
                })
                .into()
            });
            request(&name, true, &granted, &reject);
        });
        let answer = JsFuture::from(promise)
            .await
            .map_err(|error| js_text(&error))?;
        Ok(answer.dyn_into::<Function>().ok().map(|release| Held {
            release: Some(release),
        }))
    })
}

/// Resolves once nobody holds the lock `name`: waits for it and gives it back at once.
pub fn released(name: &str) -> Reply<()> {
    if manager().is_none() {
        return ready(Ok(()));
    }
    let name = name.to_owned();
    Box::pin(async move {
        let promise = Promise::new(&mut |resolve: Function, reject: Function| {
            let granted = Closure::once_into_js(move |_lock: JsValue| {
                let _ = resolve.call0(&JsValue::NULL);
            });
            request(&name, false, &granted, &reject);
        });
        JsFuture::from(promise)
            .await
            .map(|_| ())
            .map_err(|error| js_text(&error))
    })
}
