//! Locates and sends pointer events, including input into popup content.

use crate::{
    harness_effects::judges::presses::visible_center, harness_kit::pump,
    harness_routes::operator::HeldKey, harness_support::popups::popup_offset,
};
use slint::{
    LogicalPosition, SharedString,
    platform::{PointerEventButton, WindowEvent},
};
use uiprobe::ElementHandle;

/// Where on `window` (of size `size`) `element` is pressed; `None` when it has no size or lies
/// outside.
#[must_use]
pub fn center(window: &slint::Window, element: &ElementHandle, size: (f32, f32)) -> Option<(f32, f32)> {
    let origin = element.absolute_position();
    let extent = element.size();
    visible_center(
        (origin.x, origin.y),
        (extent.width, extent.height),
        size,
        |at| {
            let type_name = element.type_name().unwrap_or_default();
            let id = element.id().unwrap_or_default();
            popup_offset(window, &type_name, &id, at)
        },
    )
}

/// Sends a left-button event at `at` to `window`: a move, a press (`Some(true)`) or a release.
pub fn send_pointer(window: &slint::Window, at: (f32, f32), down: Option<bool>) {
    let position = LogicalPosition::new(at.0, at.1);
    window.dispatch_event(match down {
        None => WindowEvent::PointerMoved { position },
        Some(true) => WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        },
        Some(false) => WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    });
}

/// Sends the press or release of `key` to `window`.
pub fn send_held(window: &slint::Window, key: HeldKey, down: bool) {
    let text = SharedString::from(match key {
        HeldKey::Shift => slint::platform::Key::Shift,
        HeldKey::Control => slint::platform::Key::Control,
    });
    window.dispatch_event(if down {
        WindowEvent::KeyPressed { text }
    } else {
        WindowEvent::KeyReleased { text }
    });
}

/// Sends the press (`down`) or release of every key of `modifiers` to `window`.
///
/// The keys are released in the reverse of the order they were pressed in.
pub fn send_modifiers(window: &slint::Window, modifiers: &[slint::platform::Key], down: bool) {
    let send = |key: &slint::platform::Key| {
        let text = SharedString::from(*key);
        window.dispatch_event(if down {
            WindowEvent::KeyPressed { text }
        } else {
            WindowEvent::KeyReleased { text }
        });
    };
    if down {
        modifiers.iter().for_each(send);
    } else {
        modifiers.iter().rev().for_each(send);
    }
}

/// Moves to `x`, `y`, presses and releases the left button there and lets the app respond.
pub fn click_at(window: &slint::Window, x: f32, y: f32) {
    click(window, (x, y));
    pump(200);
}

pub(super) fn click(window: &slint::Window, at: (f32, f32)) {
    send_pointer(window, at, None);
    send_pointer(window, at, Some(true));
    send_pointer(window, at, Some(false));
}
