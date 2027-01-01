//! The tilt chart: its curves or the reason there are none, the hover card with its picture, and
//! the chosen angle with the mouse, the keys and a screen reader.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, TiltCurveChartUnit, TiltModel, exists, exists_id, find, find_id,
    holds_focus, keys, on_ui_thread, pump,
};
use slint::{
    ComponentHandle as _, LogicalPosition, ModelRc, VecModel,
    platform::{PointerEventButton, WindowEvent},
};

const CARD: &str = "TiltCurveChart::tooltip_card";
const PICTURE: &str = "Stone at This Tilt";

/// The chart with three level curves of 181 samples.
fn chart_with_curves() -> TiltCurveChartUnit {
    let ui = TiltCurveChartUnit::new().expect("the unit is built");
    let level = |value: f32| ModelRc::new(VecModel::from(vec![value; 181]));
    ui.set_brilliance(level(62.0));
    ui.set_windowing(level(0.0));
    ui.set_extinction(level(12.0));
    pump(0);
    ui
}

/// Moves the pointer onto the plot at `tilt` degrees; the plot has 5 px for each degree.
fn pointer_at(ui: &TiltCurveChartUnit, tilt: f32) {
    let position = LogicalPosition::new((tilt + 90.0).mul_add(5.0, 32.0), 80.0);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(0);
    // Looking for the card creates it, as drawing the window does.
    assert!(exists_id(ui, CARD), "no card at {tilt} degrees");
    pump(0);
}

/// The first moment of a hover asks for the picture, and later only a change asks.
#[test]
fn entering_the_chart_asks_for_the_picture_of_that_angle() {
    on_ui_thread(|| {
        const NOTHING: [(i32, f32); 0] = [];
        let ui = chart_with_curves();
        let asked = Calls::<(i32, f32)>::default();
        let sink = asked.sink();
        ui.on_asked(move |axis, tilt| sink((axis, tilt)));

        pointer_at(&ui, 45.0);
        assert_eq!(asked.take(), [(0, 45.0)], "the card is created");
        pointer_at(&ui, 45.0);
        assert_eq!(asked.take(), NOTHING, "nothing changed");
        pointer_at(&ui, 45.5);
        assert_eq!(asked.take(), [(0, 45.5)], "another angle");
        ui.set_axis(1);
        pump(0);
        assert_eq!(asked.take(), [(1, 45.5)], "another axis");
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(0);
        assert!(!exists_id(&ui, CARD), "the card left with the pointer");
        pointer_at(&ui, 45.5);
        assert_eq!(asked.take(), [(1, 45.5)], "the card is created again");
        ui.global::<TiltModel>().set_hover_inspect(true);
        pointer_at(&ui, 10.0);
        assert_eq!(asked.take(), NOTHING, "the inspection owns the picture");
        ui.global::<TiltModel>().set_hover_inspect(false);
        pump(0);
        assert_eq!(asked.take(), [(1, 10.0)], "the inspection is closed");
    });
}

/// The small picture is drawn only for the card's own axis and angle.
#[test]
fn a_card_never_shows_the_picture_of_another_angle() {
    on_ui_thread(|| {
        let ui = chart_with_curves();
        pointer_at(&ui, 45.0);
        let model = ui.global::<TiltModel>();
        let card_height = || find_id(&ui, CARD).size().height;
        // The heading stands under the place of the picture.
        let heading_top = || {
            find(&ui, AccessibleRole::Text, "Tilt 45°")
                .absolute_position()
                .y
        };
        let mut heights = Vec::new();
        let mut tops = Vec::new();
        for (ready, axis, tilt, shown) in [
            (true, 0, 45.0, true),
            (true, 0, 10.0, false),
            (true, 1, 45.0, false),
            (false, 0, 45.0, false),
        ] {
            model.set_hover_ready(ready);
            model.set_hover_axis(axis);
            model.set_hover_tilt(tilt);
            pump(0);
            assert_eq!(exists(&ui, PICTURE), shown, "{ready} {axis} {tilt}");
            heights.push(card_height());
            tops.push(heading_top());
        }
        assert!(
            tops.iter().all(|top| (top - tops[0]).abs() < 0.01),
            "the place is kept free without a picture: {tops:?}"
        );
        assert!(
            heights.iter().all(|h| (h - heights[0]).abs() < 0.01),
            "{heights:?}"
        );

        model.set_hover_ready(true);
        model.set_hover_axis(0);
        model.set_hover_tilt(45.0);
        model.set_hover_inspect(true);
        pump(0);
        assert!(!exists(&ui, PICTURE), "the inspection shows the picture");
        let inspecting = card_height();
        assert!(
            (heights[0] - inspecting - 58.0).abs() < 0.01,
            "{heights:?} against {inspecting}"
        );
        // 48 px of the place and 2 px of spacing.
        let raised = heading_top();
        assert!(
            (tops[0] - raised - 50.0).abs() < 0.01,
            "{tops:?} against {raised}"
        );
    });
}

