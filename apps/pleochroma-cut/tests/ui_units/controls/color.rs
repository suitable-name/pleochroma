//! The body color editor while the library stores a variant, how its buttons name their place,
//! the color its picker opens on, the dialog's Color area that opens it and its Color Pattern
//! section.

use crate::support::answer_hex;
use pleochroma_cut_ui_units::{
    AccessibleLiveness, AccessibleRole, BodyColorEditorModel, Calls, ColorEditorHost,
    ColorPatternSectionUnit, ColorPickerUnit, ColorSectionUnit, ColorVariantRow,
    ColorVariantsModel, ColorVariantsSectionUnit, ElementHandle, LchEditorUnit, PhysicscolorModel,
    Zoning, click, element_holds_keyboard, exists, find, holds_focus, keyboard_is_held, keys,
    on_ui_thread, pump, type_text,
};
use pleochroma_editor::material_editor::KeptFrom;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::Cell, rc::Rc};

/// A row of the Color Variants section as the app lists it; a row with a token is a saved one.
fn variant_row(key: &str, label: &str, token: &str) -> ColorVariantRow {
    ColorVariantRow {
        key: key.into(),
        edit_token: token.into(),
        label: label.into(),
        ..ColorVariantRow::default()
    }
}

#[test]
fn the_prompts_wait_for_the_stored_answer() {
    use AccessibleRole::Button;
    on_ui_thread(|| {
        let ui = ColorVariantsSectionUnit::new().expect("the unit is built");
        let model = ui.global::<ColorVariantsModel>();
        model.set_rows(ModelRc::new(VecModel::from(vec![
            variant_row("sapphire.default", "Material Default", ""),
            variant_row("user.1", "Mine", "t"),
        ])));
        // Each request starts a write; the test plays the library's answer.
        let renamed = Calls::<(SharedString, SharedString, SharedString)>::default();
        let (sink, weak) = (renamed.sink(), ui.as_weak());
        model.on_rename_requested(move |key, token, name| {
            sink((key, token, name));
            if let Some(ui) = weak.upgrade() {
                ui.global::<ColorVariantsModel>().set_saving(true);
            }
        });
        let deleted = Calls::<(SharedString, SharedString)>::default();
        let (sink, weak) = (deleted.sink(), ui.as_weak());
        model.on_delete_requested(move |key, token| {
            sink((key, token));
            if let Some(ui) = weak.upgrade() {
                ui.global::<ColorVariantsModel>().set_saving(true);
            }
        });
        let duplicated = Calls::<SharedString>::default();
        model.on_duplicate_requested(duplicated.sink());
        pump(0);

        click(&find(&ui, Button, "Rename"));
        pump(0);
        type_text(&ui, "Mine 2");
        click(&find(&ui, Button, "Save"));
        assert_eq!(
            renamed.take(),
            [("user.1".into(), "t".into(), "Mine 2".into())]
        );
        assert!(exists(&ui, "New Variant Name"));
        model.set_edits_done(1);
        model.set_saving(false);
        pump(0);
        assert!(!exists(&ui, "New Variant Name"));

        pump(600);
        click(&find(&ui, Button, "Rename"));
        pump(0);
        type_text(&ui, "Mine 2");
        click(&find(&ui, Button, "Save"));
        pump(0);
        assert_eq!(renamed.take().len(), 1);
        model.set_saving(false);
        pump(0);
        assert_eq!(
            find(&ui, AccessibleRole::TextInput, "New Variant Name").accessible_value(),
            Some("Mine 2".into())
        );
        click(&find(&ui, Button, "Cancel"));

        pump(600);
        click(&find(&ui, Button, "Delete"));
        pump(0);
        click(&find(&ui, Button, "Delete"));
        assert_eq!(deleted.take(), [("user.1".into(), "t".into())]);
        assert!(exists(&ui, "Delete this variant for good?"));
        model.set_edits_done(2);
        model.set_saving(false);
        pump(0);
        assert!(!exists(&ui, "Delete this variant for good?"));

        model.set_saving(true);
        pump(0);
        for label in ["Rename", "Duplicate", "Delete"] {
            assert_eq!(
                find(&ui, Button, label).accessible_enabled(),
                Some(false),
                "{label}"
            );
        }
        model.set_saving(false);
        pump(600);
        click(&find(&ui, Button, "Duplicate"));
        assert_eq!(duplicated.take(), ["sapphire.default"]);
    });
}

