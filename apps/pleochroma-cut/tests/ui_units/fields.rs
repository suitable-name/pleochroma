//! Keyboard input and model bindings in value fields.

mod angle_cell;
mod design_settings;
mod faceting_machine;
mod filter_panel;
mod follow_controls;
mod inspector;
mod lighting_tab;
mod material;
pub use material::{answer_axis, answer_dispersion};
mod planner;
mod preform;
mod tier_form;
mod tilt_video;
mod typed_field;

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ValueSliderUnit, find, keys, on_ui_thread, pump,
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{Key, PointerEventButton, WindowEvent},
};

/// Each movement starts from the model's value.
#[test]
fn a_value_slider_follows_the_model_after_the_user_moved_it() {
    on_ui_thread(|| {
        let ui = ValueSliderUnit::new().expect("the unit is built");
        let moved = Calls::default();
        ui.on_moved(moved.sink());
        ui.invoke_focus_slider();
        let press = |chord, expected: &[f32]| {
            keys(&ui, chord);
            assert_eq!(moved.take(), expected, "{chord}");
        };

        // The model stays at 2, as after a refusal. The second press asks for 3 again.
        press("Right", &[3.0]);
        press("Right", &[3.0]);
        // The model changes by itself, as on undo. The next press starts there.
        ui.set_model_value(7.0);
        press("Right", &[8.0]);
        press("Shift+Right", &[7.5]);
        let slider = find(&ui, AccessibleRole::Slider, "Depth");
        assert_eq!(slider.accessible_value().as_deref(), Some("7"));

        ui.set_model_value(10.0);
        press("Right", &[]);
        press("End", &[]);
        assert_eq!(slider.accessible_value().as_deref(), Some("10"));

        ui.set_model_value(7.0);
        ui.set_value_valid(false);
        press("Right", &[]);
        press("End", &[]);
        assert_eq!(slider.accessible_enabled(), Some(false));
        assert_eq!(slider.accessible_value().as_deref(), Some("7"));

        ui.set_value_valid(true);
        ui.set_model_value(2.0);
        ui.invoke_focus_slider();
        press("Left", &[1.0]);
        press("Home", &[0.0]);
        ui.set_model_value(0.0);
        press("Left", &[]);
        press("End", &[10.0]);
        press("Home", &[]);
        press("PageUp", &[10.0]);
        press("A", &[]);
        assert_eq!(slider.accessible_value().as_deref(), Some("0"));
    });
}

/// A slider whose model takes every value it sends, as the parents in the app do.
fn slider_at(value: f32) -> (ValueSliderUnit, Calls<f32>, Calls<f32>) {
    let ui = ValueSliderUnit::new().expect("the unit is built");
    ui.set_model_value(value);
    let (moved, released) = (Calls::default(), Calls::default());
    let (note, weak) = (moved.sink(), ui.as_weak());
    ui.on_moved(move |v| {
        note(v);
        if let Some(ui) = weak.upgrade() {
            ui.set_model_value(v);
        }
    });
    ui.on_released(released.sink());
    (ui, moved, released)
}

/// Moves the pointer to `x`; with `Some(true)` it also presses there, with `Some(false)` it lets go.
fn pointer(ui: &ValueSliderUnit, x: f32, button: Option<bool>) {
    let position = LogicalPosition::new(x, 13.0);
    let left = PointerEventButton::Left;
    if button != Some(false) {
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
    }
    match button {
        Some(true) => ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: left,
        }),
        Some(false) => ui.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: left,
        }),
        None => {}
    }
    pump(0);
}

fn shift_down(ui: &ValueSliderUnit) {
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    pump(0);
}

/// Lets Shift go. Held keys belong to the toolkit, not to one window, so a Shift left down
/// would hold for every unit built after it.
fn shift_up(ui: &ValueSliderUnit) {
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    pump(0);
}

#[test]
fn a_press_on_the_thumb_that_does_not_move_sends_no_value() {
    on_ui_thread(|| {
        let rows: [(&[f32], &[f32]); 5] = [
            (&[], &[]),
            (&[53.0], &[]),
            (&[54.0, 50.0, 52.0], &[]),
            (&[55.0], &[2.0]),
            (&[49.0], &[2.0]),
        ];
        for (moves, sent) in rows {
            let (ui, moved, released) = slider_at(2.25);
            let grabbed = Calls::<()>::default();
            let sink = grabbed.sink();
            ui.on_grabbed(move || sink(()));
            pointer(&ui, 52.0, Some(true));
            for &x in moves {
                pointer(&ui, x, None);
            }
            pointer(&ui, moves.last().copied().unwrap_or(52.0), Some(false));
            assert_eq!(moved.take(), sent, "moved after {moves:?}");
            assert_eq!(released.take(), sent, "released after {moves:?}");
            assert_eq!(grabbed.take().len(), 1, "grabbed for {moves:?}");
            if sent.is_empty() {
                assert_eq!(ui.get_model_value(), 2.25);
            }
        }
    });
}

