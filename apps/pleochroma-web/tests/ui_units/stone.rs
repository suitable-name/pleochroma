//! The body color tiles, the color picker, the Material list and the RI Override field of the
//! Stone tab.

use pleochroma_web_ui_units::{
    AccessibleRole, Calls, ElementHandle, PreferencesModel, StoneModel, WebColorPickerUnit,
    WebColorTilesUnit, WebStoneTabUnit, click, exists, find, keys, on_ui_thread, pump, type_text,
};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::Cell, rc::Rc};

/// A list model of `items`.
fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// Gives the tiles three rows: the material's color, "Blue" and Custom.
fn three_tiles(ui: &WebColorTilesUnit) {
    let stone = ui.global::<StoneModel>();
    let names = ["Material Default", "Blue", "Custom..."];
    stone.set_color_options(model(names.map(SharedString::from).to_vec()));
    let swatch = Color::from_rgb_u8(40, 80, 160);
    stone.set_color_swatches(model(vec![swatch; 3]));
    stone.set_color_across(model(vec![swatch; 3]));
    stone.set_color_split(model(vec![false; 3]));
    let tips = ["The material's own color", "Blue", "A color of your own"];
    stone.set_color_tips(model(tips.map(SharedString::from).to_vec()));
    stone.set_color_index(0);
}

/// Presses the tile labelled `label`.
fn press(ui: &WebColorTilesUnit, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
}

/// Whether the tile labelled `label` is lit.
fn lit(ui: &WebColorTilesUnit, label: &str) -> Option<bool> {
    find(ui, AccessibleRole::Button, label).accessible_checked()
}

/// The note of the Simple interface.
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// What the Stone tab's Material list and RI Override field told Rust; nothing is answered.
#[derive(Default)]
struct Asked {
    picked: Calls<i32>,
    typed: Calls<String>,
    accepted: Calls<()>,
    dismissed: Calls<()>,
}

/// A Stone tab on sapphire in the Advanced interface with the RI Override open.
fn sapphire_tab(asked: &Asked) -> WebStoneTabUnit {
    let ui = WebStoneTabUnit::new().expect("the unit is built");
    let stone = ui.global::<StoneModel>();
    stone.set_material_name("Sapphire".into());
    let names = ["(none)", "Quartz", "Sapphire", "Custom RI..."];
    stone.set_material_options(model(names.map(SharedString::from).to_vec()));
    stone.set_material_index(2);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    stone.set_ri_open(true);
    stone.on_material_picked(asked.picked.sink());
    let sink = asked.typed.sink();
    stone.on_ri_typed(move |text| sink(text.to_string()));
    let sink = asked.accepted.sink();
    stone.on_ri_accepted(move || sink(()));
    let sink = asked.dismissed.sink();
    stone.on_ri_dismissed(move || sink(()));
    pump(0);
    ui
}

/// The Material list.
fn list(ui: &WebStoneTabUnit) -> ElementHandle {
    find(ui, AccessibleRole::Combobox, "Material")
}

/// The RI Override field.
fn field(ui: &WebStoneTabUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, "Refractive Index Override")
}

/// The text the Material list shows.
fn listed(ui: &WebStoneTabUnit) -> String {
    list(ui).accessible_value().unwrap_or_default().to_string()
}

/// Fails when the Material list keeps a refused row or loses the model's, when the index field
/// does not report or take back what is typed, or the note asks for the typed text.
#[test]
fn the_material_list_and_the_index_field_only_ask() {
    on_ui_thread(|| {
        let asked = Asked::default();
        let ui = sapphire_tab(&asked);
        let stone = ui.global::<StoneModel>();

        click(&list(&ui));
        keys(&ui, "Down");
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(asked.picked.take(), [3]);
        assert_eq!(listed(&ui), "Sapphire");

        stone.set_material_index(1);
        pump(0);
        assert_eq!(listed(&ui), "Quartz");

        let names = ["(none)", "Amethyst", "Quartz", "Sapphire", "Custom RI..."];
        stone.set_material_options(model(names.map(SharedString::from).to_vec()));
        stone.set_material_index(2);
        pump(0);
        assert_eq!(listed(&ui), "Quartz");

        click(&field(&ui));
        type_text(&ui, "1.9");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(asked.typed.take(), ["1", "1.", "1.9"]);
        assert_eq!(asked.accepted.take().len(), 1);

        stone.set_ri_problem("No index.".into());
        pump(0);
        assert_eq!(
            field(&ui).accessible_description().as_deref(),
            Some("No index.")
        );
        assert!(exists(&ui, "No index."));
        keys(&ui, "Escape");
        assert_eq!(asked.dismissed.take().len(), 1);
        stone.set_ri_problem("".into());
        stone.set_ri_text("".into());
        pump(0);
        keys(&ui, "Escape");
        assert_eq!(asked.dismissed.take().len(), 0);

        ui.global::<PreferencesModel>().set_simple_mode(true);
        stone.set_ri_text("1.9".into());
        pump(0);
        assert!(!exists(&ui, NOTE));
        stone.set_design_ri_text("1.9000".into());
        pump(0);
        assert!(exists(&ui, NOTE));
    });
}