#[test]
fn a_failure_in_the_note_is_read_out_at_once() {
    on_ui_thread(|| {
        let ui = ColorVariantsSectionUnit::new().expect("the unit is built");
        let model = ui.global::<ColorVariantsModel>();
        model.set_note("".into());
        pump(0);
        assert!(!exists(&ui, "X"));
        model.set_note("X".into());
        for (urgent, live) in [
            (false, AccessibleLiveness::Polite),
            (true, AccessibleLiveness::Assertive),
        ] {
            model.set_note_urgent(urgent);
            pump(0);
            let note = find(&ui, AccessibleRole::Text, "X");
            assert_eq!(note.accessible_live_region(), Some(live));
        }
    });
}

/// Whether the element called `label` in the role `role` is enabled.
fn enabled(ui: &LchEditorUnit, role: AccessibleRole, label: &str) -> Option<bool> {
    find(ui, role, label).accessible_enabled()
}

/// Whether each button called "Cancel" is enabled.
fn cancel_buttons(ui: &LchEditorUnit) -> Vec<Option<bool>> {
    ElementHandle::find_by_accessible_label(ui, "Cancel")
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .map(|element| element.accessible_enabled())
        .collect()
}

#[test]
fn save_as_variant_asks_for_a_name_and_waits_for_the_answer() {
    on_ui_thread(|| {
        let ui = LchEditorUnit::new().expect("the unit is built");
        let model = ui.global::<BodyColorEditorModel>();
        model.set_can_save_variant(true);
        model.set_has_solution(true);
        let asked = Calls::<()>::default();
        let sink = asked.sink();
        model.on_suggest_variant_name(move || sink(()));
        pump(0);

        click(&find(&ui, AccessibleRole::Button, "Save as Variant..."));
        pump(0);
        assert_eq!(asked.take().len(), 1);
        assert!(!exists(&ui, "Variant Name"));

        model.set_variant_name("Blue".into());
        model.set_naming(true);
        pump(0);
        type_text(&ui, "Rose");
        assert!(exists(&ui, "Variant Name"));
        assert!(keyboard_is_held(&ui));
        assert_eq!(model.get_variant_name().as_str(), "Rose");
    });
}

#[test]
fn the_color_editor_is_locked_but_open_while_the_library_saves() {
    use AccessibleRole::{Button, Slider};
    on_ui_thread(|| {
        let ui = LchEditorUnit::new().expect("the unit is built");
        let model = ui.global::<BodyColorEditorModel>();
        model.set_can_save_variant(true);
        model.set_has_solution(true);
        model.set_naming(true);
        model.set_variant_name("Blue".into());
        let saves = Calls::<SharedString>::default();
        model.on_save_variant_requested(saves.sink());
        let applied = Calls::<()>::default();
        let sink = applied.sink();
        ui.on_applied(move || sink(()));
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        ui.on_cancelled(move || sink(()));
        pump(0);

        click(&find(&ui, Button, "Save"));
        assert_eq!(saves.take(), ["Blue"]);
        assert_eq!(applied.take().len(), 0);
        assert!(exists(&ui, "Variant Name"));

        model.set_saving_variant(true);
        pump(0);
        for label in [
            "Saving...",
            "Save as Variant...",
            "Use Picker...",
            "Apply Color",
        ] {
            assert_eq!(enabled(&ui, Button, label), Some(false), "{label}");
        }
        for label in ["Tone", "Saturation", "Hue"] {
            assert_eq!(enabled(&ui, Slider, label), Some(false), "{label}");
        }
        click(&find(&ui, Button, "Saving..."));
        type_text(&ui, "x");
        keys(&ui, "Return");
        assert_eq!(saves.take().len(), 0);
        assert_eq!(model.get_variant_name().as_str(), "Blue");
        assert!(keyboard_is_held(&ui));
        assert_eq!(cancel_buttons(&ui), [Some(true), Some(true)]);
        assert_eq!(cancelled.take().len(), 0);

        model.set_saving_variant(false);
        model.set_naming(false);
        pump(0);
        assert!(!exists(&ui, "Variant Name"));
        assert_eq!(enabled(&ui, Button, "Apply Color"), Some(true));

        model.set_naming(true);
        model.set_variant_name("".into());
        pump(0);
        assert_eq!(enabled(&ui, Button, "Save"), Some(false));
        keys(&ui, "Return");
        assert_eq!(saves.take().len(), 0);

        click(&find(&ui, Button, "Use Picker..."));
        pump(0);
        assert!(exists(&ui, "Color as Hex Digits"));
        model.set_saving_variant(true);
        pump(0);
        assert!(!exists(&ui, "Color as Hex Digits"));

        model.set_can_save_variant(false);
        pump(0);
        assert_eq!(enabled(&ui, Button, "Apply Color"), Some(true));
    });
}

