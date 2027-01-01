//! The window, its document and their events.
//!
//! Every listener lives for the page's lifetime: its closure is leaked with `forget()`.

use wasm_bindgen::{JsCast, JsValue, closure::Closure};

use super::files::Picked;

/// The browser viewport in CSS pixels: `documentElement.client*` first (it excludes
/// scrollbar gutters), `window.inner*` second, 1100 x 700 when both read zero.
///
/// Both read zero before the first layout, or in an offscreen embedding.
#[must_use]
pub fn size() -> (f64, f64) {
    let (mut w, mut h) = (1100.0_f64, 700.0_f64);
    if let Some(win) = web_sys::window() {
        let doc_el = win.document().and_then(|d| d.document_element());
        let from_doc = doc_el.map(|e| (f64::from(e.client_width()), f64::from(e.client_height())));
        let from_win = || {
            let iw = win.inner_width().ok().and_then(|v| v.as_f64());
            let ih = win.inner_height().ok().and_then(|v| v.as_f64());
            iw.zip(ih)
        };
        if let Some((dw, dh)) = from_doc.filter(|(dw, dh)| *dw > 0.0 && *dh > 0.0) {
            w = dw;
            h = dh;
        } else if let Some((iw, ih)) = from_win().filter(|(iw, ih)| *iw > 0.0 && *ih > 0.0) {
            w = iw;
            h = ih;
        }
    }
    (w, h)
}

/// The browser's device pixel ratio, `1.0` when no window is available.
#[must_use]
pub fn device_pixel_ratio() -> f64 {
    web_sys::window().map_or(1.0, |win| win.device_pixel_ratio())
}

/// `navigator.userAgent`; empty when it cannot be read.
#[must_use]
pub fn user_agent() -> String {
    web_sys::window()
        .and_then(|window| window.navigator().user_agent().ok())
        .unwrap_or_default()
}

/// `navigator.hardwareConcurrency`, `1.0` when no window is available.
#[must_use]
pub fn hardware_concurrency() -> f64 {
    web_sys::window().map_or(1.0, |window| window.navigator().hardware_concurrency())
}

/// Whether the browser has WebGPU (`navigator.gpu`).
#[must_use]
pub fn has_webgpu() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let navigator: JsValue = window.navigator().into();
    js_sys::Reflect::get(&navigator, &JsValue::from_str("gpu"))
        .is_ok_and(|gpu| !gpu.is_undefined() && !gpu.is_null())
}

/// Calls `call` on every browser `resize` (the window's one `onresize` handler).
pub fn on_resize(call: impl Fn() + 'static) {
    let on_resize = Closure::wrap(Box::new(call) as Box<dyn Fn()>);
    if let Some(win) = web_sys::window() {
        win.set_onresize(Some(on_resize.as_ref().unchecked_ref()));
    }
    on_resize.forget();
}

/// Accepts file drops on the page's `<canvas id="canvas">`, the element Slint renders into,
/// and calls `call` with the dropped files (never with none).
///
/// `dragover` is accepted (`preventDefault`, or the browser navigates to the file instead).
///
/// # Errors
///
/// The sentence to log when there is no canvas or a listener cannot be installed.
pub fn on_drop(call: impl Fn(Vec<Picked>) + 'static) -> Result<(), String> {
    let Some(canvas) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("canvas"))
    else {
        return Err("no #canvas element; drag-and-drop is unavailable".to_owned());
    };

    let on_dragover = Closure::wrap(Box::new(|event: web_sys::DragEvent| {
        event.prevent_default();
        if let Some(transfer) = event.data_transfer() {
            transfer.set_drop_effect("copy");
        }
    }) as Box<dyn FnMut(web_sys::DragEvent)>);
    let on_drop = Closure::wrap(Box::new(move |event: web_sys::DragEvent| {
        event.prevent_default();
        let Some(list) = event.data_transfer().and_then(|dt| dt.files()) else {
            return;
        };
        let files: Vec<Picked> = (0..list.length())
            .filter_map(|i| list.get(i))
            .map(Picked::dropped)
            .collect();
        if !files.is_empty() {
            call(files);
        }
    }) as Box<dyn FnMut(web_sys::DragEvent)>);

    let target: &web_sys::EventTarget = canvas.as_ref();
    let added = target
        .add_event_listener_with_callback("dragover", on_dragover.as_ref().unchecked_ref())
        .and_then(|()| {
            target.add_event_listener_with_callback("drop", on_drop.as_ref().unchecked_ref())
        });
    on_dragover.forget();
    on_drop.forget();
    added.map_err(|_| "could not install the drag-and-drop listeners".to_owned())
}

/// Adds `listener` to the window's `event`; without a window there is nothing to listen to.
fn listen<E>(event: &str, listener: Closure<dyn FnMut(E)>) -> Result<(), String>
where
    E: wasm_bindgen::convert::FromWasmAbi + 'static,
{
    let Some(window) = web_sys::window() else {
        return Ok(());
    };
    let added = window.add_event_listener_with_callback(event, listener.as_ref().unchecked_ref());
    listener.forget();
    added.map_err(|_| format!("could not listen to {event}"))
}

/// Calls `ask` on `beforeunload`; a message makes the browser ask before the page is left.
///
/// # Errors
///
/// The listener cannot be installed.
pub fn on_unload(ask: impl Fn() -> Option<&'static str> + 'static) -> Result<(), String> {
    listen(
        "beforeunload",
        Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            let Some(message) = ask() else {
                return;
            };
            // Standard browsers ask on `preventDefault`; older ones need a `returnValue`.
            event.prevent_default();
            if let Some(event) = event.dyn_ref::<web_sys::BeforeUnloadEvent>() {
                event.set_return_value(message);
            }
        }),
    )
}

/// Calls `call` on `pagehide`.
///
/// # Errors
///
/// The listener cannot be installed.
pub fn on_pagehide(call: impl Fn() + 'static) -> Result<(), String> {
    listen(
        "pagehide",
        Closure::<dyn FnMut(web_sys::Event)>::new(move |_event: web_sys::Event| call()),
    )
}

/// Calls `call` on `pageshow`, with whether the page came from the back/forward cache.
///
/// # Errors
///
/// The listener cannot be installed.
pub fn on_pageshow(call: impl Fn(bool) + 'static) -> Result<(), String> {
    listen(
        "pageshow",
        Closure::<dyn FnMut(web_sys::PageTransitionEvent)>::new(
            move |event: web_sys::PageTransitionEvent| call(event.persisted()),
        ),
    )
}

/// Replaces the (blank) page with `text`, for a failure before the app's own window exists
/// (no WebGL, a canvas that is missing) where nothing else could tell the reader why the
/// page is empty. The message is plain text.
pub fn show_fatal(text: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let (Some(body), Ok(note)) = (document.body(), document.create_element("div")) else {
        return;
    };
    note.set_text_content(Some(text));
    let _ = note.set_attribute(
        "style",
        "position:fixed;inset:0;display:flex;align-items:center;justify-content:center;\
         padding:24px;box-sizing:border-box;text-align:center;font:16px sans-serif;\
         color:#f1f5f9;background:#1b1b1f;",
    );
    let _ = body.append_child(&note);
}
