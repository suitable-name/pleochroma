//! The window and its events: what a test sets, and the listeners it fires.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use pleochroma_web_core::host::native::workers;

use super::files::Picked;

/// The window a new page has, in CSS pixels.
pub const DEFAULT_SIZE: (u32, u32) = (1280, 800);

type Call = Rc<dyn Fn()>;
type Dropped = Rc<dyn Fn(Vec<Picked>)>;
type Ask = Rc<dyn Fn() -> Option<&'static str>>;
type Shown = Rc<dyn Fn(bool)>;

#[derive(Default)]
struct Page {
    size: Option<(u32, u32)>,
    webgpu: bool,
    resize: Vec<Call>,
    drop: Vec<Dropped>,
    unload: Vec<Ask>,
    pagehide: Vec<Call>,
    pageshow: Vec<Shown>,
    /// The events the browser refuses a listener for, and why; set by a test.
    refused: BTreeMap<String, String>,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::default();
}

/// The window's size in CSS pixels.
#[must_use]
pub fn size() -> (f64, f64) {
    let (width, height) = PAGE.with_borrow(|page| page.size).unwrap_or(DEFAULT_SIZE);
    (f64::from(width), f64::from(height))
}

/// `devicePixelRatio`: one.
#[must_use]
pub const fn device_pixel_ratio() -> f64 {
    1.0
}

/// `navigator.userAgent`.
#[must_use]
pub fn user_agent() -> String {
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 \
     Safari/537.36"
        .to_owned()
}

/// `navigator.hardwareConcurrency`, the same one the Worker pool sees.
#[must_use]
pub fn hardware_concurrency() -> f64 {
    workers::hardware_concurrency().unwrap_or(1.0)
}

/// Whether the browser has WebGPU.
#[must_use]
pub fn has_webgpu() -> bool {
    PAGE.with_borrow(|page| page.webgpu)
}

/// Calls `call` whenever the window is resized.
pub fn on_resize(call: impl Fn() + 'static) {
    PAGE.with_borrow_mut(|page| page.resize.push(Rc::new(call)));
}

/// The browser refuses every later listener for `event` (`drop`, `beforeunload`,
/// `pagehide` or `pageshow`), for `reason`.
pub fn refuse_listener(event: &str, reason: &str) {
    PAGE.with_borrow_mut(|page| page.refused.insert(event.to_owned(), reason.to_owned()));
}

/// `Err` with the reason given to [`refuse_listener`] for `event`.
fn allowed(event: &str) -> Result<(), String> {
    PAGE.with_borrow(|page| page.refused.get(event).cloned())
        .map_or(Ok(()), Err)
}

/// Calls `call` with the files dropped on the window.
///
/// # Errors
///
/// Natively only the reason given to [`refuse_listener`].
pub fn on_drop(call: impl Fn(Vec<Picked>) + 'static) -> Result<(), String> {
    allowed("drop")?;
    PAGE.with_borrow_mut(|page| page.drop.push(Rc::new(call)));
    Ok(())
}

/// Calls `ask` before the page is left; a message asks the user to confirm.
///
/// # Errors
///
/// Natively only the reason given to [`refuse_listener`].
pub fn on_unload(ask: impl Fn() -> Option<&'static str> + 'static) -> Result<(), String> {
    allowed("beforeunload")?;
    PAGE.with_borrow_mut(|page| page.unload.push(Rc::new(ask)));
    Ok(())
}

/// Calls `call` when the page is hidden for good.
///
/// # Errors
///
/// Natively only the reason given to [`refuse_listener`].
pub fn on_pagehide(call: impl Fn() + 'static) -> Result<(), String> {
    allowed("pagehide")?;
    PAGE.with_borrow_mut(|page| page.pagehide.push(Rc::new(call)));
    Ok(())
}

/// Calls `call` when the page is shown, with whether it came from the back/forward cache.
///
/// # Errors
///
/// Natively only the reason given to [`refuse_listener`].
pub fn on_pageshow(call: impl Fn(bool) + 'static) -> Result<(), String> {
    allowed("pageshow")?;
    PAGE.with_borrow_mut(|page| page.pageshow.push(Rc::new(call)));
    Ok(())
}

/// Resizes the window and tells the listeners.
pub fn resize(width: u32, height: u32) {
    // Listeners run with no borrow held: they may register another.
    let listeners = PAGE.with_borrow_mut(|page| {
        page.size = Some((width, height));
        page.resize.clone()
    });
    for listener in listeners {
        listener();
    }
}

/// Drops `files` on the window.
pub fn drop_files(files: &[Picked]) {
    let listeners = PAGE.with_borrow(|page| page.drop.clone());
    for listener in listeners {
        listener(files.to_vec());
    }
}

/// Tries to leave the page: the message the user would be asked to confirm.
#[must_use]
pub fn ask_unload() -> Option<&'static str> {
    let listeners = PAGE.with_borrow(|page| page.unload.clone());
    listeners.iter().find_map(|ask| ask())
}

/// Fires `pagehide`.
pub fn hide() {
    let listeners = PAGE.with_borrow(|page| page.pagehide.clone());
    for listener in listeners {
        listener();
    }
}

/// Fires `pageshow`.
pub fn show(persisted: bool) {
    let listeners = PAGE.with_borrow(|page| page.pageshow.clone());
    for listener in listeners {
        listener(persisted);
    }
}

/// Forgets the listeners, which hold the app's state.
pub(super) fn close() {
    // Dropped after the borrow has ended.
    drop(PAGE.take());
}
