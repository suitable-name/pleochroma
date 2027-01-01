//! Where an open popup window lies on its window.
//!
//! A popup's elements report their position inside the popup; the testing backend keeps popups
//! embedded in their window.

use slint::private_unstable_api::re_exports::{ItemRc, LogicalPoint, WindowInner};

/// Where an open popup window lies: its bounds in the coordinates its elements report, and what
/// to add to them to reach the same place on the window.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// Left edge, as its elements report it.
    pub left: f32,
    /// Top edge, as its elements report it.
    pub top: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
    /// Horizontal offset onto the window.
    pub dx: f32,
    /// Vertical offset onto the window.
    pub dy: f32,
}

impl Placement {
    /// Left edge, top edge, width and height in window coordinates.
    #[must_use]
    pub const fn on_window(self) -> (f32, f32, f32, f32) {
        (
            self.left + self.dx,
            self.top + self.dy,
            self.width,
            self.height,
        )
    }
}

/// The placement of the popup whose item tree starts at `root`.
#[must_use]
pub fn placement(root: &ItemRc) -> Placement {
    let geometry = root.geometry();
    let origin = LogicalPoint::new(0.0, 0.0);
    let local = root.map_to_window(origin);
    let native = root.map_to_native_window(origin);
    Placement {
        left: local.x + geometry.origin.x,
        top: local.y + geometry.origin.y,
        width: geometry.size.width,
        height: geometry.size.height,
        dx: native.x - local.x,
        dy: native.y - local.y,
    }
}

/// The placement of the popup on top of `window`; `None` when no popup is open.
#[must_use]
pub fn open_popup(window: &slint::Window) -> Option<Placement> {
    let top = WindowInner::from_pub(window)
        .active_popups()
        .last()
        .map(|popup| popup.component.clone());
    top.map(|component| placement(&ItemRc::new_root(component)))
}

#[cfg(test)]
mod tests {
    use super::{Placement, open_popup};
    use pleochroma_cut_ui_units::{
        AccessibleRole, KitMenuUnit, click, find, keys, on_ui_thread, pump,
    };
    use slint::ComponentHandle;

    #[test]
    fn a_popup_is_placed_in_window_coordinates() {
        let place = Placement {
            left: 5.0,
            top: 7.0,
            width: 210.0,
            height: 120.0,
            dx: 100.0,
            dy: -20.0,
        };
        assert_eq!(place.on_window(), (105.0, -13.0, 210.0, 120.0));
        let still = Placement {
            dx: 0.0,
            dy: 0.0,
            ..place
        };
        assert_eq!(still.on_window(), (5.0, 7.0, 210.0, 120.0));
    }

    #[test]
    fn an_open_popup_says_where_it_lies() {
        on_ui_thread(|| {
            let ui = KitMenuUnit::new().expect("the unit is built");
            assert!(open_popup(ui.window()).is_none());
            click(&find(&ui, AccessibleRole::Button, "Open"));
            pump(0);
            let place = open_popup(ui.window()).expect("the menu is open");
            let (x, y, width, height) = place.on_window();
            assert!(x >= 0.0 && x + width <= 400.0, "{place:?}");
            assert!(y >= 0.0 && y + height <= 400.0, "{place:?}");
            assert!(width < 400.0 && height < 400.0, "{place:?}");
            let entry = find(&ui, AccessibleRole::Button, "One");
            let (at, size) = (entry.absolute_position(), entry.size());
            let center = (
                size.width.mul_add(0.5, at.x) + place.dx,
                size.height.mul_add(0.5, at.y) + place.dy,
            );
            assert!((x..=x + width).contains(&center.0), "{center:?} {place:?}");
            assert!((y..=y + height).contains(&center.1), "{center:?} {place:?}");
            keys(&ui, "Escape");
            pump(0);
            assert!(open_popup(ui.window()).is_none());
        });
    }
}
