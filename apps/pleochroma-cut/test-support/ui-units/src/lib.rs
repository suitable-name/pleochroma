//! Helpers for testing desktop UI behavior. Test decisions in plain Rust, component behavior
//! in a window containing one shipped component, and handler wiring in the app's own windows.

slint::include_modules!();

mod drive;
mod focus;
mod thread;

pub use drive::{
    Calls, click, click_at, exists, exists_id, find, find_id, keys, pump, right_click, type_text,
    wheel,
};
pub use focus::{
    close_popups, context_menu_is_open, element_holds_keyboard, focus_path, holds_focus,
    keyboard_is_held, step_focus,
};
pub use i_slint_backend_testing::{AccessibleLiveness, AccessibleRole, ElementHandle};
pub use thread::on_ui_thread;

/// Resizes a unit window to `width` x `height` logical pixels and processes the changes.
///
/// The unit declares `unit_width` and `unit_height` and takes its size from them: Slint does not
/// move a window whose width and height are fixed values.
#[macro_export]
macro_rules! resize {
    ($ui:expr, $width:expr, $height:expr) => {{
        use ::slint::ComponentHandle as _;
        let (width, height): (f32, f32) = ($width, $height);
        let ui = &$ui;
        ui.set_unit_width(width);
        ui.set_unit_height(height);
        ui.window()
            .set_size(::slint::LogicalSize::new(width, height));
        $crate::pump(0);
    }};
}
