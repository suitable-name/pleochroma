//! The shell's own console lines, each marked with the app's name. The panic hook and the
//! subscriber for the shared crates' `tracing` events belong to `platform::console`.

use crate::platform::console;

/// One `pleochroma-web: <message>` line on `console.info`.
pub fn console_note(message: &str) {
    console::info(&format!("pleochroma-web: {message}"));
}

/// One `pleochroma-web: <message>` line on `console.warn`.
pub fn console_warn(message: &str) {
    console::warn(&format!("pleochroma-web: {message}"));
}
