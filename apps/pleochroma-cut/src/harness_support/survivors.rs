//! Weak window registrations and checks for surviving handles.

use crate::{
    bridge::render_thread::RenderContext,
    gui::solid_preview::preview_state::SolidPreviewState,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicUsize, Ordering},
    },
};

/// What the harness remembers of the main window built last: weak handles, so remembering them
/// keeps nothing alive.
pub(super) struct Registered {
    pub(super) database: Weak<Mutex<Database>>,
    pub(super) window: slint::Weak<crate::MainWindow>,
    /// The window's material editor drafts, which hold its Color Pattern editor.
    pub(super) drafts: Option<crate::gui::HarnessWeakDrafts>,
    /// The window's render context, which knows the scene of the traced picture.
    pub(super) render_ctx: Option<Weak<Mutex<RenderContext>>>,
    pub(super) solid_preview: Option<Weak<SolidPreviewState>>,
    /// The window's editor state (`Any`, because its type is not visible here).
    pub(super) editor_state: Option<std::rc::Weak<dyn std::any::Any>>,
}

thread_local! {
    /// The main window built last (UI thread only).
    pub(super) static REGISTERED: RefCell<Option<Registered>> = const { RefCell::new(None) };
}

/// Shutdowns after which the window or the database handle still lived.
static SHUTDOWNS_WITH_SURVIVORS: AtomicUsize = AtomicUsize::new(0);

/// How many survivor lines [`report_shutdown_leftovers`] prints before it only counts.
const SURVIVOR_LINES_PRINTED: usize = 3;

/// Called by `gui::build_main_window` once the design library is open: remembers weak handles
/// to the window and the shared database, so the harness can tell after a shutdown whether
/// either is still alive. The render context registered for this window stays.
pub fn register_window(ui: &crate::MainWindow, database: &Arc<Mutex<Database>>) {
    let render_ctx = REGISTERED.with(|cell| {
        cell.borrow_mut()
            .take()
            .and_then(|registered| registered.render_ctx)
    });
    let registered = Registered {
        database: Arc::downgrade(database),
        window: ui.as_weak(),
        drafts: None,
        render_ctx,
        solid_preview: None,
        editor_state: None,
    };
    REGISTERED.with(|cell| *cell.borrow_mut() = Some(registered));
    super::hover_diagnostics::clear_last_planned();
}

/// Called by `gui::build_main_window` once the window's drafts exist: remembers them weakly, so
/// the harness can reach the window's Color Pattern editor.
pub fn register_drafts(drafts: &crate::gui::HarnessDrafts) {
    REGISTERED.with(|cell| {
        if let Some(registered) = cell.borrow_mut().as_mut() {
            registered.drafts = Some(drafts.downgrade());
        }
    });
}

/// Called by the editor's setup once its state exists: remembers it weakly, so the harness can
/// tell after a shutdown whether it is still alive.
pub fn register_editor_state(state: std::rc::Weak<dyn std::any::Any>) {
    REGISTERED.with(|cell| {
        if let Some(registered) = cell.borrow_mut().as_mut() {
            registered.editor_state = Some(state);
        }
    });
}

/// Whether every holder of the last window's editor state let go.
///
/// `true` when no window was built. UI thread only.
#[must_use]
pub fn editor_state_released() -> bool {
    REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.editor_state.as_ref())
            .is_none_or(|state| state.strong_count() == 0)
    })
}

/// The drafts of the window built last, while it lives.
pub(super) fn registered_drafts() -> Option<crate::gui::HarnessDrafts> {
    REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.drafts.as_ref())
            .and_then(crate::gui::HarnessWeakDrafts::upgrade)
    })
}

/// Sets or ends (`on`) the final-picture handoff of the window built last.
///
/// It is the state the orchestrator sets for a `DisplayOnly` request, with the live render
/// paused so that no dispatch or scene release undoes it. Returns `false` when no window was
/// built. UI thread only.
#[must_use]
pub fn force_final_picture_handoff(on: bool) -> bool {
    let render_ctx = REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.render_ctx.as_ref())
            .and_then(Weak::upgrade)
    });
    render_ctx.is_some_and(|render_ctx| {
        let mut ctx = RenderContext::lock(&render_ctx);
        ctx.suspend.paused = true;
        ctx.remote.display_only = on;
        true
    })
}

/// `(the main window still exists, strong references to the shared database)` for the window
/// built last; `(false, 0)` when none was built. UI thread only.
fn survivors() -> (bool, usize) {
    REGISTERED.with(|cell| {
        cell.borrow().as_ref().map_or((false, 0), |registered| {
            (
                registered.window.upgrade().is_some(),
                registered.database.strong_count(),
            )
        })
    })
}

/// Whether every holder of the last window's shared database handle let go.
///
/// The database file is closed once the last holder, possibly a background thread winding
/// down, is done. `true` when no window was built. UI thread only.
#[must_use]
pub fn database_released() -> bool {
    survivors().1 == 0
}

/// Call at the end of a shutdown: reports whether the window or the database handle survived.
///
/// When one did, it prints `window alive: {bool}, database Arc strong count: {n}` (the first
/// few times, then only counts) and returns `true`. Returns `false` when everything was
/// released. UI thread only.
pub fn report_shutdown_leftovers() -> bool {
    let (window_alive, strong_count) = survivors();
    if !window_alive && strong_count == 0 {
        return false;
    }
    let seen = SHUTDOWNS_WITH_SURVIVORS.fetch_add(1, Ordering::Relaxed) + 1;
    if seen <= SURVIVOR_LINES_PRINTED {
        println!(
            "ui-harness: after shutdown - window alive: {window_alive}, \
             database Arc strong count: {strong_count}"
        );
        let holders = live_holders();
        if window_alive {
            // The window's own callbacks hold most of the database handles, so a live window
            // explains the count by itself.
            println!(
                "ui-harness:   the main window itself is alive: a strong `MainWindow` handle \
                 outlived the shutdown (a `clone_strong` kept by the caller across a relaunch, or \
                 a closure that captured the window instead of `as_weak`)"
            );
        }
        if holders.is_empty() {
            println!(
                "ui-harness:   no thread-local holder is set; the survivor is a background \
                 thread, a queued event-loop closure or a timer closure"
            );
        } else {
            println!("ui-harness:   holders still set: {}", holders.join("; "));
        }
    }
    true
}

/// The thread-local holders that are still set.
///
/// Holders of the design library handle, the editor state or a kept window (see
/// `gui::window_release::live_holders`). Empty after a complete [`super::release_window_state`].
/// UI thread only.
#[must_use]
pub fn live_holders() -> Vec<&'static str> {
    crate::gui::live_holders()
}

/// How many shutdowns so far left the window or the database handle alive.
#[must_use]
pub fn shutdowns_with_survivors() -> usize {
    SHUTDOWNS_WITH_SURVIVORS.load(Ordering::Relaxed)
}