#[test]
fn a_press_on_the_rail_jumps_and_a_drag_from_the_thumb_commits_once() {
    on_ui_thread(|| {
        let (ui, moved, released) = slider_at(2.25);
        pointer(&ui, 167.0, Some(true));
        pointer(&ui, 167.0, Some(false));
        assert_eq!(moved.take(), [8.0]);
        assert_eq!(released.take(), [8.0]);

        let (ui, moved, released) = slider_at(2.25);
        pointer(&ui, 52.0, Some(true));
        pointer(&ui, 92.0, None);
        pointer(&ui, 53.0, None);
        pointer(&ui, 53.0, Some(false));
        assert_eq!(moved.take(), [4.0, 2.0]);
        assert_eq!(released.take(), [2.0]);
    });
}

#[test]
fn shift_in_the_middle_of_a_press_does_not_make_it_a_change() {
    on_ui_thread(|| {
        let (ui, moved, released) = slider_at(2.25);
        pointer(&ui, 52.0, Some(true));
        shift_down(&ui);
        pointer(&ui, 53.0, None);
        pointer(&ui, 53.0, Some(false));
        assert_eq!(moved.take(), [] as [f32; 0]);
        assert_eq!(released.take(), [] as [f32; 0]);
        shift_up(&ui);

        let (ui, moved, released) = slider_at(2.0);
        pointer(&ui, 47.0, Some(true));
        pointer(&ui, 87.0, None);
        shift_down(&ui);
        pointer(&ui, 88.0, None);
        pointer(&ui, 188.0, None);
        pointer(&ui, 188.0, Some(false));
        assert_eq!(moved.take().last(), Some(&4.5));
        assert_eq!(released.take(), [4.5]);
        shift_up(&ui);
    });
}

#[test]
fn a_key_that_reaches_no_new_value_sends_nothing() {
    on_ui_thread(|| {
        let rows: [(f32, &str, &[f32]); 10] = [
            (0.0, "Home", &[]),
            (0.0, "Left", &[]),
            (0.0, "decrement", &[]),
            (10.0, "End", &[]),
            (10.0, "Right", &[]),
            (10.0, "increment", &[]),
            (10.0, "Home", &[0.0]),
            (0.0, "End", &[10.0]),
            (9.5, "Shift+Right", &[10.0]),
            (2.0, "increment", &[3.0]),
        ];
        for (start, input, sent) in rows {
            let (ui, moved, released) = slider_at(start);
            ui.invoke_focus_slider();
            match input {
                "increment" => find(&ui, AccessibleRole::Slider, "Depth")
                    .invoke_accessible_increment_action(),
                "decrement" => find(&ui, AccessibleRole::Slider, "Depth")
                    .invoke_accessible_decrement_action(),
                chord => keys(&ui, chord),
            }
            pump(0);
            assert_eq!(moved.take(), sent, "moved, {input} at {start}");
            assert_eq!(released.take(), sent, "released, {input} at {start}");
        }
        let (ui, moved, released) = slider_at(2.0);
        ui.set_value_valid(false);
        ui.invoke_focus_slider();
        keys(&ui, "Home");
        find(&ui, AccessibleRole::Slider, "Depth").invoke_accessible_increment_action();
        pump(0);
        assert_eq!(moved.take(), [] as [f32; 0]);
        assert_eq!(released.take(), [] as [f32; 0]);
    });
}

#[test]
fn a_cancelled_press_ends_without_a_value() {
    on_ui_thread(|| {
        let (ui, _moved, released) = slider_at(2.25);
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        ui.on_cancelled(move || sink(()));
        pointer(&ui, 52.0, Some(true));
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pointer(&ui, 52.0, Some(false));
        assert_eq!(cancelled.take().len(), 1);
        assert_eq!(released.take(), [] as [f32; 0]);

        pointer(&ui, 52.0, Some(true));
        pointer(&ui, 92.0, None);
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pointer(&ui, 52.0, Some(false));
        assert_eq!(cancelled.take().len(), 1);
        assert_eq!(released.take(), [] as [f32; 0]);

        let position = LogicalPosition::new(167.0, 13.0);
        let button = PointerEventButton::Right;
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        pump(0);
        assert_eq!(cancelled.take(), [] as [(); 0]);
        assert_eq!(released.take(), [] as [f32; 0]);
    });
}