/// Records each chosen angle and keeps it in the model, limited as the dialog does.
fn choosing(ui: &TiltCurveChartUnit) -> Calls<f32> {
    let chosen = Calls::<f32>::default();
    let sink = chosen.sink();
    let weak = ui.as_weak();
    ui.on_chosen(move |tilt| {
        sink(tilt);
        if let Some(ui) = weak.upgrade() {
            ui.global::<TiltModel>()
                .set_chosen_tilt(tilt.clamp(-90.0, 90.0));
        }
    });
    chosen
}

/// The point of the window `tilt` degrees along the plot, at half its height.
fn on_plot(tilt: f32) -> LogicalPosition {
    LogicalPosition::new((tilt + 90.0).mul_add(5.0, 32.0), 80.0)
}

fn move_to(ui: &TiltCurveChartUnit, position: LogicalPosition) {
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(0);
}

fn press(ui: &TiltCurveChartUnit, position: LogicalPosition, button: PointerEventButton) {
    move_to(ui, position);
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    pump(0);
}

fn release(ui: &TiltCurveChartUnit, position: LogicalPosition, button: PointerEventButton) {
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(0);
}

/// Tabs until the plot holds the keyboard.
fn focus_plot(ui: &TiltCurveChartUnit) {
    for _ in 0..5 {
        if holds_focus(ui, "TiltCurveChart::plot_keys") {
            return;
        }
        keys(ui, "Tab");
    }
    assert!(holds_focus(ui, "TiltCurveChart::plot_keys"));
}

/// Only a pressed left button chooses, on the half degree.
#[test]
fn a_click_and_a_drag_choose_an_angle_and_pointing_does_not() {
    on_ui_thread(|| {
        const NOTHING: [f32; 0] = [];
        let ui = chart_with_curves();
        let chosen = choosing(&ui);
        let left = PointerEventButton::Left;
        let right = PointerEventButton::Right;

        move_to(&ui, on_plot(30.0));
        move_to(&ui, on_plot(60.0));
        assert_eq!(chosen.take(), NOTHING, "pointing");

        press(&ui, on_plot(30.1), left);
        move_to(&ui, on_plot(45.0));
        release(&ui, on_plot(45.0), left);
        assert_eq!(chosen.take(), [30.0, 45.0], "press and drag");
        assert!(holds_focus(&ui, "TiltCurveChart::plot_keys"));

        move_to(&ui, on_plot(50.0));
        assert_eq!(chosen.take(), NOTHING, "after the release");

        press(&ui, on_plot(10.0), right);
        release(&ui, on_plot(10.0), right);
        assert_eq!(chosen.take(), NOTHING, "the right button");

        let outside = LogicalPosition::new(-8.0, 80.0);
        press(&ui, on_plot(0.0), left);
        move_to(&ui, outside);
        release(&ui, outside, left);
        let drag = chosen.take();
        assert_eq!(drag.first(), Some(&0.0), "{drag:?}");
        assert_eq!(drag.last(), Some(&-90.0), "{drag:?}");
    });
}

