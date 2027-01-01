//! Tests of the shape controls of the selected card: the shape choices, the grip, the note about
//! hidden values and the name of the Simple slider.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ColorPatternModel, ElementHandle, PatternLayersUnit, click,
    element_holds_keyboard, exists, find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::layers;

const SHAPES: [&str; 5] = ["Half Space", "Slab", "Cylinder", "Prism", "Sector"];
const BASE_HAS_NO_SHAPE: &str = ". The base layer has no shape: it fills the rest.";
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// [`layers`] in the Advanced interface with the five shapes, the chosen one a cylinder.
fn advanced(shape_enabled: bool) -> (PatternLayersUnit, Calls<String>) {
    let (ui, calls) = layers();
    let model = ui.global::<ColorPatternModel>();
    model.set_shape_options(ModelRc::new(VecModel::from(
        SHAPES.map(SharedString::from).to_vec(),
    )));
    model.set_show_advanced(true);
    model.set_shape_enabled(shape_enabled);
    model.set_shape_index(2);
    let log = calls.sink();
    model.on_shape_changed(move |shape| log(format!("shape_changed {shape}")));
    pump(0);
    (ui, calls)
}

fn choice(ui: &PatternLayersUnit, shape: &str) -> ElementHandle {
    find(ui, AccessibleRole::RadioButton, shape)
}

#[test]
fn the_base_layer_offers_no_shape() {
    on_ui_thread(|| {
        let (ui, calls) = advanced(false);
        for shape in SHAPES {
            let element = choice(&ui, shape);
            assert_eq!(element.accessible_enabled(), Some(false), "{shape}");
            assert_eq!(
                element.accessible_description().map(|text| text.to_string()),
                Some(format!("{shape}{BASE_HAS_NO_SHAPE}"))
            );
            click(&element);
            keys(&ui, "Space");
        }
        assert!(
            !calls.take().iter().any(|call| call.starts_with("shape_changed")),
            "nothing is picked"
        );
        for _ in 0..30 {
            keys(&ui, "Tab");
            for shape in SHAPES {
                assert!(!element_holds_keyboard(&ui, &choice(&ui, shape)), "{shape}");
            }
        }

        let (ui, calls) = advanced(true);
        for shape in SHAPES {
            let element = choice(&ui, shape);
            assert_ne!(element.accessible_enabled(), Some(false), "{shape}");
            assert_eq!(element.accessible_checked(), Some(shape == "Cylinder"), "{shape}");
        }
        assert_eq!(
            choice(&ui, "Slab").accessible_description().as_deref(),
            Some("Slab")
        );
        click(&choice(&ui, "Slab"));
        assert_eq!(calls.take(), ["shape_changed 1"]);
        assert!(element_holds_keyboard(&ui, &choice(&ui, "Slab")));
    });
}

#[test]
fn the_grip_is_no_control_for_a_screen_reader() {
    on_ui_thread(|| {
        let (ui, _calls) = layers();
        for name in ["A", "B", "C", "Base"] {
            assert!(!exists(&ui, &format!("Drag {name}")), "{name}");
        }
        let described = |label: &str| {
            find(&ui, AccessibleRole::RadioButton, label)
                .accessible_description()
                .unwrap_or_default()
        };
        assert!(described("Zone 3: A").contains("Alt+Up and Alt+Down move the layer."));
        assert!(!described("Base: Base").contains("Alt+Up"));
    });
}

#[test]
fn the_card_announces_hidden_shape_values_in_simple() {
    on_ui_thread(|| {
        for (show_advanced, in_use, shown) in [
            (false, false, false),
            (false, true, true),
            (true, true, false),
        ] {
            let (ui, _calls) = layers();
            let model = ui.global::<ColorPatternModel>();
            model.set_show_advanced(show_advanced);
            model.set_advanced_in_use(in_use);
            pump(0);
            assert_eq!(exists(&ui, NOTE), shown, "{show_advanced} {in_use}");
        }
    });
}

#[test]
fn the_simple_slider_shows_the_name_it_is_given() {
    on_ui_thread(|| {
        let (ui, _calls) = layers();
        let model = ui.global::<ColorPatternModel>();
        model.set_size_enabled(true);
        model.set_size_label("Position".into());
        model.set_size_hint("Where the plane cuts the stone. 0 is the center.".into());
        model.set_size_text("-20 % of width".into());
        pump(0);
        let _ = find(&ui, AccessibleRole::Slider, "Position");
        assert!(!exists(&ui, "Size"));
        assert!(exists(&ui, "-20 % of width"));

        model.set_show_advanced(true);
        pump(0);
        assert!(!exists(&ui, "Position"));
    });
}
