//! What holds the keyboard in a window, read from the Slint runtime.

use slint::private_unstable_api::re_exports::{TextInput, WindowInner, WindowKind};

/// What holds the keyboard in a window; the values of the kit's `KeyboardHolder`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// A control that is no text field.
    Control,
    /// A single-line text field.
    Line,
    /// A multi-line text field.
    Text,
    /// An open menu in which nothing has the focus.
    Popup,
    /// Nothing.
    Nothing,
}

/// What the focused item is.
#[derive(Clone, Copy)]
enum Held {
    Control,
    Input { read_only: bool, single_line: bool },
}

const fn kind_of(held: Option<Held>, menu_open: bool) -> Holder {
    match held {
        Some(Held::Input {
            read_only: false,
            single_line: true,
        }) => Holder::Line,
        Some(Held::Input {
            read_only: false,
            single_line: false,
        }) => Holder::Text,
        Some(_) => Holder::Control,
        None if menu_open => Holder::Popup,
        None => Holder::Nothing,
    }
}

/// Reads it from the Slint runtime.
#[must_use]
pub fn holder(window: &slint::Window) -> Holder {
    let runtime = WindowInner::from_pub(window);
    let focused = runtime.focus_item.borrow().upgrade();
    let held = focused.map(|item| {
        item.downcast::<TextInput>().map_or(Held::Control, |input| {
            let input = input.as_pin_ref();
            Held::Input {
                read_only: TextInput::FIELD_OFFSETS.read_only().apply_pin(input).get(),
                single_line: TextInput::FIELD_OFFSETS.single_line().apply_pin(input).get(),
            }
        })
    });
    let menu_open = held.is_none()
        && runtime
            .active_popups()
            .iter()
            .any(|popup| !matches!(popup.window_kind, WindowKind::ToolTip));
    kind_of(held, menu_open)
}

/// Whether a context menu (Cut, Copy, Paste) is open: it has the keyboard only until it closes.
#[must_use]
pub fn context_menu(window: &slint::Window) -> bool {
    WindowInner::from_pub(window)
        .active_popups()
        .iter()
        .any(|popup| matches!(popup.window_kind, WindowKind::Menu))
}

#[cfg(test)]
mod tests;