#[test]
fn apply_color_closes_only_when_the_editor_was_closed() {
    on_ui_thread(|| {
        let ui = LchEditorUnit::new().expect("the unit is built");
        let model = ui.global::<BodyColorEditorModel>();
        model.set_open_host(ColorEditorHost::StoneTab);
        model.set_has_solution(true);
        let carried_out = Rc::new(Cell::new(false));
        let requests = Calls::<ColorEditorHost>::default();
        let (sink, closes_now, weak) = (requests.sink(), Rc::clone(&carried_out), ui.as_weak());
        model.on_apply_requested(move |host| {
            sink(host);
            if closes_now.get()
                && let Some(ui) = weak.upgrade()
            {
                ui.global::<BodyColorEditorModel>()
                    .set_open_host(ColorEditorHost::None);
            }
        });
        let closes = Calls::<ColorEditorHost>::default();
        model.on_close_requested(closes.sink());
        let applied = Calls::<()>::default();
        let sink = applied.sink();
        ui.on_applied(move || sink(()));
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        ui.on_cancelled(move || sink(()));
        pump(0);

        click(&find(&ui, AccessibleRole::Button, "Apply Color"));
        assert_eq!(requests.take(), [ColorEditorHost::StoneTab]);
        assert_eq!(applied.take().len(), 0, "a refusal keeps the editor");

        carried_out.set(true);
        click(&find(&ui, AccessibleRole::Button, "Apply Color"));
        assert_eq!(applied.take().len(), 1);

        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(closes.take(), [ColorEditorHost::StoneTab]);
        assert_eq!(cancelled.take().len(), 1);

        ui.set_host(ColorEditorHost::MaterialDialog);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(closes.take(), [ColorEditorHost::MaterialDialog]);
    });
}

#[test]
fn keep_is_offered_only_for_a_color_of_its_own() {
    use AccessibleRole::RadioButton;
    on_ui_thread(|| {
        let ui = ColorSectionUnit::new().expect("the unit is built");
        let model = ui.global::<PhysicscolorModel>();
        model.set_show_fantasy_section(true);
        let chosen = Calls::<i32>::default();
        let sink = chosen.sink();
        model.on_color_preset_chosen(move |idx| {
            sink(idx);
            idx
        });
        pump(0);

        assert!(!exists(&ui, "Keep body color"));
        for name in [
            "Clear", "Blue", "Red", "Green", "Violet", "Yellow", "Pink", "Teal", "Amber",
        ] {
            assert!(exists(&ui, &format!("{name} body color")), "{name}");
        }

        model.set_keep_offered(true);
        model.set_keep_hint(KeptFrom::Picked.hint().into());
        pump(0);
        let keep = find(&ui, RadioButton, "Keep body color");
        assert_eq!(
            keep.accessible_description().as_deref(),
            Some("Use the color you picked in the color editor.")
        );
        click(&keep);
        assert_eq!(chosen.take(), [9]);
        assert_eq!(
            find(&ui, RadioButton, "Keep body color").accessible_checked(),
            Some(true)
        );

        model.set_keep_offered(false);
        pump(0);
        assert!(!exists(&ui, "Keep body color"));
    });
}

#[test]
fn the_picker_opens_on_the_edited_color() {
    use AccessibleRole::{Button, TextInput};
    on_ui_thread(|| {
        let ui = LchEditorUnit::new().expect("the unit is built");
        answer_hex(&ui.global::<PhysicscolorModel>());
        let model = ui.global::<BodyColorEditorModel>();
        model.set_edited_color(slint::Color::from_rgb_u8(0x3a, 0x6b, 0x9c));
        let picked = Calls::<slint::Color>::default();
        model.on_picker_picked(picked.sink());
        pump(0);
        let open = || {
            pump(600);
            click(&find(&ui, Button, "Use Picker..."));
            pump(0);
        };
        let hex = || find(&ui, TextInput, "Color as Hex Digits").accessible_value();

        open();
        assert_eq!(hex().as_deref(), Some("#3a6b9c"));
        click(&find(&ui, Button, "Use"));
        pump(0);
        let used = picked.take();
        assert_eq!(used.len(), 1);
        for (got, wanted) in [used[0].red(), used[0].green(), used[0].blue()]
            .into_iter()
            .zip([0x3a_u8, 0x6b, 0x9c])
        {
            assert!(got.abs_diff(wanted) <= 1, "{got} {wanted}");
        }
        assert!(!exists(&ui, "Color as Hex Digits"));

        model.set_edited_color(slint::Color::from_rgb_u8(0x20, 0x80, 0x40));
        pump(0);
        open();
        assert_eq!(hex().as_deref(), Some("#208040"));
        // The picker loads its color once.
        model.set_edited_color(slint::Color::from_rgb_u8(0xff, 0xff, 0xff));
        pump(0);
        assert_eq!(hex().as_deref(), Some("#208040"));
    });
}

