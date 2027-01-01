//! Building and fully wiring a `MainWindow`, and the RAII handle that keeps its
//! render thread/settings-autosave/remote-rendering polling alive.

#[cfg(test)]
mod blocked_start_tests;
mod callbacks;
pub(in crate::gui) mod custom_catalog;
mod library_session;
mod settings_recovery;
mod state;

#[cfg(feature = "ui-harness")]
pub use state::{HarnessResult, HarnessViewReceiver, harness_push_view_metrics};

use crate::{
    EditorModel, MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::render,
    settings::SettingsPersister,
};
use callbacks::{
    setup_auto_solve_budget_callbacks, setup_editor, setup_library_callbacks,
    setup_remote_and_batch, setup_render_callbacks, setup_solid_view_mode_callbacks,
    setup_without_library,
};
use slint::ComponentHandle;
use state::{
    apply_custom_materials, apply_settings, create_solid_view, library_path_to_remember,
    load_settings, spawn_viewport_render_thread,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// The file the open library handle reports (`Database::path`), kept so every second
/// (read-only) connection opens the file the handle really has open. `None` while no library is
/// open or for an explicitly in-memory library.
static LIBRARY_PATH: Mutex<Option<String>> = Mutex::new(None);

/// The file the open design library reads from, as its handle reports it. Background
/// searches and loads open their own read-only
/// connections to it (`Database::with_read_connection_for`), hence `pub(in crate::gui)`.
pub(in crate::gui) fn db_path() -> Option<String> {
    LIBRARY_PATH
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The file a reader opens its own connection to, so that it never takes the shared lock.
///
/// [`db_path`], except in unit tests: their databases are temp files of their own and
/// `db_path` may name the file another test's window opened. A test that needs the reader
/// hands the path of its file to the function it tests.
pub(in crate::gui) fn reader_path() -> Option<String> {
    if cfg!(test) { None } else { db_path() }
}

/// Runs `work` on another thread while this one holds `db`'s lock, for the tests that show a
/// read does not wait for it.
///
/// `None` when `work` did not answer while the lock was held. The limit only ends a failing
/// run (work that takes the held lock never answers); the lock is released before the thread
/// is joined, so such a run fails instead of hanging.
#[cfg(test)]
pub(in crate::gui) fn answer_while_locked<T: Send>(
    db: &Mutex<pleochroma_vault::db::sqlite::Database>,
    work: impl FnOnce() -> T + Send,
) -> Option<T> {
    let held = db.lock().unwrap_or_else(PoisonError::into_inner);
    std::thread::scope(|scope| {
        let (send, received) = std::sync::mpsc::channel();
        scope.spawn(move || send.send(work()));
        let answer = received
            .recv_timeout(std::time::Duration::from_secs(60))
            .ok();
        drop(held);
        answer
    })
}

/// Remembers the path the opened library handle reports, for [`db_path`].
fn remember_library_path(path: Option<String>) {
    *LIBRARY_PATH.lock().unwrap_or_else(PoisonError::into_inner) = path;
}

/// Keeps the main window, settings writer and remote timer alive through the event loop.
pub struct MainWindowHandle {
    pub ui: MainWindow,
    pub(super) settings_store: Arc<SettingsPersister>,
    _remote_rendering_timer: Rc<RefCell<Option<slint::Timer>>>,
}

/// Builds the desktop window, deferring library-dependent callbacks if it first needs
/// the user's permission to open a temporary vault.
///
/// # Errors
///
/// Returns window construction or settings writer startup errors.
pub fn build_main_window() -> anyhow::Result<MainWindowHandle> {
    super::window_release::release_window_state();
    remember_library_path(None);
    let ui = MainWindow::new()?;
    super::keyboard_home::watch(&ui);
    super::messages::install(&ui);
    super::commands::install_command_model(&ui);
    super::menu_text::install(&ui);
    super::commands::install_navigation(&ui);
    let settings_store = load_settings(&ui)?;
    // The render context for the 3D viewport. It needs no library, and several Preferences
    // switches write into it.
    let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
    #[cfg(feature = "ui-harness")]
    crate::harness_support::register_render_context(&ui, &render_ctx);
    setup_without_library(&ui, &render_ctx, &settings_store);
    let remote_timer = Rc::new(RefCell::new(None));
    let timer_slot = Rc::clone(&remote_timer);
    let settings = Arc::clone(&settings_store);
    library_session::start(&ui, move |ui, db| {
        *timer_slot.borrow_mut() = Some(wire_runtime(ui, db, &render_ctx, &settings));
    });
    Ok(MainWindowHandle {
        ui,
        settings_store,
        _remote_rendering_timer: remote_timer,
    })
}

fn wire_runtime(
    ui: &MainWindow,
    db: pleochroma_vault::db::sqlite::Database,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) -> slint::Timer {
    remember_library_path(library_path_to_remember(&db));
    let db = Arc::new(Mutex::new(db));
    // The callbacks wired below reach the library over the desk.
    crate::gui::vault_desk::install(&db);

    // The editor is always built, so `EditorModel.enabled` is `true`. The Tiers tab and
    // other components read it as their guard.
    ui.global::<EditorModel>().set_enabled(true);

    // The UI harness checks after each shutdown whether the window and this handle were freed.
    #[cfg(feature = "ui-harness")]
    crate::harness_support::register_window(ui, &db);

    // The long jobs hold the picture through this context.
    crate::gui::render::render_hold::install(render_ctx);
    let solid = create_solid_view(ui, render_ctx);
    #[cfg(feature = "ui-harness")]
    crate::harness_support::register_solid_preview(&solid.preview_state);

    // The library being browsed: the local database, or a remote worker. Starts local.
    let library_source: Arc<Mutex<LibrarySource>> = Arc::new(Mutex::new(LibrarySource::default()));
    #[cfg(feature = "ui-harness")]
    crate::harness_support::register_library_source(&library_source);

    let own_materials = apply_custom_materials(ui, &db, render_ctx);
    // The planner's "Use Color" needs the render context to select the material.
    crate::gui::rough_colour::adopt_link::register_render_context(render_ctx);
    apply_settings(ui, render_ctx, settings_store, &own_materials);

    // Render visibility: outer tab change wiring -- see `render_visibility`'s module doc
    // comment.
    render::render_visibility::setup_render_visibility_callbacks(ui, render_ctx);
    // `render_ctx.suspend.tab_visible` still holds its default `true`, but the picture starts in
    // the Solid view, which is not traced. Without this call the hidden trace would run until a
    // tab was touched. It runs once, after every signal that
    // `render_visibility::render_is_visible` reads is in place.
    render::render_visibility::recompute_tab_visible(ui, render_ctx);

    spawn_viewport_render_thread(ui, render_ctx);

    // The material editor dialog's drafts, shared by the dialog, the Color Pattern editor and
    // the editor's color dialog rows; owned by this window's callbacks.
    let drafts = crate::gui::optics::draft_session::DraftSession::default();
    // The harness reaches this window's Color Pattern editor through its drafts (weakly).
    #[cfg(feature = "ui-harness")]
    crate::harness_support::register_drafts(&drafts);
    setup_render_callbacks(ui, &db, render_ctx, settings_store, &solid, &drafts);
    setup_library_callbacks(
        ui,
        &db,
        &library_source,
        render_ctx,
        settings_store,
        &solid.preview_state,
    );
    setup_editor(ui, &db, &library_source, render_ctx, &solid, &drafts);
    // The lighting a design remembers for itself (Lighting tab buttons + the hook the
    // editor calls when a design opens, see `render::design_lighting`).
    render::design_lighting::setup_design_lighting_callbacks(ui, render_ctx, settings_store);
    setup_solid_view_mode_callbacks(ui, render_ctx, settings_store, &solid.preview_state);
    setup_auto_solve_budget_callbacks(ui, settings_store);
    let remote_rendering_timer =
        setup_remote_and_batch(ui, &db, &library_source, render_ctx, settings_store, &drafts);
    super::window_close::setup(ui, render_ctx, settings_store, &drafts);
    crate::gui::material_reference::setup(ui, render_ctx);

    // The app opens on the Design place in Solid mode (the start-up settings push sets the mode).
    // The announcement runs after every handler is connected, so the visibility gate and the
    // first redraw see the real view.
    render::render_visibility::announce_startup(ui, render_ctx, &solid.preview_state);
    // Rows an older library lacks, mended in the background once the window is up.
    super::library::repairs::start(ui, &db, &library_source);

    // From here on this thread only asks. The start-up above is not held to that.
    crate::gui::window_thread::mark();
    remote_rendering_timer
}
