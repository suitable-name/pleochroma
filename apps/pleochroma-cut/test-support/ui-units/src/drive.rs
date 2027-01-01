//! Input events, visible element queries and callback observations for component tests.

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::ComponentHandle;
use slint::platform::{PointerEventButton, WindowEvent};
use std::{cell::RefCell, rc::Rc, time::Duration};
use uiprobe::{ElementRoot, view::WindowView};

/// Advances mock time and processes pending changes. Zero processes changes without advancing time.
pub fn pump(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

/// Presses a keyboard chord and advances mock time by 50 ms.
///
/// # Panics
///
/// Panics if `chord` is invalid.
#[track_caller]
pub fn keys<C: ComponentHandle>(ui: &C, chord: &str) {
    if let Err(finding) = uiprobe::view::press(ui.window(), chord) {
        panic!("{}", finding.detail);
    }
}

/// Types into the focused element and processes changes without advancing mock time.
pub fn type_text<C: ComponentHandle>(ui: &C, text: &str) {
    for ch in text.chars() {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: ch.into() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: ch.into() });
    }
    pump(0);
}

/// Finds a visible element by accessibility role and label.
///
/// # Panics
///
/// Panics if the window lacks element names or the element cannot be found.
#[track_caller]
#[must_use]
pub fn find<C: ComponentHandle>(ui: &C, role: AccessibleRole, label: &str) -> ElementHandle {
    require_names(ui);
    match WindowView::of("unit", ui).find_role(role, label) {
        Ok(element) => element,
        Err(finding) => panic!("{}", finding.detail),
    }
}

/// Finds a visible element by its component-qualified ID.
///
/// # Panics
///
/// Panics if the window lacks element names or the element cannot be found.
#[track_caller]
#[must_use]
pub fn find_id<C: ComponentHandle>(ui: &C, id: &str) -> ElementHandle {
    require_names(ui);
    match WindowView::of("unit", ui).find_id(id) {
        Ok(element) => element,
        Err(finding) => panic!("{}", finding.detail),
    }
}

/// Whether a visible element has this accessibility label.
///
/// # Panics
///
/// Panics if the window lacks element names.
#[track_caller]
#[must_use]
pub fn exists<C: ComponentHandle>(ui: &C, label: &str) -> bool {
    require_names(ui);
    WindowView::of("unit", ui).has(label)
}

/// Whether a visible element has this component-qualified ID: for what has no label.
///
/// # Panics
///
/// Panics if the window lacks element names.
#[track_caller]
#[must_use]
pub fn exists_id<C: ComponentHandle>(ui: &C, id: &str) -> bool {
    require_names(ui);
    WindowView::of("unit", ui).find_id(id).is_ok()
}

/// Clicks the center of the element, following its layout, and advances mock time by 50 ms.
pub fn click(element: &ElementHandle) {
    pump(0);
    element.mock_single_click(PointerEventButton::Left);
    pump(0);
}

/// Clicks the center of the element with the right button, which opens a text field's menu.
pub fn right_click(element: &ElementHandle) {
    pump(0);
    element.mock_single_click(PointerEventButton::Right);
    pump(0);
}

/// Clicks a point in the window without advancing mock time.
pub fn click_at<C: ComponentHandle>(ui: &C, x: f32, y: f32) {
    pump(0);
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
    pump(0);
}

/// Sends a wheel event without advancing mock time. A scroll animation in a Flickable needs
/// `pump(500)` before reading the resulting position.
pub fn wheel(element: &ElementHandle, delta_y: f32) {
    element.scroll(0.0, delta_y);
    pump(0);
}

/// # Panics
///
/// Panics if the window lacks element names.
#[track_caller]
pub fn require_names<C: ComponentHandle>(ui: &C) {
    if let Err(reason) = uiprobe::backend::require_debug_info(&ui.root_element()) {
        panic!("{reason}");
    }
}

/// What a callback was called with, in order.
pub struct Calls<T>(Rc<RefCell<Vec<T>>>);

impl<T> Default for Calls<T> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<T: 'static> Calls<T> {
    /// A handler that records its argument.
    pub fn sink(&self) -> impl Fn(T) + use<T> {
        let list = Rc::clone(&self.0);
        move |value| list.borrow_mut().push(value)
    }

    /// The calls since the last `take` or `clear`.
    #[must_use]
    pub fn take(&self) -> Vec<T> {
        std::mem::take(&mut *self.0.borrow_mut())
    }

    /// Discards the calls so far. The same handler keeps recording new ones.
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::Calls;

    #[test]
    fn clearing_calls_leaves_the_sink_recording() {
        let calls = Calls::default();
        let sink = calls.sink();
        sink(1);
        sink(2);
        calls.clear();
        assert_eq!(calls.take(), [] as [i32; 0]);
        sink(3);
        assert_eq!(calls.take(), [3]);
    }
}