/// The picker on its own, opened on hue 200, half saturated and half bright.
fn picker() -> ColorPickerUnit {
    let ui = ColorPickerUnit::new().expect("the unit is built");
    answer_hex(&ui.global::<PhysicscolorModel>());
    ui.set_initial(slint::Color::from_hsva(200.0, 0.5, 0.5, 1.0));
    ui.set_mounted(true);
    pump(0);
    ui
}

/// The values the two sliders of the square read: saturation, then brightness.
fn square_values(ui: &ColorPickerUnit) -> [String; 2] {
    ["Picker Saturation", "Picker Brightness"].map(|label| {
        find(ui, AccessibleRole::Slider, label)
            .accessible_value()
            .map_or_default(String::from)
    })
}

#[test]
fn the_picker_square_can_be_moved_without_a_pointer() {
    use AccessibleRole::{Slider, TextInput};
    on_ui_thread(|| {
        let ui = picker();
        let _square = find(&ui, AccessibleRole::Groupbox, "Saturation and Brightness");
        for label in ["Picker Saturation", "Picker Brightness"] {
            let slider = find(&ui, Slider, label);
            assert_eq!(slider.accessible_value_minimum(), Some(0.0), "{label}");
            assert_eq!(slider.accessible_value_maximum(), Some(100.0), "{label}");
            assert_eq!(slider.accessible_value_step(), Some(5.0), "{label}");
        }
        assert_eq!(square_values(&ui), ["50", "50"]);

        let start = ui.get_initial().to_hsva();
        find(&ui, Slider, "Picker Brightness").invoke_accessible_increment_action();
        find(&ui, Slider, "Picker Saturation").invoke_accessible_decrement_action();
        pump(0);
        assert_eq!(square_values(&ui), ["45", "55"]);
        let hex = || find(&ui, TextInput, "Color as Hex Digits").accessible_value();
        let moved = slint::Color::from_hsva(
            start.hue,
            start.saturation - 0.05,
            start.value + 0.05,
            1.0,
        );
        let model = ui.global::<PhysicscolorModel>();
        assert_eq!(hex(), Some(model.invoke_format_hex(moved)));

        for (up, end) in [(true, "100"), (false, "0")] {
            for label in ["Picker Saturation", "Picker Brightness"] {
                for _ in 0..20 {
                    let slider = find(&ui, Slider, label);
                    if up {
                        slider.invoke_accessible_increment_action();
                    } else {
                        slider.invoke_accessible_decrement_action();
                    }
                }
            }
            pump(0);
            assert_eq!(square_values(&ui), [end, end]);
        }

        let applied = Calls::<slint::Color>::default();
        ui.on_applied(applied.sink());
        let wanted = hex();
        click(&find(&ui, AccessibleRole::Button, "Use"));
        let got: Vec<SharedString> = applied
            .take()
            .into_iter()
            .map(|color| model.invoke_format_hex(color))
            .collect();
        assert_eq!(got, Vec::from_iter(wanted));
    });
}

#[test]
fn the_square_keeps_its_keys_and_its_pointer() {
    on_ui_thread(|| {
        let ui = picker();
        let square = || find(&ui, AccessibleRole::Groupbox, "Saturation and Brightness");
        let mut presses = 0;
        while !element_holds_keyboard(&ui, &square()) {
            presses += 1;
            assert!(presses < 20, "Tab never reached the square");
            keys(&ui, "Tab");
        }
        for (key, expected) in [
            ("Right", ["55", "50"]),
            ("Up", ["55", "55"]),
            ("Left", ["50", "55"]),
            ("Down", ["50", "50"]),
            ("A", ["50", "50"]),
        ] {
            keys(&ui, key);
            pump(0);
            assert_eq!(square_values(&ui), expected, "{key}");
        }

        click(&find(&ui, AccessibleRole::Slider, "Picker Saturation"));
        pump(0);
        assert_eq!(square_values(&ui), ["50", "50"]);
        assert!(element_holds_keyboard(&ui, &square()));

        keys(&ui, "Tab");
        pump(0);
        let strip = find(&ui, AccessibleRole::Slider, "Hue");
        assert!(element_holds_keyboard(&ui, &strip));
    });
}

