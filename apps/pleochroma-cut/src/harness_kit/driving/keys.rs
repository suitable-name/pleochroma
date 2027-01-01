//! Key strokes and typing through the Slint event queue.

use crate::harness_kit::app::{drain_events, pump};
use slint::{
    SharedString,
    platform::{Key, WindowEvent},
};

/// Usual settling time after a discrete key stroke.
pub const KEY_SETTLE_MS: u64 = 120;

/// Sends a key press and release and lets the app respond.
pub fn stroke(window: &slint::Window, text: impl Into<SharedString>) {
    stroke_for(window, text, KEY_SETTLE_MS);
}

/// Sends a key press and release with a caller-selected time to settle.
pub fn stroke_for(window: &slint::Window, text: impl Into<SharedString>, settle_ms: u64) {
    send_key(window, text.into());
    drain_events();
    pump(settle_ms);
}

/// Sends a key press and release while the key `held` is down.
pub fn stroke_held(
    window: &slint::Window,
    held: Key,
    text: impl Into<SharedString>,
    settle_ms: u64,
) {
    let held = SharedString::from(held);
    window.dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
    send_key(window, text.into());
    window.dispatch_event(WindowEvent::KeyReleased { text: held });
    drain_events();
    pump(settle_ms);
}

/// Types into the field that currently has the keyboard focus.
pub fn type_text(window: &slint::Window, text: &str) {
    for ch in text.chars() {
        send_key(window, SharedString::from(ch.to_string().as_str()));
    }
    pump(100);
}

fn send_key(window: &slint::Window, text: SharedString) {
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}
