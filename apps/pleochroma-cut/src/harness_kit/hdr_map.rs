//! Loads an HDR map the way the cutter does.

use crate::{MainWindow, ViewportModel, harness_support};
use slint::ComponentHandle;
use std::path::PathBuf;

/// Loads the HDR map at `path` through "Choose...", the one way the cutter has: the file dialog
/// answers with it.
pub fn choose_hdr_map(ui: &MainWindow, path: impl Into<PathBuf>) {
    harness_support::queue_picker_path(path);
    ui.global::<ViewportModel>().invoke_env_map_choose();
}
