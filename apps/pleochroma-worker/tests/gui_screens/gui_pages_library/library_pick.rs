//! The Library page checks the file the picker returned before it saves it as the library.

use crate::gui_parts::{expect, until, window};
use pleochroma_worker::{
    control::backend::CoordinatorState,
    gui::{
        app::{ActiveBackend, LibraryState},
        pages::{
            self,
            library::{self, LibrarySaver},
        },
        util::timer,
    },
    test_support::{TempDir, gui::FakeBackend, server::empty_library},
};
use slint::ComponentHandle;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use uiprobe::prelude::*;

/// A saver that records what it was asked to store.
fn recorder() -> (LibrarySaver, Arc<Mutex<Vec<Option<PathBuf>>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    let saver: LibrarySaver = Arc::new(move |choice| {
        pleochroma_worker::blocks::lock::lock(&seen).push(choice);
        Ok(())
    });
    (saver, calls)
}

/// A file that is no design library is refused with a reason and the saver is never called.
pub(super) fn a_file_that_is_no_library_is_not_saved() -> Result<(), Finding> {
    let dir = TempDir::new("pga2-library-notes");
    let notes = dir.join("notes.db");
    std::fs::write(&notes, "this is not a database")
        .map_err(|e| Finding::simple("pick", e.to_string()))?;
    let (saver, calls) = recorder();
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    let window = window(4)?;
    library::wire_with(&window, &active, Arc::clone(&saver));
    let state = window.global::<LibraryState>();
    library::check_then_save(&window, &active, notes, &saver);
    until("the page says why the file is refused", || {
        !state.get_error().is_empty()
    })?;
    expect(
        state.get_error().contains("not a design library"),
        "the reason does not say the file is no library",
    )?;
    expect(
        pleochroma_worker::blocks::lock::lock(&calls).is_empty(),
        "a file that is no library was saved as the library",
    )?;
    expect(
        !state.get_restart_pending(),
        "a refused file asked for a restart",
    )
}

/// A real library passes the check, reaches the saver as the very path, and asks for a restart.
pub(super) fn a_library_is_saved_after_the_check() -> Result<(), Finding> {
    let dir = TempDir::new("pga2-library-good");
    let library_file = empty_library(&dir, "library.sqlite");
    let (saver, calls) = recorder();
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    let window = window(4)?;
    library::wire_with(&window, &active, Arc::clone(&saver));
    let state = window.global::<LibraryState>();
    // The timer keeps its source even after a previous window stops its feed.
    // Deliver the post-save refresh to this Library page on this backend.
    pages::wire_page_source(&window);
    timer::start_feed(Duration::from_millis(200), &active);
    let shown = library_file.to_string_lossy().into_owned();
    library::check_then_save(&window, &active, library_file.clone(), &saver);
    until("the checked library reaches the saver", || {
        !pleochroma_worker::blocks::lock::lock(&calls).is_empty()
    })?;
    expect(
        *pleochroma_worker::blocks::lock::lock(&calls) == [Some(library_file)],
        "the saver got another choice than the picked file",
    )?;
    until("the page asks for a restart", || {
        state.get_restart_pending() && state.get_pending_text().as_str() == shown.as_str()
    })
}