/// Four keys choose, all others pass through.
#[test]
fn the_keyboard_chooses_an_angle() {
    on_ui_thread(|| {
        let ui = chart_with_curves();
        let chosen = choosing(&ui);
        focus_plot(&ui);
        for key in [
            "Right", "Right", "Left", "End", "Right", "Home", "Left", "Up", "A",
        ] {
            keys(&ui, key);
        }
        assert_eq!(
            chosen.take(),
            [1.0, 2.0, 1.0, 90.0, 91.0, -90.0, -91.0]
        );
        let chosen_tilt = ui.global::<TiltModel>().get_chosen_tilt();
        assert_eq!(chosen_tilt.to_bits(), (-90.0_f32).to_bits());
        let slider = find(&ui, AccessibleRole::Slider, "Tilt Angle");
        assert_eq!(
            slider.accessible_value().as_deref(),
            Some("-90 degrees: brilliance 62 %, windowing 0 %, extinction 12 %")
        );
    });
}

/// The card reads the hovered angle, or the chosen one while there is no pointer.
#[test]
fn the_card_shows_for_the_pointer_and_for_the_keyboard() {
    on_ui_thread(|| {
        for (pointer, focus, text) in [
            (None, false, None),
            (None, true, Some("Tilt 30°")),
            (Some(45.0), false, Some("Tilt 45°")),
            (Some(45.0), true, Some("Tilt 45°")),
        ] {
            let ui = chart_with_curves();
            ui.global::<TiltModel>().set_chosen_tilt(30.0);
            if focus {
                focus_plot(&ui);
            }
            if let Some(tilt) = pointer {
                move_to(&ui, on_plot(tilt));
            }
            pump(0);
            let row = format!("{pointer:?} {focus}");
            assert_eq!(exists_id(&ui, CARD), text.is_some(), "{row}");
            if let Some(text) = text {
                assert!(exists(&ui, text), "{row}");
            }
            if pointer.is_none() && focus {
                let top = find_id(&ui, CARD).absolute_position().y;
                assert!((10.0..=150.0).contains(&top), "{top}");
            }
        }
    });
}

/// The three accessible actions call `tilt_chosen`.
#[test]
fn a_screen_reader_can_move_the_angle() {
    on_ui_thread(|| {
        const NOTHING: [f32; 0] = [];
        let ui = chart_with_curves();
        ui.global::<TiltModel>().set_chosen_tilt(30.0);
        pump(0);
        let chosen = choosing(&ui);
        let slider = find(&ui, AccessibleRole::Slider, "Tilt Angle");
        assert_eq!(slider.accessible_value_minimum(), Some(-90.0));
        assert_eq!(slider.accessible_value_maximum(), Some(90.0));
        assert_eq!(slider.accessible_value_step(), Some(1.0));

        slider.invoke_accessible_increment_action();
        pump(0);
        assert_eq!(chosen.take(), [31.0]);
        slider.invoke_accessible_decrement_action();
        pump(0);
        assert_eq!(chosen.take(), [30.0]);
        slider.set_accessible_value("12.5");
        pump(0);
        assert_eq!(chosen.take(), [12.5]);
        slider.set_accessible_value("abc");
        pump(0);
        assert_eq!(chosen.take(), NOTHING);
    });
}

#[test]
fn an_empty_chart_says_what_it_waits_for_or_why_it_is_empty() {
    on_ui_thread(|| {
        const SWEEPING: &str =
            "Sweeping \u{b1}90\u{b0} across all 4 axes (181 points x 4, Linux reference ~29.5 s)...";
        const NONE: &str = "There are no curves for the stone on screen.";
        let ui = TiltCurveChartUnit::new().expect("the unit is built");
        for (ready, loading, problem, shown) in [
            (false, true, "", Some(SWEEPING)),
            (false, true, "x", Some(SWEEPING)),
            (false, false, "x", Some("x")),
            (false, false, "", Some(NONE)),
            (true, false, "x", None),
        ] {
            ui.set_ready(ready);
            ui.set_loading(loading);
            ui.set_problem(problem.into());
            pump(0);
            for text in [SWEEPING, "x", NONE] {
                assert_eq!(
                    exists(&ui, text),
                    shown == Some(text),
                    "{ready} {loading} {problem:?}: {text}"
                );
            }
        }
    });
}
