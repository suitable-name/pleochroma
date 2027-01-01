//! Bringing a control of a scrolled area into view. A query sees only what is in view.

use pleochroma_cut_ui_units::{AccessibleRole, ElementHandle, exists, find, find_id, pump};
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};

/// Turns the wheel once over the left edge of the scrolled element `list`.
pub fn turn_down<C: ComponentHandle>(ui: &C, list: &str) {
    let body = find_id(ui, list);
    let (at, size) = (body.absolute_position(), body.size());
    let position = LogicalPosition::new(at.x + 4.0, at.y + size.height / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.0,
        delta_y: -60.0,
    });
    pump(200);
}

/// Turns the wheel over the left edge of the scrolled element `list` until `label` is in view.
pub fn scroll_to<C: ComponentHandle>(ui: &C, list: &str, label: &str) {
    for _ in 0..200 {
        if exists(ui, label) {
            return;
        }
        turn_down(ui, list);
    }
    panic!("{label:?} never came into view");
}

/// Turns the wheel beside the card of a dialog (at 20, 20), over its title text and over its
/// scrolled area, also past both ends of that area.
pub fn turn_everywhere<C: ComponentHandle>(ui: &C, title: &str, list: &str) {
    let center = |element: &ElementHandle| {
        let (at, size) = (element.absolute_position(), element.size());
        LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0)
    };
    let turn = |position: LogicalPosition, delta_y: f32| {
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        });
        pump(20);
    };
    let heading = center(&find(ui, AccessibleRole::Text, title));
    let rows = center(&find_id(ui, list));
    turn(LogicalPosition::new(20.0, 20.0), -30.0);
    turn(heading, -30.0);
    turn(rows, -30.0);
    for delta_y in [-30.0, 30.0] {
        for _ in 0..60 {
            turn(rows, delta_y);
        }
        // The area is at its end now.
        turn(rows, delta_y);
    }
}

/// Whether `control` ends clear of the 14 px scroll bar over the right edge of `body`.
pub fn clear_of_the_bar(control: &ElementHandle, body: &ElementHandle) -> bool {
    let end = |element: &ElementHandle| element.absolute_position().x + element.size().width;
    end(control) <= end(body) - 14.0 + 0.5
}