#[test]
fn the_material_color_section_returns_to_pick() {
    use AccessibleRole::Button;
    on_ui_thread(|| {
        let ui = ColorSectionUnit::new().expect("the unit is built");
        ui.global::<PhysicscolorModel>()
            .set_show_fantasy_section(true);
        let model = ui.global::<BodyColorEditorModel>();
        model.set_has_solution(true);
        let show = |host: ColorEditorHost| {
            let weak = ui.as_weak();
            move |_: ColorEditorHost| {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<BodyColorEditorModel>().set_open_host(host);
                }
            }
        };
        model.on_open_requested(show(ColorEditorHost::MaterialDialog));
        model.on_close_requested(show(ColorEditorHost::None));
        model.on_apply_requested(show(ColorEditorHost::None));
        pump(0);

        for button in ["Cancel", "Apply Color"] {
            pump(600);
            click(&find(&ui, Button, "Pick..."));
            pump(0);
            click(&find(&ui, Button, button));
            pump(0);
            assert!(
                holds_focus(&ui, "MaterialColorSection::pick-button"),
                "{button}"
            );
        }
    });
}

#[test]
fn the_pattern_section_draws_its_buttons_and_note() {
    use AccessibleRole::Button;
    const OPEN: &str = "The Color Pattern window is open. Close it to go on with this material.";
    const NOTE: &str = "Patterns show in the Path-Traced and Ray-Traced views.";
    on_ui_thread(|| {
        let ui = ColorPatternSectionUnit::new().expect("the unit is built");
        let zoning = ui.global::<Zoning>();
        zoning.set_pattern_can_add(false);
        zoning.set_pattern_can_edit(true);
        zoning.set_pattern_can_remove(true);
        zoning.set_pattern_state(1);
        let edited = Calls::<()>::default();
        let sink = edited.sink();
        zoning.on_edit_pattern(move || sink(()));
        let removed = Calls::<()>::default();
        let sink = removed.sink();
        zoning.on_remove_pattern(move || sink(()));
        pump(0);

        click(&find(&ui, Button, "Edit Pattern..."));
        click(&find(&ui, Button, "Remove Pattern"));
        assert_eq!(edited.take().len(), 1);
        assert_eq!(removed.take().len(), 1);
        assert!(!exists(&ui, OPEN));
        assert!(exists(&ui, NOTE));
        assert!(!exists(&ui, "Apply Color"));

        zoning.set_pattern_editor_open(true);
        pump(0);
        for label in ["Edit Pattern...", "Remove Pattern"] {
            assert_eq!(
                find(&ui, Button, label).accessible_enabled(),
                Some(false),
                "{label}"
            );
        }
        assert!(exists(&ui, OPEN));
        assert!(exists(&ui, NOTE));

        zoning.set_pattern_state(3);
        pump(0);
        assert!(!exists(&ui, NOTE));
        assert!(!exists(&ui, "Apply Color"));
    });
}

#[test]
fn the_color_section_reports_a_new_optical_character() {
    on_ui_thread(|| {
        let ui = ColorSectionUnit::new().expect("the unit is built");
        ui.global::<PhysicscolorModel>().set_show_fantasy_section(true);
        let model = ui.global::<BodyColorEditorModel>();
        let characters = Calls::<i32>::default();
        model.on_dialog_character_changed(characters.sink());
        let opened = Calls::<ColorEditorHost>::default();
        model.on_open_requested(opened.sink());
        let closed = Calls::<ColorEditorHost>::default();
        model.on_close_requested(closed.sink());
        pump(0);

        ui.set_optical_character_idx(3);
        pump(0);
        assert_eq!(characters.take(), [3]);
        ui.set_optical_character_idx(3);
        pump(0);
        assert_eq!(characters.take().len(), 0);
        ui.set_optical_character_idx(0);
        pump(0);
        assert_eq!(characters.take(), [0]);

        click(&find(&ui, AccessibleRole::Button, "Pick..."));
        assert_eq!(opened.take(), [ColorEditorHost::MaterialDialog]);
        model.set_open_host(ColorEditorHost::MaterialDialog);
        pump(600);
        assert!(exists(&ui, "Apply Color"));
        click(&find(&ui, AccessibleRole::Button, "Pick..."));
        assert_eq!(closed.take(), [ColorEditorHost::MaterialDialog]);
    });
}
