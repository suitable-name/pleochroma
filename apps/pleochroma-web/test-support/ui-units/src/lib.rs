//! Small windows around single components of the browser app, and the helpers that drive them.
//!
//! The windows are in `ui/`; the helpers are those of the desktop's unit windows.

slint::include_modules!();

pub use pleochroma_cut_ui_units::{
    AccessibleLiveness, AccessibleRole, Calls, ElementHandle, click, click_at,
    element_holds_keyboard, exists, find, find_id, focus_path, holds_focus, keyboard_is_held, keys,
    on_ui_thread, pump, resize, step_focus, type_text, wheel,
};
