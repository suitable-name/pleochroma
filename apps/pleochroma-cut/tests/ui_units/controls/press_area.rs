//! The shared press area: its keys, its click, what it says and when it takes the keyboard.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, KitPressUnit, click, exists, find, keys, on_ui_thread, pump,
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};

/// A unit and what its press areas and the area behind them logged.
fn unit() -> (KitPressUnit, Calls<&'static str>) {
    let ui = KitPressUnit::new().expect("the unit is built");
    let log = Calls::default();
    let pressed = log.sink();
    ui.on_pressed(move || pressed("pressed"));
    let behind = log.sink();
    ui.on_behind(move || behind("behind"));
    let second = log.sink();
    ui.on_second_pressed(move || second("second"));
    pump(0);
    (ui, log)
}

fn click_button(ui: &KitPressUnit) {
    pump(600); // Two clicks within 500 ms are a double click.
    click(&find(ui, AccessibleRole::Button, "Example"));
}

#[test]
fn a_press_area_presses_once_and_says_what_it_does() {
    on_ui_thread(|| {
        let (ui, log) = unit();
        click_button(&ui);
        assert_eq!(log.take(), ["pressed"]);
        keys(&ui, "Tab");
        assert!(ui.get_held());
        keys(&ui, "Space");
        keys(&ui, "Return");
        keys(&ui, "x");
        assert_eq!(log.take(), ["pressed", "pressed"]);

        keys(&ui, "Down");
        assert!(log.take().is_empty(), "Down presses only a button with a menu");
        ui.set_opens(true);
        keys(&ui, "Down");
        assert_eq!(log.take(), ["pressed"]);

        let (ui, log) = unit();
        ui.set_reachable(false);
        pump(0);
        keys(&ui, "Tab");
        assert!(!ui.get_held());
        click_button(&ui);
        assert_eq!(log.take(), ["pressed"]);

        for (on, hint, reason, said) in [
            (true, "H.", "R.", "H."),
            (false, "H.", "R.", "R."),
            (false, "H.", "", "H."),
            (true, "", "R.", ""),
            (false, "", "", ""),
        ] {
            ui.set_on(on);
            ui.set_hint(hint.into());
            ui.set_reason(reason.into());
            pump(0);
            let button = find(&ui, AccessibleRole::Button, "Example");
            let described = button.accessible_description().map(String::from);
            assert_eq!(described.unwrap_or_default(), said, "{on} {hint} {reason}");
        }
    });
}

#[test]
fn a_greyed_control_says_why() {
    on_ui_thread(|| {
        let (ui, log) = unit();
        keys(&ui, "Tab");
        assert!(ui.get_held());
        ui.set_on(false);
        ui.set_reason("Open a design first.".into());
        pump(0);
        click_button(&ui);
        keys(&ui, "Space");
        assert!(log.take().is_empty(), "no press and nothing behind it");
        assert!(ui.get_held(), "it keeps the keyboard");
        let position = LogicalPosition::new(50.0, 60.0);
        ui.window().dispatch_event(WindowEvent::PointerMoved { position });
        let button = PointerEventButton::Left;
        ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        pump(0);
        assert!(!ui.get_down());
        assert!(!ui.get_has_hover());
        ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    });
}

#[test]
fn a_click_takes_the_keyboard_only_where_it_should() {
    on_ui_thread(|| {
        let (ui, log) = unit();
        click_button(&ui);
        assert!(ui.get_before_held());
        assert_eq!(log.take(), ["pressed"]);

        ui.set_takes_click(true);
        let held_then = Calls::<bool>::default();
        let sink = held_then.sink();
        let weak = ui.as_weak();
        ui.on_pressed(move || sink(weak.upgrade().is_some_and(|ui| ui.get_held())));
        click_button(&ui);
        assert_eq!(held_then.take(), [true]);

        for (grab, on, taken) in [(true, true, true), (false, true, false), (true, false, false)] {
            let (ui, log) = unit();
            ui.set_grab(grab);
            ui.set_second_on(on);
            ui.set_second_there(true);
            pump(0);
            assert!(exists(&ui, "Example")); // Walking the window builds the second area.
            pump(0);
            assert_eq!(!ui.get_before_held(), taken, "{grab} {on}");
            if taken {
                keys(&ui, "Space");
                assert_eq!(log.take(), ["second"]);
            }
        }

        let (ui, _) = unit();
        ui.invoke_take();
        pump(0);
        assert!(ui.get_held());
    });
}
