//! The small hand-drawn controls: Tab reaches them, Space and Return press them, and a click
//! leaves the keyboard where it is unless the control is a choice in a group.

use pleochroma_web_ui_units::{
    AccessibleRole, AppModel, ElementHandle, GuideModel, WebControlsUnit, click,
    element_holds_keyboard, find, keys, on_ui_thread, pump, step_focus,
};
use slint::ComponentHandle;

const BUTTON: AccessibleRole = AccessibleRole::Button;

fn button(ui: &WebControlsUnit, label: &str) -> ElementHandle {
    find(ui, BUTTON, label)
}

fn row(ui: &WebControlsUnit) -> ElementHandle {
    find(ui, AccessibleRole::ListItem, "Step 3: Angle 41")
}

fn held(ui: &WebControlsUnit, element: &ElementHandle) -> bool {
    element_holds_keyboard(ui, element)
}

#[test]
fn the_small_controls_of_the_browser_take_the_keys() {
    on_ui_thread(|| {
        let ui = WebControlsUnit::new().expect("the unit is built");
        pump(0);
        let locked = ui.global::<GuideModel>().get_locked_hint();
        assert_eq!(
            button(&ui, "Locked").accessible_description().as_deref(),
            Some(locked.as_str())
        );

        // Tab walks them in order and passes the locked one.
        keys(&ui, "Tab");
        assert!(held(&ui, &button(&ui, "Solve")));
        keys(&ui, "Space");
        keys(&ui, "Return");
        assert_eq!(ui.get_solves(), 2);
        keys(&ui, "Tab");
        assert!(held(&ui, &button(&ui, "Front")), "Locked is passed");
        keys(&ui, "Space");
        assert_eq!(ui.get_fronts(), 1);
        keys(&ui, "Tab");
        assert!(held(&ui, &button(&ui, "MATERIAL")));
        keys(&ui, "Space");
        assert_eq!(ui.get_folds(), 1);
        keys(&ui, "Tab");
        assert!(held(&ui, &button(&ui, "Draft")));
        keys(&ui, "Tab");
        assert!(held(&ui, &button(&ui, "Fine")));
        keys(&ui, "Space");
        assert_eq!(ui.get_fines(), 1);
        keys(&ui, "Tab");
        assert!(held(&ui, &row(&ui)));
        keys(&ui, "Space");
        assert_eq!(ui.get_steps(), 1);
        keys(&ui, "Tab");
        assert!(held(&ui, &button(&ui, "Dismiss the message")));
        assert_eq!(ui.get_locked_presses(), 0);

        // A click on a tool leaves the keyboard alone, a click on a choice takes it.
        for _ in 0..4 {
            step_focus(&ui, false);
        }
        pump(0);
        assert!(held(&ui, &button(&ui, "MATERIAL")));
        click(&button(&ui, "Solve"));
        assert_eq!(ui.get_solves(), 3);
        assert!(held(&ui, &button(&ui, "MATERIAL")));
        click(&button(&ui, "Fine"));
        assert_eq!(ui.get_fines(), 2);
        assert!(held(&ui, &button(&ui, "Fine")));

        // A cross that goes with its press asks the window to take the keys back.
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        assert!(held(&ui, &button(&ui, "Dismiss the message")));
        let pulses = ui.global::<AppModel>().get_restore_focus_pulse();
        keys(&ui, "Return");
        assert_eq!(ui.get_dismisses(), 1);
        assert_eq!(
            ui.global::<AppModel>().get_restore_focus_pulse(),
            pulses + 1
        );

        ui.set_toast(true);
        pump(0);
        click(&button(&ui, "Dismiss the message"));
        assert_eq!(ui.get_dismisses(), 2);
        assert_eq!(
            ui.global::<AppModel>().get_restore_focus_pulse(),
            pulses + 1
        );
    });
}
