//! The app shell: the wasm entry point, [`start`] (which the page tests call too), the
//! shared [`Ctx`] every callback holds, and the submodules that hold state, refresh the UI
//! and persist it.
//!
//! # Single-threaded by construction
//!
//! `wasm32-unknown-unknown` (no `atomics`) has one thread: every callback and every
//! `.await` runs on it, so `Rc<RefCell<..>>` is the right container. The one rule
//! that still matters: never hold a `RefCell` borrow across an `.await` or across
//! anything that pumps the Slint event loop -- the `push_*` functions take `&WebApp`
//! and are called after the mutation's borrow ends.
//!
//! # "Using exceptions for control flow"
//!
//! winit's web backend prints this notice once at start-up on every Slint web app:
//! `EventLoop::run` never returns on the web, and winit unwinds out of it with a
//! JS exception on purpose. It is expected, not an error.

pub mod callbacks;
pub mod custom_library;
pub mod diagnostics;
pub mod glossary;
mod keyboard_home;
pub mod persist;
pub mod push;
pub mod settings;
pub mod solve;
pub mod stamp;
pub mod state;
pub mod unload;
pub mod view_solve;

use crate::AppWindow;
use slint::{ComponentHandle, Timer};
use state::WebApp;
use std::{cell::RefCell, rc::Rc, time::Duration};

/// The timers the shell restarts rather than recreates (restarting the SAME
/// `Timer` is what makes a debounce debounce).
#[derive(Default)]
pub struct Timers {
    /// Hides an info/success toast after a few seconds.
    pub toast: Timer,
    /// Debounces `sessionStorage` writes (see [`persist::PERSIST_DEBOUNCE`]).
    pub persist: Timer,
    /// Debounces render-view resizes (see
    /// [`crate::render::viewport::RESIZE_DEBOUNCE`]).
    pub resize: Timer,
}

/// What every callback holds: the window (weakly), the state, the timers.
#[derive(Clone)]
pub struct Ctx {
    /// The window; `upgrade()` fails only once the page is going away.
    pub ui: slint::Weak<AppWindow>,
    /// The one [`WebApp`].
    pub state: Rc<RefCell<WebApp>>,
    /// Shared timers.
    pub timers: Rc<Timers>,
}

/// Milliseconds since the page's time origin as a [`Duration`] -- the monotonic
/// clock `EditorSession::apply_coalescing`/`nudge_angles` take for undo coalescing
/// (`std::time::Instant` panics on the web). Zero if `performance` is missing.
#[must_use]
pub fn coalesce_now() -> Duration {
    crate::platform::monotonic()
}

/// Fills the New Design gallery from `pleochroma_editor::templates::gallery_cards`, in the
/// dialog's section order (see `editor::new_design::push_cards`).
fn push_template_cards(ui: &AppWindow) {
    crate::editor::new_design::push_cards(ui);
}

/// Builds the app on the new window `ui`: restores what the browser kept, wires every
/// callback and starts the background loads. The caller keeps the returned [`Ctx`] for as
/// long as the page lives (it holds the timers).
#[must_use]
pub fn start(ui: &AppWindow) -> Ctx {
    let settings = persist::restore_settings();
    let mut web_app = WebApp::new(settings);
    web_app.auto_solve_budget_ms = persist::restore_auto_solve_budget();
    web_app.preferences = persist::restore_preferences();
    web_app.faceting_machine = persist::restore_faceting_machine();
    let ctx = Ctx {
        ui: ui.as_weak(),
        state: Rc::new(RefCell::new(web_app)),
        timers: Rc::new(Timers::default()),
    };

    push_template_cards(ui);
    callbacks::wire(ui, &ctx);
    glossary::wire(ui, &ctx);
    keyboard_home::watch(ui);
    crate::editor::wire(ui, &ctx);
    // Right after the saved color variants (read in the settings wire): the custom-material
    // library.
    custom_library::load(&ctx);
    crate::views::wire(ui, &ctx);
    crate::render::wire(ui, &ctx);
    crate::metrics::wire(ui, &ctx);
    crate::io::drop::install_drop_target(&ctx);
    unload::install(&ctx);
    persist::restore_design(&ctx);
    // After the design's restore has its place at the database.
    crate::render::jobs::wire(ui, &ctx);
    push::push_all(ui, &ctx.state.borrow());
    // After the design is back: the restored step's goal is judged against it.
    crate::editor::guide::restore(&ctx);
    solve::auto_solve(&ctx);

    // After `wire`: sizing the window fires `render-size-changed`, whose handler
    // must already be registered.
    crate::render::viewport::track_browser_viewport(ui);
    ctx
}

/// The wasm entry point, run once when the module has instantiated.
///
/// # Errors
///
/// The window could not be created or its event loop could not start (no canvas
/// or WebGL context); surfaced to `console.error` by wasm-bindgen.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn main() -> Result<(), wasm_bindgen::JsValue> {
    crate::platform::console::install();

    let ui = AppWindow::new().map_err(|e| {
        crate::platform::page::show_fatal(&format!(
            "Pleochroma Web could not start: {e}. It needs a browser with WebGL2 enabled \
             (hardware acceleration on); try a current Chrome, Edge, Firefox or Safari."
        ));
        wasm_bindgen::JsValue::from_str(&e.to_string())
    })?;
    let _ctx = start(&ui);

    ui.run().map_err(|e| {
        crate::platform::page::show_fatal(&format!(
            "Pleochroma Web stopped: {e}. Reload the page."
        ));
        wasm_bindgen::JsValue::from_str(&e.to_string())
    })?;
    Ok(())
}