/// The line under the field while "Custom RI..." waits for its index.
const ASKING: &str = "Type an index above 1 and press Enter. Escape keeps the material.";

/// Fails when the index field of an open question is missing in either interface, does not
/// take the keyboard, or Escape does not end the question and give the list the keyboard.
#[test]
fn the_index_field_asks_answers_and_goes() {
    on_ui_thread(|| {
        let asked = Asked::default();
        let ui = sapphire_tab(&asked);
        let stone = ui.global::<StoneModel>();
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_simple_mode(true);
        stone.set_ri_open(false);
        let sink = asked.dismissed.sink();
        let weak = ui.as_weak();
        stone.on_ri_dismissed(move || {
            sink(());
            let ui = weak.upgrade().expect("the unit lives");
            let stone = ui.global::<StoneModel>();
            stone.set_custom_ri_pending(false);
            stone.set_ri_text("".into());
            stone.set_ri_problem("".into());
            stone.set_material_index(2);
        });
        pump(50);

        stone.set_custom_ri_pending(true);
        stone.set_material_index(3);
        pump(50);
        assert!(exists(&ui, "Refractive Index Override"));
        assert!(exists(&ui, "Custom RI"));
        assert!(exists(&ui, ASKING));
        assert_eq!(listed(&ui), "Custom RI...");
        type_text(&ui, "1");
        assert_eq!(asked.typed.take(), ["1"]);

        keys(&ui, "Escape");
        pump(50);
        assert_eq!(asked.dismissed.take().len(), 1);
        assert!(!exists(&ui, "Refractive Index Override"));
        assert_eq!(listed(&ui), "Sapphire");
        keys(&ui, "Down");
        pump(0);
        assert_eq!(asked.picked.take().len(), 1, "the list holds the keyboard");

        stone.set_custom_ri_set(true);
        stone.set_design_ri_text("1.6600".into());
        pump(50);
        assert!(exists(&ui, "Refractive Index Override"));
        assert!(!exists(&ui, NOTE));
        type_text(&ui, "1");
        assert_eq!(asked.typed.take(), [] as [String; 0]);

        stone.set_custom_ri_set(false);
        stone.set_design_ri_text("".into());
        preferences.set_simple_mode(false);
        stone.set_ri_open(true);
        pump(50);
        assert!(exists(&ui, "RI Override"));
        type_text(&ui, "1");
        assert_eq!(asked.typed.take(), [] as [String; 0]);
        stone.set_custom_ri_pending(true);
        pump(50);
        type_text(&ui, "1.6");
        assert_eq!(asked.typed.take(), ["1", "1.", "1.6"]);
        keys(&ui, "Escape");
        assert_eq!(asked.dismissed.take().len(), 1);
    });
}

/// One value of the color picker's square: its slider, how it is set and how both are read.
struct Axis {
    label: &'static str,
    set: fn(&WebColorPickerUnit, f32),
    own: fn(&WebColorPickerUnit) -> f32,
    other: fn(&WebColorPickerUnit) -> f32,
}

fn near(value: f32, wanted: f32) -> bool {
    (value - wanted).abs() < 1e-5
}

