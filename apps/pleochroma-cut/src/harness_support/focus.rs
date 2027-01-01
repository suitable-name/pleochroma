//! Keyboard focus and watcher readings for the UI harness.

use crate::KeyboardHolder;
use slint::{
    Window,
    private_unstable_api::re_exports::{ItemRc, WindowInner, builtin_functions},
};
use std::sync::atomic::{AtomicUsize, Ordering};
use uiprobe::ElementHandle;

static HOLDER_QUESTIONS: AtomicUsize = AtomicUsize::new(0);

/// What currently holds the keyboard.
#[must_use]
pub fn keyboard_holder(window: &Window) -> KeyboardHolder {
    crate::gui::keyboard_home::holder(window)
}

/// Records a question from the Slint keyboard model.
pub fn note_holder_question() {
    HOLDER_QUESTIONS.fetch_add(1, Ordering::Relaxed);
}

/// The total questions from keyboard models.
#[must_use]
pub fn holder_questions() -> usize {
    HOLDER_QUESTIONS.load(Ordering::Relaxed)
}

/// The types of the focused item and its ancestors, innermost first.
#[must_use]
pub fn focus_path(window: &Window) -> Vec<String> {
    focused_items(window)
        .iter()
        .flat_map(|item| {
            (0..item.element_count().unwrap_or(0))
                .flat_map(|index| item.element_type_names_and_ids(index).unwrap_or_default())
                .map(|(name, _)| name.to_string())
        })
        .collect()
}

/// Whether the focused item is the given element or one of its descendants.
#[must_use]
pub fn focus_is_in(window: &Window, element: &ElementHandle) -> bool {
    let (Some(kind), Some(id)) = (element.type_name(), element.id()) else {
        return false;
    };
    let position = element.absolute_position();
    focused_items(window).iter().any(|item| {
        // Repeated rows can share both the type and the qualified id.
        builtin_functions::item_absolute_position(item.clone()) == position
            && (0..item.element_count().unwrap_or(0)).any(|index| {
                item.element_type_names_and_ids(index)
                    .unwrap_or_default()
                    .iter()
                    .any(|(name, item_id)| *name == kind && *item_id == id)
            })
    })
}

fn focused_items(window: &Window) -> Vec<ItemRc> {
    let window = WindowInner::from_pub(window);
    let focused = window.focus_item.borrow().upgrade();
    let Some(focused) = focused else {
        return Vec::new();
    };
    let roots = std::iter::once(ItemRc::new_root(window.component())).chain(
        window.active_popups().iter().map(|popup| ItemRc::new_root(popup.component.clone())),
    ).collect::<Vec<_>>();
    let mut path = Vec::new();
    let _ = roots.iter().any(|root| collect(root, &focused, &mut path));
    path
}

/// Walks down from a root and records the ancestry as it returns.
fn collect(item: &ItemRc, focused: &ItemRc, path: &mut Vec<ItemRc>) -> bool {
    if item == focused {
        path.push(item.clone());
        return true;
    }
    let mut child = item.first_child();
    while let Some(next) = child {
        if collect(&next, focused, path) {
            path.push(item.clone());
            return true;
        }
        child = next.next_sibling();
    }
    false
}
