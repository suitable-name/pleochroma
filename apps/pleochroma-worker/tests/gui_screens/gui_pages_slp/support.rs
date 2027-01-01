//! What the checks of the Slint pages share (the wait for an answer is `gui_parts::until`): the
//! fake coordinator, the Render computers page, typing and the Settings page with recorders.

use crate::gui_parts::{labelled, window};
use pleochroma_worker::{
    control::backend::{CoordinatorState, CoordinatorStatus},
    gui::{
        app::{ActiveBackend, AppWindow, SettingsState},
        pages::{self, render},
        util::timer,
    },
    test_support::gui::FakeBackend,
};
use slint::{
    ComponentHandle,
    platform::{Key, WindowEvent},
};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};
use uiprobe::prelude::*;

/// A running fake coordinator reporting what `edit` makes of the status.
pub(super) fn running(edit: impl FnOnce(&mut CoordinatorStatus)) -> Arc<FakeBackend> {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let mut status = CoordinatorStatus::minimal("Garage", "0", 49, CoordinatorState::Running);
    edit(&mut status);
    backend.set_status(status);
    backend
}

/// The Render computers page wired to `backend`, the feed running.
pub(super) fn render_page(backend: &Arc<FakeBackend>) -> Result<AppWindow, Finding> {
    let window = window(2)?;
    let active = ActiveBackend::new(backend.clone());
    render::wire(&window, &active);
    pages::wire_page_source(&window);
    timer::start_feed(Duration::from_millis(200), &active);
    pump(100);
    Ok(window)
}

/// Clicks the last control with `label`: a dialog's button follows the dialog card of the same
/// name in the tree.
pub(super) fn click_last(window: &AppWindow, label: &str) -> Result<(), Finding> {
    let found = labelled(window, label);
    let Some(control) = found.last() else {
        return Err(Finding::simple(
            "click",
            format!("the window has no control named {label}"),
        ));
    };
    let at = control.absolute_position();
    let size = control.size();
    crate::click(window, at.x + size.width / 2.0, at.y + size.height / 2.0);
    Ok(())
}

/// Types `text` into the control that has the keyboard focus.
pub(super) fn type_text(window: &AppWindow, text: &str) {
    for character in text.chars() {
        let typed = slint::SharedString::from(character.to_string());
        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: typed.clone(),
        });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: typed });
    }
    pump(100);
}

/// Presses and releases `key`.
pub(super) fn press(window: &AppWindow, key: Key) {
    let text = slint::SharedString::from(key);
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    pump(100);
}

/// The value of the control with `label`, if it is there.
pub(super) fn value_of(window: &AppWindow, label: &str) -> Option<String> {
    labelled(window, label)
        .first()
        .and_then(uiprobe::ElementHandle::accessible_value)
        .map(|value| value.to_string())
}

/// The text field named `label`: of the elements with that accessible name, the one that holds a
/// value (a form row can carry the same name as its field).
pub(super) fn field(window: &AppWindow, label: &str) -> Option<uiprobe::ElementHandle> {
    labelled(window, label)
        .into_iter()
        .find(|element| element.accessible_value().is_some())
}

/// The value of the text field named `label`.
pub(super) fn field_value(window: &AppWindow, label: &str) -> Option<String> {
    field(window, label)
        .and_then(|element| element.accessible_value())
        .map(|value| value.to_string())
}

/// Clicks the middle of the text field named `label`, so it has the keyboard focus.
pub(super) fn click_field(window: &AppWindow, label: &str) -> Result<(), Finding> {
    let Some(element) = field(window, label) else {
        return Err(Finding::simple(
            "click",
            format!("the window has no text field named {label}"),
        ));
    };
    let at = element.absolute_position();
    let size = element.size();
    crate::click(window, at.x + size.width / 2.0, at.y + size.height / 2.0);
    Ok(())
}

/// What the page's `set-int` callback received: the key and the number.
pub(super) type Ints = Rc<RefCell<Vec<(String, i32)>>>;
/// What the page's `set-text` callback received: the key and the text.
pub(super) type Texts = Rc<RefCell<Vec<(String, String)>>>;

/// The Settings page on section `section`, its `set-int` and `set-text` answered by recorders.
pub(super) fn settings_page(section: i32) -> Result<(AppWindow, Ints, Texts), Finding> {
    let window = window(5)?;
    let state = window.global::<SettingsState>();
    state.set_loaded(true);
    state.set_section(section);
    let ints = Rc::new(RefCell::new(Vec::new()));
    let texts = Rc::new(RefCell::new(Vec::new()));
    state.on_set_int({
        let ints = ints.clone();
        move |key, value| ints.borrow_mut().push((key.to_string(), value))
    });
    state.on_set_text({
        let texts = texts.clone();
        move |key, value| {
            texts
                .borrow_mut()
                .push((key.to_string(), value.to_string()));
        }
    });
    pump(200);
    Ok((window, ints, texts))
}
