//! The Settings page shows the folder the log writer writes to, through the page's own refresh.

use crate::gui_parts::{expect, until, window};
use pleochroma_worker::{
    control::backend::CoordinatorState,
    gui::{
        app::{ActiveBackend, SettingsState},
        pages::settings,
    },
    settings::log::file_layer,
    test_support::{TempDir, forget_log_writer_folder, gui::FakeBackend, lock_log_writer_folder},
};
use slint::ComponentHandle;
use std::{path::Path, sync::Arc};
use uiprobe::prelude::*;

/// Puts the process back to "no log writer installed" when the check ends, also when it fails.
struct ForgetWriter;

impl Drop for ForgetWriter {
    fn drop(&mut self) {
        forget_log_writer_folder();
    }
}

/// With no writer the page says the log is not saved to a file; once a writer is installed the
/// page's refresh (it runs when the page opens) shows the folder the writer was installed with,
/// not `<data folder>/logs`.
pub(super) fn the_refresh_shows_the_folder_the_writer_writes_to() -> Result<(), Finding> {
    let _folder = lock_log_writer_folder();
    let _forget = ForgetWriter;
    forget_log_writer_folder();
    let window = window(5)?;
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    settings::wire(&window, &active);
    let state = window.global::<SettingsState>();
    state.invoke_page_opened();
    until("the page says the log is not saved to a file", || {
        state.get_log_folder().as_str() == "Not saved to a file"
    })?;

    let logs = TempDir::new("a20-log-writer");
    let writer_folder = logs.path().display().to_string();
    let _sink = file_layer(logs.path()).map_err(|e| Finding::simple("log", e))?;
    state.invoke_page_opened();
    until("the page shows the writer's folder", || {
        state.get_log_folder().as_str() == writer_folder
    })?;
    let under_data = Path::new(state.get_data_folder().as_str())
        .join("logs")
        .display()
        .to_string();
    expect(
        state.get_log_folder().as_str() != under_data,
        "the page shows <data folder>/logs, not the folder the writer writes to",
    )
}
