//! The small-screen layout default, which a scenario cannot reach through a monitor.

use crate::MainWindow;

/// Applies the layout default of a window `height` logical pixels high, as the start does.
///
/// `touched` is the stored flag that says the cutter chose the layout.
pub fn small_screen_layout(ui: &MainWindow, touched: bool, height: f32) {
    crate::gui::apply_small_screen_layout_default(ui, touched, height);
}
