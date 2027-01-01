//! The physics color picker's search: the pick callback and the two search settings (Search
//! Budget, Maximum Elements) it reads from the dialog.

use slint::{ComponentHandle, SharedString};

use super::Ctrl;
use crate::{
    PhysicscolorModel,
    color_search::{
        box_of_elements, elements_of_box, evals_of, items_of, parse_budget, store_budget,
        store_max_elements, stored_budget, stored_max_elements,
    },
};

pub(super) fn pick_solve(ctrl: &Ctrl, c: slint::Color) {
    let budget = read_search_budget(ctrl);
    let most = read_max_elements(ctrl);
    ctrl.edit(|s, cat| {
        if let Some(evals) = budget {
            s.search_evals = evals;
        }
        if let Some(items) = most {
            s.search_max_items = items;
        }
        s.is_physics()
            .then(|| s.pick([c.red(), c.green(), c.blue()], cat))
    });
}

/// Reads the Search Budget field for a pick. A budget that parses is stored (it is an app
/// setting) and returned as the evaluations one search may spend; text that does not is reported
/// under the field, and the pick keeps the budget it had.
fn read_search_budget(ctrl: &Ctrl) -> Option<usize> {
    let ui = ctrl.ui.upgrade()?;
    let model = ui.global::<PhysicscolorModel>();
    match parse_budget(model.get_search_budget().as_str()) {
        Ok(budget) => {
            if stored_budget() != budget {
                store_budget(budget);
            }
            model.set_search_budget_error(SharedString::new());
            Some(evals_of(budget))
        }
        Err(message) => {
            model.set_search_budget_error(message.into());
            None
        }
    }
}

/// Reads the Maximum Elements box for a pick: the count, kept within its range, is stored (it is
/// an app setting) and returned as the most items one candidate of the search combines.
fn read_max_elements(ctrl: &Ctrl) -> Option<usize> {
    let ui = ctrl.ui.upgrade()?;
    let model = ui.global::<PhysicscolorModel>();
    let count = elements_of_box(model.get_search_max_elements());
    if stored_max_elements() != count {
        store_max_elements(count);
    }
    // A value outside the range shows as the one that is used.
    model.set_search_max_elements(box_of_elements(count));
    Some(items_of(count))
}
