//! Where an element really lies on the window, also inside an open popup.
//!
//! An element of a menu, a drop-down list or a `PopupWindow` reports its place inside that
//! popup. A click at the reported place would land beside the popup and close it, so every
//! place the harness reads gets the popup's own place added.

use std::ops::ControlFlow;

use slint::{
    ComponentHandle,
    private_unstable_api::re_exports::{ItemRc, LogicalPoint, WindowInner, WindowKind},
};
use uiprobe::{
    ElementHandle,
    targeting::Spot,
    view::{WindowView, geometry::Rect},
};

use super::Page;

/// Two places closer than this are the same one.
const SAME: f32 = 0.5;

/// Whether `element` stands for an item of the tree below `root`.
fn holds(root: &ItemRc, element: &ElementHandle) -> bool {
    let type_name = element.type_name().unwrap_or_default();
    let id = element.id().unwrap_or_default();
    let at = element.absolute_position();
    let size = element.size();
    let is_it = |item: &ItemRc| {
        let geometry = item.geometry();
        let origin = item.map_to_window(geometry.origin);
        (origin.x - at.x).abs() < SAME
            && (origin.y - at.y).abs() < SAME
            && (geometry.size.width - size.width).abs() < SAME
            && (geometry.size.height - size.height).abs() < SAME
            && (0..item.element_count().unwrap_or_default()).any(|index| {
                item.element_type_names_and_ids(index)
                    .unwrap_or_default()
                    .iter()
                    .any(|(name, other)| {
                        name.as_str() == type_name.as_str() && other.as_str() == id.as_str()
                    })
            })
    };
    is_it(root)
        || root
            .visit_descendants(|item| {
                if is_it(item) {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .is_some()
}

impl Page {
    /// How many tooltips are open. A tooltip is a popup of its own kind, which no view lists.
    #[must_use]
    pub fn open_tooltips(&self) -> usize {
        WindowInner::from_pub(self.ui().window())
            .active_popups()
            .iter()
            .filter(|popup| matches!(popup.window_kind, WindowKind::ToolTip))
            .count()
    }

    /// What to add to the reported place of `element` to reach it on the window, when it is
    /// part of an open popup.
    pub(super) fn popup_offset(&self, element: &ElementHandle) -> Option<(f32, f32)> {
        let inner = WindowInner::from_pub(self.ui().window());
        let mut offset = None;
        // The last popup that holds it lies on top.
        for popup in inner.active_popups().iter() {
            let root = ItemRc::new_root(popup.component.clone());
            if holds(&root, element) {
                let zero = LogicalPoint::new(0.0, 0.0);
                let inside = root.map_to_window(zero);
                let on_window = root.map_to_native_window(zero);
                offset = Some((on_window.x - inside.x, on_window.y - inside.y));
            }
        }
        offset
    }

    /// The spot of `element` in window coordinates, with what clips it.
    pub(super) fn spot_in(&self, view: &WindowView, element: &ElementHandle) -> Spot {
        let seen = Spot::in_view(view, element);
        let Some((dx, dy)) = self.popup_offset(element) else {
            return seen;
        };
        let mut spot = Spot::of(element).in_window(view.size);
        spot.x += dx;
        spot.y += dy;
        // Only the popup's own scroll views clip it; those around the popup's opener do not.
        for clip in seen.clips() {
            let inside = clip
                .container
                .as_ref()
                .is_some_and(|container| self.popup_offset(container) == Some((dx, dy)));
            if inside {
                let rect = clip.rect;
                spot = spot.clipped_by(Rect::new(rect.x + dx, rect.y + dy, rect.w, rect.h));
            }
        }
        spot
    }
}
