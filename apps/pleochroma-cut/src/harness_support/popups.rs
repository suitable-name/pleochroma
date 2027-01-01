//! Where an element of an open popup window really is.
//!
//! A popup's elements report their position inside the popup, so a harness that presses one with
//! the pointer adds the popup's offset. The testing backend keeps popups embedded in their window.

pub use super::popup_place::{Placement, placement};
use slint::private_unstable_api::re_exports::{ItemRc, WindowInner};
use std::ops::ControlFlow;

/// What to add to the point `at` (the reported center of an element of type `type_name` with id
/// `id`) to reach it on `window`: the offset of the open popup that holds it, else nothing.
#[must_use]
pub fn popup_offset(
    window: &slint::Window,
    type_name: &str,
    id: &str,
    at: (f32, f32),
) -> (f32, f32) {
    let inner = WindowInner::from_pub(window);
    let mut offset = (0.0, 0.0);
    for popup in inner.active_popups().iter() {
        let root = ItemRc::new_root(popup.component.clone());
        let mut belongs = false;
        let mut collect = |item: &ItemRc| {
            for index in 0..item.element_count().unwrap_or_default() {
                for (name, element_id) in item.element_type_names_and_ids(index).unwrap_or_default()
                {
                    belongs |= name.as_str() == type_name && element_id.as_str() == id;
                }
            }
            ControlFlow::<()>::Continue(())
        };
        let _ = collect(&root);
        let _ = root.visit_descendants(&mut collect);
        let place = placement(&root);
        let inside = at.0 >= place.left
            && at.0 <= place.left + place.width
            && at.1 >= place.top
            && at.1 <= place.top + place.height;
        // The last popup that holds the element is the one on top.
        if belongs && inside {
            offset = (place.dx, place.dy);
        }
    }
    offset
}
