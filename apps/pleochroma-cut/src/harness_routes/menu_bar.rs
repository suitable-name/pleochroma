//! Choosing a row of the menu bar, for every route that needs one.

use super::{
    control::Control,
    operator::{Operator, Pause},
};
use crate::harness_effects::menu_rows::downs_to;
use uiprobe::AccessibleRole;

/// Chooses `item` of the menu bar's `menu` ("Help" or "Library") with the arrow keys, as the
/// rows of a menu popup do not reliably take a pointer press.
///
/// # Errors
///
/// The menu is not known, did not open or has no such row.
pub fn menu_bar_item(op: &mut dyn Operator, menu: &str, item: &str) -> Result<(), String> {
    op.press(
        Control::named(menu)
            .role(AccessibleRole::Text)
            .inside_component("MenuBarItemBase"),
    )?;
    op.pause(Pause::Menu)?;
    let downs = downs_to(menu, item, &mut |row| {
        op.shows(Control::named(row).role(AccessibleRole::Text))
    })?;
    for _ in 0..downs {
        op.keys("Down")?;
    }
    op.keys("Return")
}
