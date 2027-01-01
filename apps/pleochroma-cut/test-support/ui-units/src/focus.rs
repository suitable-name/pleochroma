//! Focus queries for Slint testing windows.

use crate::drive::require_names;
use i_slint_backend_testing::ElementHandle;
use slint::{
    ComponentHandle,
    private_unstable_api::re_exports::{FocusScope, ItemRc, TextInput, WindowInner, WindowKind},
};

/// The item that holds the keyboard.
///
/// Slint leaves `focus_item` on the last item it asked when none took the keyboard (Tab in a
/// window or popup without a focus stop), so only a focus scope or a text field that says it has
/// the focus counts.
fn held_item(window: &WindowInner) -> Option<ItemRc> {
    let item = window.focus_item.borrow().upgrade();
    item.filter(|item| {
        item.downcast::<FocusScope>().is_some_and(|scope| {
            FocusScope::FIELD_OFFSETS.has_focus().apply_pin(scope.as_pin_ref()).get()
        }) || item.downcast::<TextInput>().is_some_and(|input| {
            TextInput::FIELD_OFFSETS.has_focus().apply_pin(input.as_pin_ref()).get()
        })
    })
}

/// Whether some element of the window holds the keyboard. Works on windows without element names.
#[must_use]
pub fn keyboard_is_held<C: ComponentHandle>(ui: &C) -> bool {
    held_item(WindowInner::from_pub(ui.window())).is_some()
}

/// Whether the item that holds the keyboard starts where `element` starts.
///
/// That item is the focus scope that fills a control. Both places are read in the coordinates of
/// the main window, so it is not for an element inside a popup.
#[must_use]
pub fn element_holds_keyboard<C: ComponentHandle>(ui: &C, element: &ElementHandle) -> bool {
    let Some(item) = held_item(WindowInner::from_pub(ui.window())) else {
        return false;
    };
    let origin = item.map_to_window(item.geometry().origin);
    let at = element.absolute_position();
    (origin.x - at.x).abs() < 0.5 && (origin.y - at.y).abs() < 0.5
}

/// Moves the keyboard to the next focus stop, or the previous one, as Tab and Shift+Tab do:
/// what the app answers `KeyboardModel.step` with.
pub fn step_focus<C: ComponentHandle>(ui: &C, forward: bool) {
    let window = WindowInner::from_pub(ui.window());
    if forward {
        window.focus_next_item();
    } else {
        window.focus_previous_item();
    }
}

/// Whether a context menu is open: what the app answers `KeyboardModel.context_menu` with.
#[must_use]
pub fn context_menu_is_open<C: ComponentHandle>(ui: &C) -> bool {
    WindowInner::from_pub(ui.window())
        .active_popups()
        .iter()
        .any(|popup| matches!(popup.window_kind, WindowKind::Menu))
}

/// Closes every popup of the window, as the app does when it hides a window it keeps.
pub fn close_popups<C: ComponentHandle>(ui: &C) {
    WindowInner::from_pub(ui.window()).close_all_popups();
}

/// The names of the focused element and its ancestors, innermost first. An empty path means
/// nothing holds the keyboard.
///
/// # Panics
///
/// Panics if the window lacks element names.
#[must_use]
#[track_caller]
pub fn focus_path<C: ComponentHandle>(ui: &C) -> Vec<String> {
    require_names(ui);
    let window = WindowInner::from_pub(ui.window());
    let Some(held) = held_item(window) else {
        return Vec::new();
    };
    let mut roots = vec![ItemRc::new_root(window.component())];
    roots.extend(
        window.active_popups().iter().map(|popup| ItemRc::new_root(popup.component.clone())),
    );
    let mut path = Vec::new();
    let _ = roots.iter().any(|root| collect(root, &held, &mut path));
    path
}

/// Whether the focus path includes this component-qualified ID. Underscores and dashes are
/// equivalent in an element name.
///
/// # Panics
///
/// Panics if the window lacks element names.
#[must_use]
#[track_caller]
pub fn holds_focus<C: ComponentHandle>(ui: &C, id: &str) -> bool {
    focus_path(ui).contains(&id.replace('_', "-"))
}

/// Looks for the focused item and adds the names of each item on the way back.
fn collect(item: &ItemRc, held: &ItemRc, path: &mut Vec<String>) -> bool {
    let mut found = item == held;
    let mut child = if found { None } else { item.first_child() };
    while let Some(next) = child {
        if collect(&next, held, path) {
            found = true;
            break;
        }
        child = next.next_sibling();
    }
    if found {
        for index in 0..item.element_count().unwrap_or(0) {
            for (type_name, id) in item.element_type_names_and_ids(index).unwrap_or_default() {
                path.push(if id.is_empty() { type_name.to_string() } else { id.to_string() });
            }
        }
    }
    found
}
