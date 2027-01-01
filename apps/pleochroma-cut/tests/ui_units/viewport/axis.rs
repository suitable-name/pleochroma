//! The watcher of the Crystal Axis controls, and the light dome.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CrystalAxisModel, CrystalAxisWatcherUnit, LightDomeUnit, SettingsModel,
    SolidPreviewModel, find, keys, on_ui_thread, pump,
};
use slint::ComponentHandle as _;

/// The dome with its calls recorded.
fn dome(azimuth: f32, elevation: f32) -> (LightDomeUnit, Calls<(f32, f32)>) {
    let ui = LightDomeUnit::new().expect("the unit is built");
    ui.set_azimuth(azimuth);
    ui.set_elevation(elevation);
    let moved = Calls::<(f32, f32)>::default();
    let sink = moved.sink();
    ui.on_moved(move |az, el| sink((az, el)));
    pump(0);
    (ui, moved)
}

/// Whether `moved` is exactly one call with these angles, to a hundredth of a degree.
fn sent(moved: &Calls<(f32, f32)>, azimuth: f32, elevation: f32) -> bool {
    let calls = moved.take();
    calls.len() == 1
        && (calls[0].0 - azimuth).abs() < 0.01
        && (calls[0].1 - elevation).abs() < 0.01
}

/// The dome is a slider with a number, a range and three actions.
#[test]
fn the_light_dome_answers_a_screen_reader() {
    on_ui_thread(|| {
        let (ui, moved) = dome(358.0, 72.0);
        let slider = || find(&ui, AccessibleRole::Slider, "Main Light Azimuth");
        assert_eq!(slider().accessible_value().as_deref(), Some("358"));
        assert_eq!(slider().accessible_value_minimum(), Some(0.0));
        assert_eq!(slider().accessible_value_maximum(), Some(360.0));
        assert_eq!(slider().accessible_value_step(), Some(5.0));
        let said = slider().accessible_description().expect("a description");
        assert!(
            said.starts_with("Elevation 72 degrees. Left and right arrows turn the azimuth"),
            "{said}"
        );

        slider().invoke_accessible_increment_action();
        assert!(sent(&moved, 3.0, 72.0));
        slider().invoke_accessible_decrement_action();
        assert!(sent(&moved, 358.0, 72.0));
        slider().set_accessible_value("90");
        assert!(sent(&moved, 90.0, 72.0));
        slider().set_accessible_value("north");
        assert_eq!(moved.take(), [] as [(f32, f32); 0]);

        ui.set_dome_enabled(false);
        pump(0);
        slider().invoke_accessible_increment_action();
        slider().invoke_accessible_decrement_action();
        slider().set_accessible_value("10");
        assert_eq!(moved.take(), [] as [(f32, f32); 0]);

        ui.set_dome_enabled(true);
        ui.set_map_mode(true);
        pump(0);
        let dial = find(&ui, AccessibleRole::Slider, "Map Rotation Dial");
        assert_eq!(
            dial.accessible_description().as_deref(),
            Some("Arrow keys turn the map; Shift for finer steps.")
        );
        dial.invoke_accessible_increment_action();
        assert!(sent(&moved, 95.0, 72.0));
    });
}

/// The arrow keys, with Shift, the wrap, the limits and the map mode.
#[test]
fn the_dome_keeps_its_keys() {
    on_ui_thread(|| {
        let (ui, moved) = dome(2.0, 88.0);
        keys(&ui, "Tab");
        for (chord, azimuth, elevation) in [
            ("Left", 357.0, 88.0),
            ("Shift+Right", 358.0, 88.0),
            ("Up", 358.0, 88.8),
            ("Down", 358.0, 86.8),
            ("Shift+Down", 358.0, 86.3),
        ] {
            keys(&ui, chord);
            assert!(sent(&moved, azimuth, elevation), "{chord}");
        }
        ui.set_map_mode(true);
        pump(0);
        keys(&ui, "Up");
        keys(&ui, "A");
        assert_eq!(moved.take(), [] as [(f32, f32); 0]);
    });
}

/// Fails when a change of several axis controls in one turn asks more than once.
#[test]
fn one_change_of_the_axis_controls_asks_once() {
    on_ui_thread(|| {
        let ui = CrystalAxisWatcherUnit::new().expect("the unit is built");
        let axis = ui.global::<CrystalAxisModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        axis.on_overlay_changed(move || sink(()));
        pump(0);
        calls.clear();
        let settings = ui.global::<SettingsModel>();
        let change_tilt_and_azimuth = || {
            settings.set_c_axis_tilt_deg(30.0);
            settings.set_c_axis_azimuth_deg(40.0);
        };
        let change_second = || {
            axis.set_second_set(true);
            axis.set_second_deg(15.0);
        };

        change_tilt_and_azimuth();
        pump(0);
        assert_eq!(calls.take().len(), 1);
        change_second();
        pump(0);
        assert_eq!(calls.take().len(), 1);
        change_tilt_and_azimuth();
        change_second();
        pump(0);
        assert_eq!(calls.take().len(), 0);
        ui.global::<SolidPreviewModel>().set_view_mode(3);
        pump(0);
        assert_eq!(calls.take().len(), 1);
    });
}
