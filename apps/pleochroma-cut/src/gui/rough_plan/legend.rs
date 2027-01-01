//! The design legend under the 3D view: a click on a design selects that design in the selected
//! result and lights its stones in the view.
//!
//! The legend is a second way to pick the design row of the selected result. The pick itself is
//! the window's own `select_group` (the same one a click on the design row makes, including the
//! second click that clears it); `legend_selected` follows from the selection in the window's
//! model.

use super::host::{Host, on_host};
use crate::RoughPlanModel;
use slint::ComponentHandle;
use std::rc::Rc;

/// Registers `RoughPlanModel.legend_picked` on the planner window.
pub(super) fn setup(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_legend_picked(|group| on_host(|host| picked(host, group)));
}

/// A click on design `group` in the legend: the design row of the selected result is picked (a
/// second click on the same design clears it).
fn picked(host: &Rc<Host>, group: i32) {
    let model = host.window.global::<RoughPlanModel>();
    let result = model.get_selected_result();
    if result < 0 || group < 0 {
        return;
    }
    model.invoke_select_group(result, group);
}

#[cfg(test)]
mod tests {
    use crate::{RoughPlanModel, RoughPlannerWindow};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::rough_planner::results::legend_group;
    use slint::ComponentHandle;

    #[test]
    fn the_legend_shows_the_pick_at_once() {
        on_ui_thread(|| {
            let ui = RoughPlannerWindow::new().expect("a test planner");
            let model = ui.global::<RoughPlanModel>();
            for (result, group, shown) in [
                (-1, -1, -1),
                (0, -1, -1),
                (-1, 2, -1),
                (0, 0, 0),
                (3, 2, 2),
                (3, -1, -1),
            ] {
                model.set_selected_result(result);
                model.set_selected_group(group);
                assert_eq!(model.get_legend_selected(), shown, "{result} {group}");
                assert_eq!(legend_group(result, group), shown, "{result} {group}");
            }
        });
    }
}
