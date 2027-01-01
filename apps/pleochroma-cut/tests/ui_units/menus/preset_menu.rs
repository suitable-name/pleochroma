//! The "Typical" menu beside a slider.

use crate::wrapping::wraps_at_words;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, KeyboardModel, PresetMenuUnit, SliderPreset, click,
    exists, find, holds_focus, keys, on_ui_thread, pump, step_focus,
};
use slint::{
    ComponentHandle, LogicalPosition, ModelRc, VecModel,
    platform::{PointerEventButton, WindowEvent},
};

const LOW: &str = "Low, 41.25°. Short.";
const LONG: &str = "The middle of the usual range for this stone,\nraised to keep two degrees over the critical angle,\nso that light stays inside the stone\nat every tilt.";

fn preset(label: &str, value: f32, value_text: &str, reason: &str) -> SliderPreset {
    SliderPreset {
        label: label.into(),
        value,
        value_text: value_text.into(),
        reason: reason.into(),
    }
}

fn steep() -> String {
    format!("Steep, 43.00°. {LONG}")
}

fn unit() -> (PresetMenuUnit, Calls<f32>) {
    let ui = PresetMenuUnit::new().expect("the unit is built");
    ui.set_presets(ModelRc::new(VecModel::from(vec![
        preset("Main", 42.5, "42.50°", "The middle of the usual range."),
        preset("Low", 41.25, "41.25°", "Short."),
        preset("Steep", 43.0, "43.00°", LONG),
    ])));
    let chosen = Calls::default();
    ui.on_chosen(chosen.sink());
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_step(move |forward| {
        if let Some(ui) = weak.upgrade() {
            step_focus(&ui, forward);
        }
    });
    pump(0);
    (ui, chosen)
}

fn button(ui: &PresetMenuUnit) -> ElementHandle {
    find(ui, AccessibleRole::Button, "Typical Values")
}

fn entry(ui: &PresetMenuUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

/// Fails when a key does not open, choose in or close the menu, or the keyboard is lost.
#[test]
fn the_typical_menu_opens_and_chooses_from_the_keyboard() {
    on_ui_thread(|| {
        let (ui, chosen) = unit();
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "PresetMenuUnit::menu_button"));
        keys(&ui, "Space");
        assert!(exists(&ui, LOW));
        keys(&ui, "Down");
        keys(&ui, "Return");
        assert_eq!(chosen.take(), [41.25]);
        assert!(!exists(&ui, LOW));
        assert!(holds_focus(&ui, "PresetMenuUnit::menu_button"));

        keys(&ui, "Down");
        keys(&ui, "Return");
        assert_eq!(chosen.take(), [42.5]);

        keys(&ui, "Return");
        keys(&ui, "Escape");
        assert!(!exists(&ui, LOW));
        keys(&ui, "Space");
        keys(&ui, "Tab");
        assert!(!exists(&ui, LOW));
        assert_eq!(chosen.take(), [] as [f32; 0]);

        keys(&ui, "A");
        assert!(!exists(&ui, LOW), "another key opens nothing");
    });
}

/// Fails when a click and a screen reader choose differently, or a press outside chooses.
#[test]
fn a_click_and_a_screen_reader_choose_the_same_way() {
    on_ui_thread(|| {
        let (ui, chosen) = unit();
        click(&button(&ui));
        click(&entry(&ui, &steep()));
        assert_eq!(chosen.take(), [43.0]);
        assert!(!exists(&ui, LOW));

        pump(600);
        button(&ui).invoke_accessible_default_action();
        pump(0);
        entry(&ui, LOW).invoke_accessible_default_action();
        pump(0);
        assert_eq!(chosen.take(), [41.25]);
        assert!(!exists(&ui, LOW));

        pump(600);
        click(&button(&ui));
        assert!(exists(&ui, LOW));
        let position = LogicalPosition::new(10.0, 300.0);
        let left = PointerEventButton::Left;
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: left,
        });
        pump(0);
        assert_eq!(chosen.take(), [] as [f32; 0]);
        assert!(!exists(&ui, LOW));
    });
}

/// Every way in, which a greyed button refuses.
fn refuses_every_input(ui: &PresetMenuUnit) {
    pump(600);
    click(&button(ui));
    assert!(!exists(ui, LOW));
    keys(ui, "Space");
    assert!(!exists(ui, LOW));
    button(ui).invoke_accessible_default_action();
    pump(0);
    assert!(!exists(ui, LOW));
    assert_eq!(button(ui).accessible_enabled(), Some(false));
}

/// Fails when an open menu stays after its button can choose nothing.
#[test]
fn a_menu_that_can_choose_nothing_closes_and_stays_closed() {
    on_ui_thread(|| {
        let (ui, chosen) = unit();
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert!(exists(&ui, LOW));
        ui.set_on(false);
        pump(0);
        assert!(!exists(&ui, LOW));
        refuses_every_input(&ui);

        ui.set_on(true);
        pump(600);
        click(&button(&ui));
        assert!(exists(&ui, LOW));
        ui.set_presets(ModelRc::new(VecModel::from(Vec::<SliderPreset>::new())));
        pump(0);
        assert!(!exists(&ui, LOW));
        refuses_every_input(&ui);
        assert_eq!(chosen.take(), [] as [f32; 0]);
    });
}

/// Fails when the greyed button does not say why.
#[test]
fn the_typical_button_reads_its_hint_or_the_reason() {
    on_ui_thread(|| {
        let (ui, _chosen) = unit();
        ui.set_hint("Common angles.".into());
        ui.set_reason("Locked while the guide runs.".into());
        let said = || {
            pump(0);
            button(&ui)
                .accessible_description()
                .unwrap_or_default()
                .to_string()
        };
        assert_eq!(said(), "Common angles.");
        ui.set_on(false);
        assert_eq!(said(), "Locked while the guide runs.");
        ui.set_reason("".into());
        assert_eq!(said(), "Common angles.");
    });
}

/// Fails when an entry does not grow with its reason, or the reason does not wrap.
#[test]
fn a_long_reason_makes_its_entry_higher() {
    on_ui_thread(|| {
        let (ui, _chosen) = unit();
        click(&button(&ui));
        let low = entry(&ui, LOW);
        let steep = entry(&ui, &steep());
        assert_eq!(low.size().height, 44.0);
        assert!(steep.size().height > 44.0);
        assert!(steep.absolute_position().y >= low.absolute_position().y + low.size().height);
    });
    let menu = "../../crates/pleochroma-ui-kit/ui/components/kit/menu.slint";
    assert!(wraps_at_words(menu, "detail_text"));
}
