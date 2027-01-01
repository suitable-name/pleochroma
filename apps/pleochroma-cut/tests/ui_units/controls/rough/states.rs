//! What the controls of the photo windows say: whether a choice is on, why a control is off,
//! and how they follow a running step.

use super::{list, param, press, texts, zone_editor};
use crate::wrapping::wraps_at_words;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, ImportSlot, MarkToolbarUnit, PhotoFilesRowUnit,
    RoughPillUnit, StepButtonsUnit, StepStripUnit, WizardMarkToolsUnit, ZoneEditorUnit,
    ZoneListRow, click, exists, find, holds_focus, keys, on_ui_thread, pump,
};

const HINT: &str = "Edit the rig by hand.";
const RUNNING: &str = "A step is running. Wait for it or press Cancel.";
const CALIBRATING: &str = "A calibration is running. Wait for it to finish.";

fn button<T: slint::ComponentHandle>(ui: &T, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

fn description(element: &ElementHandle) -> String {
    element
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

/// The pill "Rig" and the count of its `clicked` calls.
fn pill(choice: bool, active: bool, enabled: bool, reason: &str) -> (RoughPillUnit, Calls<()>) {
    let ui = RoughPillUnit::new().expect("the unit is built");
    ui.set_choice(choice);
    ui.set_active(active);
    ui.set_enabled(enabled);
    ui.set_reason(reason.into());
    let calls = Calls::<()>::default();
    let sink = calls.sink();
    ui.on_clicked(move || sink(()));
    pump(0);
    (ui, calls)
}

#[test]
fn a_pill_that_is_a_choice_says_whether_it_is_on() {
    on_ui_thread(|| {
        let busy = "A step is running.";
        for (choice, active, enabled, reason, checked, said) in [
            (true, true, true, "", true, HINT),
            (true, false, true, "", false, HINT),
            (false, true, true, "", false, HINT),
            (true, true, false, busy, true, busy),
            (false, false, false, busy, false, busy),
            (true, false, false, "", false, HINT),
        ] {
            let (ui, _calls) = pill(choice, active, enabled, reason);
            let case = format!("{choice} {active} {enabled} {reason:?}");
            let shown = button(&ui, "Rig");
            assert_eq!(shown.accessible_checkable(), Some(choice), "{case}");
            assert_eq!(shown.accessible_checked(), Some(checked), "{case}");
            assert_eq!(shown.accessible_enabled(), Some(enabled), "{case}");
            assert_eq!(description(&shown), said, "{case}");
        }

        for enabled in [true, false] {
            let (ui, calls) = pill(true, false, enabled, "");
            let expected = usize::from(enabled);
            keys(&ui, "Tab");
            for (key, count) in [("Space", expected), ("Return", expected), ("A", 0)] {
                keys(&ui, key);
                assert_eq!(calls.take().len(), count, "{key} {enabled}");
            }
            click(&button(&ui, "Rig"));
            pump(600);
            assert_eq!(calls.take().len(), expected, "click {enabled}");
            button(&ui, "Rig").invoke_accessible_default_action();
            assert_eq!(calls.take().len(), expected, "action {enabled}");
        }

        for choice in [true, false] {
            let (ui, _calls) = pill(choice, false, true, "");
            click(&button(&ui, "Rig"));
            pump(600);
            assert_eq!(holds_focus(&ui, "RoughPillUnit::pill"), choice, "{choice}");
        }

        let (ui, _calls) = pill(false, false, true, "");
        assert!((ui.get_pill_height() - 20.0).abs() < 0.1);
        ui.set_field_height(true);
        pump(0);
        assert!((ui.get_pill_height() - 32.0).abs() < 0.1);
    });
}

/// The parameter box, the two number fields and every pill of the zone editor.
const ZONE_BUTTONS: [&str; 5] = ["Lock", "Remove", "Undo Zone Edit", "Half Space", "Slab"];
const ZONE_FIELDS: [&str; 3] = ["outer radius", "Softness (mm)", "Refinement Iterations"];

fn zone_calls(ui: &ZoneEditorUnit) -> Calls<()> {
    let calls = Calls::<()>::default();
    let sink = calls.sink();
    ui.on_remove_zone(move |_| sink(()));
    let sink = calls.sink();
    ui.on_undo_zone_edit(move || sink(()));
    let sink = calls.sink();
    ui.on_add_zone(move |_| sink(()));
    let sink = calls.sink();
    ui.on_toggle_lock(move |_| sink(()));
    calls
}

#[test]
fn no_control_of_a_running_step_looks_ready() {
    on_ui_thread(|| {
        let ui = zone_editor(vec![param("outer radius", "3")]);
        let calls = zone_calls(&ui);
        for busy in [true, false] {
            ui.set_busy(busy);
            pump(0);
            for label in ZONE_BUTTONS {
                let element = button(&ui, label);
                assert_eq!(element.accessible_enabled(), Some(!busy), "{label}");
                if busy {
                    assert_eq!(description(&element), RUNNING, "{label}");
                }
                press(&ui, label);
                assert_eq!(calls.take().len(), usize::from(!busy), "{label} {busy}");
            }
            for label in ZONE_FIELDS {
                let field = find(&ui, AccessibleRole::TextInput, label);
                assert_eq!(field.accessible_enabled(), Some(!busy), "{label}");
                if busy {
                    assert_eq!(description(&field), RUNNING, "{label}");
                }
            }
        }

        let ui = WizardMarkToolsUnit::new().expect("the unit is built");
        let pressed = Calls::<()>::default();
        let sink = pressed.sink();
        ui.on_undo(move || sink(()));
        let sink = pressed.sink();
        ui.on_clear(move || sink(()));
        for busy in [true, false] {
            ui.set_busy(busy);
            pump(0);
            let marking = if ui.get_mark_mode() { "Marking On" } else { "Marking Off" };
            assert_eq!(button(&ui, marking).accessible_enabled(), Some(true), "{busy}");
            for label in ["Undo Point", "Clear Marks"] {
                let element = button(&ui, label);
                assert_eq!(element.accessible_enabled(), Some(!busy), "{label}");
                if busy {
                    assert_eq!(description(&element), RUNNING, "{label}");
                }
                press(&ui, label);
                assert_eq!(pressed.take().len(), usize::from(!busy), "{label} {busy}");
            }
        }
    });
}

#[test]
fn the_calibration_switches_the_marking_buttons_off() {
    on_ui_thread(|| {
        let ui = MarkToolbarUnit::new().expect("the unit is built");
        let calls = Calls::<&str>::default();
        let sink = calls.sink();
        ui.on_undo(move || sink("undo"));
        let sink = calls.sink();
        ui.on_clear(move || sink("clear"));
        for busy in [true, false] {
            ui.set_busy(busy);
            ui.set_mode_index(0);
            ui.set_zoom(1);
            pump(0);
            for label in ["Undo Click", "Clear View"] {
                let element = button(&ui, label);
                assert_eq!(element.accessible_enabled(), Some(!busy), "{label}");
                if busy {
                    assert_eq!(description(&element), CALIBRATING, "{label}");
                }
                press(&ui, label);
            }
            let expected: &[&str] = if busy { &[] } else { &["undo", "clear"] };
            assert_eq!(calls.take(), expected, "{busy}");
            press(&ui, "Dot");
            press(&ui, "4x");
            assert_eq!((ui.get_mode_index(), ui.get_zoom()), (1, 4), "{busy}");
        }
    });
}

fn base_zone_rows() -> Vec<ZoneListRow> {
    let zone = |title: &str, selected: bool| ZoneListRow {
        title: title.into(),
        summary: "Numbers".into(),
        selected,
    };
    vec![
        zone("Base Zone", false),
        zone("Zone 1: Slab", false),
        zone("Zone 2: Cylinder", true),
    ]
}

#[test]
fn a_zone_is_chosen_with_the_keyboard() {
    on_ui_thread(|| {
        let ui = zone_editor(Vec::new());
        ui.set_zone_rows(list(base_zone_rows()));
        ui.set_shape_names(texts(&[]));
        pump(0);
        let selected = Calls::default();
        ui.on_select_zone(selected.sink());
        let removed = Calls::default();
        ui.on_remove_zone(removed.sink());

        let row = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        let names = [
            "Base Zone, Numbers",
            "Zone 1: Slab, Numbers",
            "Zone 2: Cylinder, Numbers",
        ];
        for (at, name) in names.into_iter().enumerate() {
            assert_eq!(row(name).accessible_checked(), Some(at == 2), "{name}");
            let said = description(&row(name));
            let end = if at == 0 {
                "The color everywhere outside the zones. It has no numbers."
            } else {
                "Edit this zone's numbers."
            };
            assert!(said.ends_with(end), "{name}: {said}");
        }

        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(selected.take(), [1]);
        keys(&ui, "Tab");
        keys(&ui, "Return");
        assert_eq!(removed.take(), [1]);
        click(&row(names[2]));
        pump(600);
        assert_eq!(selected.take(), [2]);

        ui.set_busy(true);
        pump(0);
        keys(&ui, "Space");
        assert_eq!(selected.take(), [2], "a row still selects while a step runs");
    });
}

#[test]
fn the_step_strip_shows_each_reason() {
    on_ui_thread(|| {
        let ui = StepStripUnit::new().expect("the unit is built");
        ui.set_titles(texts(&["Checklist", "Photos", "Calibration"]));
        ui.set_step_ok(list(vec![true, false, true]));
        ui.set_reasons(texts(&["", "Pick a camera rig first.", ""]));
        pump(0);
        let pills = ["1 Checklist", "2 Photos", "3 Calibration"];
        let read = |label: &str| {
            let element = button(&ui, label);
            (element.accessible_enabled(), description(&element))
        };
        assert_eq!(read(pills[0]), (Some(true), "Go to this step.".to_owned()));
        assert_eq!(
            read(pills[1]),
            (Some(false), "Pick a camera rig first.".to_owned())
        );
        assert_eq!(read(pills[2]), (Some(true), "Go to this step.".to_owned()));
        assert_eq!(button(&ui, pills[0]).accessible_checked(), Some(true));

        ui.set_busy(true);
        pump(0);
        for label in pills {
            assert_eq!(read(label).0, Some(false), "{label}");
        }
        assert!(exists(&ui, "Cancel"));
        ui.set_busy(false);
        ui.set_reasons(texts(&[""]));
        pump(0);
        assert_eq!(read(pills[1]), (Some(false), "Go to this step.".to_owned()));

        let ui = StepButtonsUnit::new().expect("the unit is built");
        ui.set_next_hint("Apply the calibration first.".into());
        let state = |label: &str| {
            let element = button(&ui, label);
            (element.accessible_enabled(), description(&element))
        };
        let on = |text: &str| (Some(true), text.to_owned());
        let off = |text: &str| (Some(false), text.to_owned());
        for (step, next_ok, busy, back, next) in [
            (
                0,
                true,
                false,
                off("This is the first step."),
                on("Apply the calibration first."),
            ),
            (
                1,
                false,
                false,
                on("The previous step."),
                off("Apply the calibration first."),
            ),
            (7, true, false, on("The previous step."), off("This is the last step.")),
            (1, true, true, off(RUNNING), off(RUNNING)),
        ] {
            ui.set_step(step);
            ui.set_step_ok(list(vec![next_ok; 8]));
            ui.set_busy(busy);
            pump(0);
            assert_eq!(state("Back"), back, "{step} {next_ok} {busy}");
            assert_eq!(state("Next"), next, "{step} {next_ok} {busy}");
        }
    });
}

#[test]
fn the_status_of_a_view_is_never_cut() {
    on_ui_thread(|| {
        let ui = PhotoFilesRowUnit::new().expect("the unit is built");
        ui.set_row_width(380.0);
        let show = |status: &str| {
            ui.set_slot(ImportSlot {
                name: "Front".into(),
                status: status.into(),
                ..ImportSlot::default()
            });
            pump(0);
            ui.get_row_height()
        };
        let bare = show("");
        assert!(exists(&ui, "Front"));

        let short = show("ready to prepare");
        assert!(short > bare, "{short} {bare}");
        assert!(exists(&ui, "Front"));
        assert!(!exists(&ui, "Front \u{2014} ready to prepare"));

        // The test font breaks a text only at its line breaks.
        let long = "from the saved plan's cache, 85 % usable\n(load the photos and prepare to replace)";
        let grown = show(long);
        let status = find(&ui, AccessibleRole::Text, long).size().height;
        assert!(status >= 20.0, "{status}");
        assert!((grown - bare - status - 2.0).abs() < 0.5, "{grown} {bare} {status}");
        assert!(wraps_at_words(
            "../../crates/pleochroma-ui-kit/ui/components/kit/wrap_text.slint",
            "note"
        ));
    });
}