/// Fails when the square of the picker has no slider for a value, or an action moves the wrong
/// value or leaves the range.
#[test]
fn the_picker_square_is_two_sliders() {
    const AXES: [Axis; 2] = [
        Axis {
            label: "Picker Saturation",
            set: WebColorPickerUnit::set_sat,
            own: WebColorPickerUnit::get_sat,
            other: WebColorPickerUnit::get_val,
        },
        Axis {
            label: "Picker Brightness",
            set: WebColorPickerUnit::set_val,
            own: WebColorPickerUnit::get_val,
            other: WebColorPickerUnit::get_sat,
        },
    ];
    on_ui_thread(|| {
        let ui = WebColorPickerUnit::new().expect("the unit is built");
        for axis in AXES {
            ui.set_sat(0.5);
            ui.set_val(0.5);
            pump(50);
            let slider = find(&ui, AccessibleRole::Slider, axis.label);
            assert_eq!(slider.accessible_value().as_deref(), Some("50"));
            assert_eq!(slider.accessible_value_minimum(), Some(0.0));
            assert_eq!(slider.accessible_value_maximum(), Some(100.0));
            assert_eq!(slider.accessible_value_step(), Some(5.0));

            slider.invoke_accessible_increment_action();
            assert!(near((axis.own)(&ui), 0.55), "{}", axis.label);
            assert!(near((axis.other)(&ui), 0.5), "{}", axis.label);
            slider.invoke_accessible_decrement_action();
            slider.invoke_accessible_decrement_action();
            assert!(near((axis.own)(&ui), 0.45), "{}", axis.label);

            (axis.set)(&ui, 0.98);
            slider.invoke_accessible_increment_action();
            assert_eq!((axis.own)(&ui).to_bits(), 1.0_f32.to_bits());
            (axis.set)(&ui, 0.02);
            slider.invoke_accessible_decrement_action();
            assert_eq!((axis.own)(&ui).to_bits(), 0.0_f32.to_bits());
        }
        assert!(!exists(&ui, "Saturation and brightness"));
        assert!(
            ElementHandle::find_by_accessible_label(&ui, "Saturation and Brightness")
                .all(|element| element.accessible_role() != Some(AccessibleRole::Slider))
        );
    });
}

/// Fails when the color editor closes after a press that was not carried out.
#[test]
fn apply_color_closes_the_editor_only_when_it_was_carried_out() {
    on_ui_thread(|| {
        let asked = Asked::default();
        let ui = sapphire_tab(&asked);
        let stone = ui.global::<StoneModel>();
        let names = ["Material Default", "Custom..."];
        stone.set_color_options(model(names.map(SharedString::from).to_vec()));
        stone.set_color_swatches(model(vec![Color::from_rgb_u8(40, 80, 160); 2]));
        stone.set_color_across(model(vec![Color::from_rgb_u8(40, 80, 160); 2]));
        stone.set_color_split(model(vec![false; 2]));
        stone.set_color_tips(model(names.map(SharedString::from).to_vec()));
        stone.set_color_picker_open(true);
        stone.set_lch_has_solution(true);
        stone.set_lch_tone(30.0);
        let carried_out = Rc::new(Cell::new(false));
        let calls = Calls::<()>::default();
        let (sink, answer) = (calls.sink(), Rc::clone(&carried_out));
        stone.on_lch_apply(move || {
            sink(());
            answer.get()
        });
        pump(50);

        click(&find(&ui, AccessibleRole::Button, "Apply Color"));
        pump(50);
        assert_eq!(calls.take().len(), 1);
        assert!(stone.get_color_picker_open());
        assert!(exists(&ui, "Apply Color"));
        assert_eq!(stone.get_lch_tone().to_bits(), 30.0_f32.to_bits());

        carried_out.set(true);
        click(&find(&ui, AccessibleRole::Button, "Apply Color"));
        pump(50);
        assert_eq!(calls.take().len(), 1);
        assert!(!stone.get_color_picker_open());
        assert!(!exists(&ui, "Apply Color"));
    });
}

#[test]
fn the_custom_tile_is_lit_by_the_open_editor_only() {
    on_ui_thread(|| {
        let ui = WebColorTilesUnit::new().expect("the unit is built");
        three_tiles(&ui);
        let stone = ui.global::<StoneModel>();
        let opened = Calls::<()>::default();
        let picked = Calls::<i32>::default();
        let sink = opened.sink();
        stone.on_lch_open(move || sink(()));
        stone.on_color_picked(picked.sink());
        pump(0);

        press(&ui, "Custom...");
        assert_eq!(lit(&ui, "Custom..."), Some(true));
        assert_eq!(lit(&ui, "Material Default"), Some(false));
        assert!(stone.get_color_picker_open());
        assert_eq!(opened.take().len(), 1);
        assert_eq!(picked.take(), [] as [i32; 0]);

        // All that Cancel does.
        stone.set_color_picker_open(false);
        pump(0);
        assert_eq!(lit(&ui, "Material Default"), Some(true));
        assert_eq!(lit(&ui, "Custom..."), Some(false));
        assert_eq!(stone.get_color_index(), 0);

        press(&ui, "Blue");
        assert_eq!(picked.take(), [1]);
        assert_eq!(stone.get_color_index(), 0);
        assert_eq!(lit(&ui, "Material Default"), Some(true));

        // Rust answers.
        stone.set_color_index(1);
        pump(0);
        assert_eq!(lit(&ui, "Blue"), Some(true));
    });
}
