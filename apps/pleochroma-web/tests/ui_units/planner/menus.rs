//! A menu of the planner closes after a choice, Escape and a press beside it, and the next key
//! arrives at the screen.

use pleochroma_web_ui_units::{
    AccessibleRole, Calls, KeyboardModel, RoughPlanModel, WebAxisCardUnit, click, click_at,
    exists, find, focus_path, holds_focus, keys, on_ui_thread, pump, step_focus,
};
use slint::ComponentHandle;

#[test]
fn a_choice_in_a_planner_menu_of_the_browser_leaves_the_keyboard_alive() {
    on_ui_thread(|| {
        let ui = WebAxisCardUnit::new().expect("the unit is built");
        let weak = ui.as_weak();
        ui.global::<KeyboardModel>().on_step(move |forward| {
            if let Some(ui) = weak.upgrade() {
                step_focus(&ui, forward);
            }
        });
        let planner = ui.global::<RoughPlanModel>();
        planner.set_axis_available(true);
        let picked = Calls::<i32>::default();
        planner.on_axis_pick_start(picked.sink());
        let fitted = Calls::<()>::default();
        let sink = fitted.sink();
        planner.on_axis_fit_length(move || sink(()));
        let escaped = Calls::<()>::default();
        let sink = escaped.sink();
        ui.on_escaped(move || sink(()));
        pump(0);

        for _ in 0..12 {
            if holds_focus(&ui, "AxisCard::find_button") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(
            holds_focus(&ui, "AxisCard::find_button"),
            "{:?}",
            focus_path(&ui)
        );
        keys(&ui, "Space");
        keys(&ui, "Down");
        keys(&ui, "Return");
        pump(150);
        keys(&ui, "Escape");
        assert_eq!(picked.take(), [2]);
        assert!(!exists(&ui, "Align to Edge"));
        assert_eq!(escaped.take().len(), 1);

        keys(&ui, "Space");
        keys(&ui, "Escape");
        assert!(!exists(&ui, "Align to Edge"));
        assert_eq!(escaped.take().len(), 0);
        keys(&ui, "Escape");
        assert_eq!(escaped.take().len(), 1);

        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Find the Axis"));
        pump(0);
        assert!(exists(&ui, "Align to Edge"));
        click_at(&ui, 300.0, 690.0);
        assert!(!exists(&ui, "Align to Edge"));
        keys(&ui, "Escape");
        assert_eq!(escaped.take().len(), 1);

        for entry in ["Align to Face", "Align to Edge", "Fit to Crystal Length"] {
            pump(600);
            click(&find(&ui, AccessibleRole::Button, "Find the Axis"));
            pump(0);
            click(&find(&ui, AccessibleRole::Button, entry));
            pump(0);
            assert!(!exists(&ui, entry), "the menu is closed after {entry}");
        }
        assert_eq!(picked.take(), [1, 2]);
        assert_eq!(fitted.take().len(), 1);
    });
}
