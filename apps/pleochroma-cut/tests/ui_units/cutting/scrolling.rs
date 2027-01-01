//! Cutting Mode shows what the keyboard rests on, scrolls its page with the arrows and names its
//! keys.

use super::{ask_by_mouse, key, noted, opened, rest_at};
use pleochroma_cut_ui_units::{
    AccessibleRole, ControlRules, CuttingModeModel, CuttingModeScreenUnit, ElementHandle, exists,
    find, on_ui_thread, pump,
};
use slint::{ComponentHandle, SharedString, platform::Key};

const KEYS: &str = "Left and Right: change step  \u{b7}  Space or D: mark done and go on  \u{b7}  \
                    Up and Down: scroll  \u{b7}  Esc: leave";
const QUESTION_KEYS: &str =
    "Tab: choose an answer  \u{b7}  Enter: press it  \u{b7}  Esc: keep my marks";

fn near(value: f32, wanted: f32) -> bool {
    (value - wanted).abs() < 0.01
}

/// The window's size in logical pixels.
fn window_size(ui: &CuttingModeScreenUnit) -> (f32, f32) {
    let window = ui.window();
    let size = window.size().to_logical(window.scale_factor());
    (size.width, size.height)
}

#[test]
fn a_scroll_reveals_no_more_than_it_must() {
    on_ui_thread(|| {
        let ui = opened(4, 4);
        let rules = ui.global::<ControlRules>();
        for (top, height, y, visible, wanted) in [
            (100.0, 50.0, 0.0, 200.0, 0.0),
            (300.0, 50.0, 0.0, 200.0, -150.0),
            (20.0, 50.0, -100.0, 200.0, -20.0),
            (150.0, 50.0, 0.0, 200.0, 0.0),
            (151.0, 50.0, 0.0, 200.0, -1.0),
        ] {
            let found = rules.invoke_reveal_y(top, height, y, visible);
            assert!(near(found, wanted), "{top} {height} {y} {visible}: {found}");
        }
        for (y, steps, visible, content, wanted) in [
            (0.0, 1, 200.0, 500.0, -60.0),
            (0.0, 6, 200.0, 500.0, -300.0),
            (-60.0, -1, 200.0, 500.0, 0.0),
            (0.0, -1, 200.0, 500.0, 0.0),
            (0.0, 1, 500.0, 200.0, 0.0),
            (-60.0, 0, 200.0, 500.0, -60.0),
        ] {
            let found = rules.invoke_scrolled_y(y, steps, visible, content);
            assert!(near(found, wanted), "{y} {steps} {visible} {content}: {found}");
        }
        for (partner, y, wanted) in [(11, 0.0, -182.0), (0, -182.0, 0.0), (3, -52.0, -52.0)] {
            let found = rules.invoke_partner_scroll_y(partner, y, 12);
            assert!(near(found, wanted), "{partner} {y}: {found}");
        }
    });
}

/// Whether the cell of step `step` (from 1) is drawn inside the window.
fn step_in_window(ui: &CuttingModeScreenUnit, step: i32) -> bool {
    let label = format!("Go to Step {step}, S{step}");
    if !exists(ui, &label) {
        return false;
    }
    let cell = find(ui, AccessibleRole::Button, &label);
    let (width, height) = window_size(ui);
    let at = cell.absolute_position();
    let size = cell.size();
    at.x >= 0.0 && at.y >= 0.0 && at.x + size.width <= width && at.y + size.height <= height
}

#[test]
fn the_ring_is_always_on_screen() {
    on_ui_thread(|| {
        let ui = opened(40, 4);
        let model = ui.global::<CuttingModeModel>();
        key(&model, Key::Tab);
        key(&model, Key::Tab);
        for step in 0..40 {
            key(&model, Key::Tab);
            pump(50);
            assert_eq!(model.get_focused_step(), step);
            assert_eq!(model.get_focused_chip(), -1);
            assert!(step_in_window(&ui, step + 1), "step {}", step + 1);
        }
        key(&model, Key::Tab);
        pump(50);
        assert_eq!(model.get_focused_step(), -1);
        assert_eq!(model.get_focused_chip(), 0);
        assert!(step_in_window(&ui, 1));
    });
}

/// The top and the bottom of the body: under the header and the strip, above the footer.
fn body(ui: &CuttingModeScreenUnit) -> (f32, f32) {
    (132.0, window_size(ui).1 - 104.0)
}

fn lies_in_body(ui: &CuttingModeScreenUnit, element: &ElementHandle) -> bool {
    let (top, bottom) = body(ui);
    let at = element.absolute_position().y;
    at >= top - 1.0 && at + element.size().height <= bottom + 1.0
}

fn heading_y(ui: &CuttingModeScreenUnit) -> f32 {
    find(ui, AccessibleRole::Text, "Step 1 of 4")
        .absolute_position()
        .y
}

fn press_times(model: &CuttingModeModel<'_>, arrow: Key, times: usize) {
    for _ in 0..times {
        key(model, arrow);
    }
    pump(100);
}

#[test]
fn a_focused_chip_and_the_wheel_scroll_into_view() {
    on_ui_thread(|| {
        for (width, height, stacked) in [(900.0, 600.0, true), (1200.0, 500.0, false)] {
            let ui = opened(4, 16);
            pleochroma_cut_ui_units::resize!(ui, width, height);
            let model = ui.global::<CuttingModeModel>();
            model.set_heading("Step 1 of 4".into());
            pump(100);
            let first_place = heading_y(&ui);
            let calls = noted(&ui);

            // The last chip: two header slots, four steps, then sixteen chips.
            rest_at(&model, 21);
            pump(100);
            let chip = find(&ui, AccessibleRole::Checkbox, "Index 16");
            assert!(lies_in_body(&ui, &chip), "{width}: the chip is not shown");

            press_times(&model, Key::DownArrow, 30);
            if stacked {
                let wheel = find(&ui, AccessibleRole::Image, "Index Wheel");
                let (top, bottom) = body(&ui);
                let at = wheel.absolute_position().y;
                let size = wheel.size().height;
                assert!(at + size / 2.0 >= top && at + size <= bottom + 1.0, "{at} {size}");
            }
            assert_eq!(model.get_step_index(), 0);
            assert_eq!(calls.take(), [] as [String; 0]);

            press_times(&model, Key::UpArrow, 30);
            assert!((heading_y(&ui) - first_place).abs() < 0.5, "{width}");

            let steps = model.get_scroll_steps();
            model.set_confirm_reset(true);
            press_times(&model, Key::DownArrow, 1);
            model.set_confirm_reset(false);
            model.invoke_handle_key(SharedString::from(Key::DownArrow), true);
            pump(100);
            assert_eq!(model.get_scroll_steps(), steps);
            assert!((heading_y(&ui) - first_place).abs() < 0.5, "{width}");
        }
    });
}

#[test]
fn the_key_line_follows_the_reset_question() {
    on_ui_thread(|| {
        let ui = opened(4, 4);
        let model = ui.global::<CuttingModeModel>();
        let shown = || (exists(&ui, KEYS), exists(&ui, QUESTION_KEYS));
        pump(50);
        assert_eq!(shown(), (true, false));
        ask_by_mouse(&ui);
        assert_eq!(shown(), (false, true));
        key(&model, Key::Escape);
        pump(50);
        assert_eq!(shown(), (true, false));
        assert!(model.get_open());
    });
}
