//! Objective controls and their keyboard and reader hints.

use super::texts;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, OptimizeModel, OptimizeTabUnit, click, exists, find, keys,
    on_ui_thread, pump,
};
use slint::ComponentHandle as _;

#[test]
fn the_custom_sliders_report_each_change() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let model = ui.global::<OptimizeModel>();
        model.set_preset_labels(texts(&["Balanced", "Custom"]));
        model.set_preset_index(1);
        // The Tone and the Lively weight as they stand at each call.
        let calls = Calls::<(f32, f32)>::default();
        let sink = calls.sink();
        let weak = ui.as_weak();
        model.on_settings_edited(move || {
            let ui = weak.upgrade().expect("the unit lives");
            let editor = ui.global::<EditorModel>();
            sink((
                editor.get_optimize_weight_tone(),
                editor.get_optimize_weight_lively(),
            ));
        });
        pump(0);
        // The click that hands the slider the keyboard may move it; its calls do not count.
        let take_hold = |name: &str| {
            pump(600);
            click(&find(&ui, AccessibleRole::Slider, name));
            pump(0);
            calls.clear();
        };
        let press = |key: &str| {
            keys(&ui, key);
            pump(0);
            calls.take()
        };

        take_hold("Tone Weight");
        let tones = |list: Vec<(f32, f32)>| list.into_iter().map(|call| call.0).collect::<Vec<_>>();
        assert_eq!(tones(press("End")), [3.0]);
        assert!(
            press("End").is_empty(),
            "an unchanged value is not reported"
        );
        assert_eq!(tones(press("Home")), [-3.0]);

        take_hold("Lively Weight");
        let livelies =
            |list: Vec<(f32, f32)>| list.into_iter().map(|call| call.1).collect::<Vec<_>>();
        assert_eq!(livelies(press("End")), [30.0]);
        assert_eq!(livelies(press("Home")), [0.0]);

        take_hold("Yield Weight");
        assert!(press("End").is_empty(), "the Yield slider feeds neither");

        ui.global::<EditorModel>().set_optimize_weight_tone(1.0);
        pump(0);
        assert!(
            calls.take().is_empty(),
            "a value set by Rust is not reported"
        );
    });
}

#[test]
fn the_tone_note_shows_while_the_aim_is_active() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let model = ui.global::<OptimizeModel>();
        model.set_preset_labels(texts(&["Balanced", "Custom"]));
        model.set_preset_index(1);
        for (active, note, tone, shown) in [
            (true, "Size rule", 0.0, true),
            (false, "Size rule", 2.0, false),
            (true, "", 0.0, false),
        ] {
            model.set_tone_active(active);
            model.set_tone_note(note.into());
            ui.global::<EditorModel>().set_optimize_weight_tone(tone);
            pump(0);
            assert_eq!(
                exists(&ui, "Size rule"),
                shown,
                "active {active}, note {note:?}, tone {tone}"
            );
        }
    });
}

/// The slider takes its end from the model, where Rust puts the limit of the parser.
#[test]
fn the_yield_slider_ends_where_the_parser_does() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let model = ui.global::<OptimizeModel>();
        model.set_preset_labels(texts(&["Balanced", "Lively", "Custom"]));
        model.set_preset_index(2);
        model.set_max_yield_weight(3.0);
        pump(0);
        for (label, fragment) in [
            ("Windowing Weight", "importance of windowing"),
            ("Extinction Weight", "importance of extinction"),
            (
                "Tilt Brilliance Weight",
                "brilliance when the stone is tilted",
            ),
        ] {
            let said = find(&ui, AccessibleRole::TextInput, label).accessible_description();
            assert!(said.is_some_and(|text| text.contains(fragment)), "{label}");
        }
        click(&find(
            &ui,
            AccessibleRole::TextInput,
            "Tilt Brilliance Weight",
        ));
        // The slider is the next stop.
        keys(&ui, "Tab");
        let value = || ui.global::<EditorModel>().get_optimize_weight_yield();
        keys(&ui, "End");
        assert_eq!(value(), 3.0);
        model.set_max_yield_weight(2.0);
        pump(0);
        keys(&ui, "End");
        assert_eq!(value(), 2.0);
        keys(&ui, "Home");
        assert_eq!(value(), 0.0);
    });
}
