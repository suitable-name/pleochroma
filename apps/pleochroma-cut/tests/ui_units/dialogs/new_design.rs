//! The New Design dialog: its material box shows "nothing chosen" and keeps it through a new
//! list, each typed field shows the sentence of its reader, and Create follows. Enter and
//! Escape work from the dialog and from every field.

use std::{cell::Cell, collections::BTreeSet, rc::Rc};

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, KeyboardHolder, KeyboardModel, NewDesignDialogUnit,
    NewDesignField, NewDesignUnderQuestionUnit, TemplateGalleryModel, click, click_at, exists,
    find, focus_path, keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use pleochroma_editor::loading::{NewDesignField as Field, new_design_field_problem};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

use crate::holder::answer_holder;

/// The note Rust writes for a removed material.
const REMOVED: &str = "'MyGarnet' was removed from your materials. Pick another material.";

/// A Slint string list.
fn list(items: &[&str]) -> ModelRc<SharedString> {
    ModelRc::from(Rc::new(VecModel::from(
        items
            .iter()
            .map(|&item| SharedString::from(item))
            .collect::<Vec<_>>(),
    )))
}

#[test]
fn create_and_the_field_agree_about_the_girdle_width() {
    on_ui_thread(|| {
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_new_template_index(6);
        let gallery = ui.global::<TemplateGalleryModel>();
        gallery.set_gear_options(list(&["96"]));
        gallery.set_material_options(list(&["Diamond"]));
        gallery.set_material_index(0);
        gallery.on_width_problem(|text| {
            if text == "300" {
                "Too wide.".into()
            } else {
                SharedString::new()
            }
        });
        let created = Rc::new(Cell::new(0));
        let counter = Rc::clone(&created);
        gallery.on_create(move |_, _, _, _| counter.set(counter.get() + 1));
        gallery.set_width_text("13/2".into());
        editor.set_new_dialog_open(true);
        pump(0);

        let create = || find(&ui, AccessibleRole::Button, "Create");
        assert_eq!(create().accessible_enabled(), Some(true));
        assert!(!exists(&ui, "Too wide."));

        gallery.set_width_text("300".into());
        pump(100);
        assert!(exists(&ui, "Too wide."));
        assert_eq!(create().accessible_enabled(), Some(false));
        assert_eq!(
            create().accessible_description().as_deref(),
            Some("Fix the fields marked in red to create the design.")
        );
        click(&create());
        keys(&ui, "Return");
        assert_eq!(created.get(), 0);
    });
}

#[test]
fn the_new_design_form_offers_the_gears_of_the_model() {
    on_ui_thread(|| {
        const FIELD: &str = "Teeth on the Custom Gear";
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_gear_options(list(&["96", "128", "Custom"]));
        editor.set_new_template_index(0);
        editor.set_new_gear_index(1);
        editor.on_new_design_problem(|field, _| {
            if field == NewDesignField::GearTeeth {
                "Bad.".into()
            } else {
                SharedString::new()
            }
        });
        editor.set_new_dialog_open(true);
        pump(0);

        let create = || find(&ui, AccessibleRole::Button, "Create");
        for (index, typed) in [(1, false), (2, true), (0, false)] {
            editor.set_new_gear_index(index);
            pump(100);
            assert_eq!(exists(&ui, FIELD), typed, "entry {index}");
            assert_eq!(create().accessible_enabled(), Some(!typed), "entry {index}");
        }
    });
}

/// Answers the dialog's check with the shared reader, as the app does.
fn answer_problems(editor: &EditorModel<'_>) {
    editor.on_new_design_problem(|field, text| {
        let field = match field {
            NewDesignField::HalfWidth => Field::HalfWidth,
            NewDesignField::LengthOverWidth => Field::LengthOverWidth,
            NewDesignField::Depth => Field::Depth,
            NewDesignField::GearTeeth => Field::GearTeeth,
            NewDesignField::SymmetryOrder => Field::SymmetryOrder,
        };
        new_design_field_problem(field, &text)
            .unwrap_or_default()
            .into()
    });
}

#[test]
fn the_dialog_marks_what_rust_refuses() {
    const FIX: &str = "Fix the fields marked in red to create the design.";
    on_ui_thread(|| {
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        answer_problems(&editor);
        editor.set_gear_options(list(&[
            "96", "80", "77", "72", "64", "120", "Custom",
        ]));
        editor.set_new_template_index(0);
        editor.set_new_gear_index(6);
        editor.set_new_dialog_open(true);
        pump(0);
        let create = || find(&ui, AccessibleRole::Button, "Create");

        // The five texts, the gear entry, the field that is wrong and its sentence.
        for (texts, gear, wrong) in [
            (["3/2", "1", "1", "96", "8"], 6, None),
            (
                ["0", "1", "1", "96", "8"],
                6,
                Some((
                    "Half-Width of the Rough",
                    "Half-width: enter a number above 0.",
                )),
            ),
            (
                ["3/2", "-1", "1", "96", "8"],
                6,
                Some((
                    "Length over Width of the Rough",
                    "Length/width: enter a number above 0.",
                )),
            ),
            (
                ["3/2", "1", "abc", "96", "8"],
                6,
                Some(("Depth of the Rough", "Depth 'abc' is not a number.")),
            ),
            (
                ["3/2", "1", "1", "5000", "8"],
                6,
                Some((
                    "Teeth on the Custom Gear",
                    "Gear tooth count must be between 1 and 720.",
                )),
            ),
            (["3/2", "1", "1", "5000", "8"], 0, None),
            (
                ["3/2", "1", "1", "96", "8.0"],
                6,
                Some((
                    "Symmetry Order",
                    "Symmetry order '8.0' is not a whole number.",
                )),
            ),
        ] {
            let [half_width, length, depth, teeth, order] = texts;
            editor.set_new_preform_half_width(half_width.into());
            editor.set_new_preform_length_over_width(length.into());
            editor.set_new_preform_depth(depth.into());
            editor.set_new_gear_custom_text(teeth.into());
            editor.set_new_symmetry_order_text(order.into());
            editor.set_new_gear_index(gear);
            pump(100);

            assert_eq!(create().accessible_enabled(), Some(wrong.is_none()), "{texts:?}");
            let Some((field, sentence)) = wrong else {
                assert!(!exists(&ui, "Half-width: enter a number above 0."));
                assert!(!exists(&ui, "Gear tooth count must be between 1 and 720."));
                continue;
            };
            assert!(exists(&ui, sentence), "{sentence}");
            let input = find(&ui, AccessibleRole::TextInput, field);
            assert_eq!(input.accessible_description().as_deref(), Some(sentence));
            assert_eq!(create().accessible_description().as_deref(), Some(FIX));
        }

        let gallery = ui.global::<TemplateGalleryModel>();
        gallery.set_gear_options(list(&["96"]));
        gallery.set_material_options(list(&["Quartz"]));
        gallery.set_material_index(-1);
        gallery.set_material_note(REMOVED.into());
        editor.set_new_template_index(1);
        pump(100);
        assert_eq!(create().accessible_enabled(), Some(false));
        assert_eq!(create().accessible_description().as_deref(), Some(REMOVED));
    });
}

/// What `TemplateGalleryModel.create` got: template, gear, material and width.
type Made = Calls<(i32, i32, i32, String)>;
/// What `EditorModel.new_design_create` got: half-width, custom gear teeth and symmetry order.
type Blank = Calls<(String, String, String)>;

/// The two ways Create answers.
fn record(ui: &NewDesignDialogUnit) -> (Made, Blank) {
    let made = Made::default();
    let sink = made.sink();
    ui.global::<TemplateGalleryModel>()
        .on_create(move |template, gear, material, width| {
            sink((template, gear, material, width.to_string()));
        });
    let blank = Blank::default();
    let sink = blank.sink();
    ui.global::<EditorModel>().on_new_design_create(
        move |_, half, _, _, _, gear_text, symmetry, _, _, _| {
            sink((
                half.to_string(),
                gear_text.to_string(),
                symmetry.to_string(),
            ));
        },
    );
    (made, blank)
}

#[test]
fn enter_in_a_field_of_new_design_creates_the_design() {
    on_ui_thread(|| {
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        answer_holder!(ui);
        let (made, blank) = record(&ui);
        let editor = ui.global::<EditorModel>();
        let gallery = ui.global::<TemplateGalleryModel>();
        let enter = || {
            keys(&ui, "Return");
            pump(50);
        };

        // The template form.
        editor.set_new_template_index(1);
        gallery.set_gear_options(list(&["96"]));
        gallery.set_material_options(list(&["Quartz"]));
        gallery.set_gear_index(0);
        gallery.set_material_index(0);
        gallery.set_width_text("".into());
        editor.set_new_dialog_open(true);
        pump(50);
        enter();
        assert_eq!(made.take(), [(1, 0, 0, String::new())]);

        click(&find(
            &ui,
            AccessibleRole::TextInput,
            "Girdle Width in Millimeters",
        ));
        type_text(&ui, "8");
        enter();
        assert_eq!(made.take(), [(1, 0, 0, "8".to_owned())]);
        assert_eq!(gallery.get_width_text(), "8");

        // The empty form.
        editor.set_gear_options(list(&[
            "96", "80", "77", "72", "64", "120", "Custom",
        ]));
        editor.set_new_template_index(0);
        editor.set_new_gear_index(6);
        pump(50);
        for label in [
            "Half-Width of the Rough",
            "Length over Width of the Rough",
            "Depth of the Rough",
            "Teeth on the Custom Gear",
            "Symmetry Order",
        ] {
            editor.set_new_preform_half_width("1.5".into());
            editor.set_new_preform_length_over_width("1.5".into());
            editor.set_new_preform_depth("1.5".into());
            editor.set_new_gear_custom_text("96".into());
            editor.set_new_symmetry_order_text("8".into());
            pump(600);
            click(&find(&ui, AccessibleRole::TextInput, label));
            enter();
            assert_eq!(
                blank.take(),
                [("1.5".to_owned(), "96".to_owned(), "8".to_owned())],
                "{label}"
            );
        }
        assert_eq!(made.take(), [] as [(i32, i32, i32, String); 0]);
        assert!(editor.get_new_dialog_open(), "only Rust closes the dialog");
    });
}

#[test]
fn enter_does_nothing_while_the_form_is_wrong() {
    on_ui_thread(|| {
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        answer_holder!(ui);
        let (made, blank) = record(&ui);
        let editor = ui.global::<EditorModel>();
        let gallery = ui.global::<TemplateGalleryModel>();
        editor.on_new_design_problem(|_, text| if text == "abc" { "wrong" } else { "" }.into());
        gallery.on_width_problem(|text| if text == "-1" { "wrong" } else { "" }.into());
        gallery.set_material_options(list(&["Quartz"]));
        gallery.set_material_index(0);

        // The template index, the gears, the width, the field and what it holds.
        for (template, gears, width, field, holds) in [
            (0, &["96"][..], "", "Half-Width of the Rough", "abc"),
            (1, &[][..], "", "Girdle Width in Millimeters", ""),
            (1, &["96"][..], "-1", "Girdle Width in Millimeters", "-1"),
        ] {
            editor.set_new_dialog_open(false);
            pump(0);
            editor.set_new_template_index(template);
            if template == 0 {
                editor.set_new_preform_half_width(holds.into());
            }
            gallery.set_gear_options(list(gears));
            gallery.set_width_text(width.into());
            editor.set_new_dialog_open(true);
            pump(50);

            keys(&ui, "Return");
            pump(50);
            click(&find(&ui, AccessibleRole::TextInput, field));
            keys(&ui, "Return");
            pump(50);
            assert_eq!(made.take(), [] as [(i32, i32, i32, String); 0], "{field}");
            assert_eq!(blank.take(), [] as [(String, String, String); 0], "{field}");
            let value = find(&ui, AccessibleRole::TextInput, field).accessible_value();
            assert_eq!(value.as_deref(), Some(holds), "{field}");
            let create = find(&ui, AccessibleRole::Button, "Create");
            assert_eq!(create.accessible_enabled(), Some(false), "{field}");
            assert!(editor.get_new_dialog_open(), "{field}");
        }
    });
}

#[test]
fn escape_and_a_click_beside_the_card_cancel_new_design() {
    on_ui_thread(|| {
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        answer_holder!(ui);
        let shown = Calls::<()>::default();
        let sink = shown.sink();
        ui.global::<TemplateGalleryModel>()
            .on_dialog_shown(move || sink(()));
        let editor = ui.global::<EditorModel>();

        editor.set_new_dialog_open(true);
        pump(50);
        keys(&ui, "Escape");
        pump(50);
        assert!(!editor.get_new_dialog_open(), "Escape");

        editor.set_new_dialog_open(true);
        pump(600);
        click(&find(&ui, AccessibleRole::Text, "New Design"));
        pump(0);
        assert!(editor.get_new_dialog_open(), "the card");
        pump(600);
        click_at(&ui, 5.0, 5.0);
        pump(0);
        assert!(!editor.get_new_dialog_open(), "beside the card");
        assert_eq!(shown.take().len(), 2);
    });
}

#[test]
fn new_design_gets_the_keyboard_back_after_a_question() {
    on_ui_thread(|| {
        let ui = NewDesignUnderQuestionUnit::new().expect("the unit is built");
        answer_holder!(ui);
        let weak = ui.as_weak();
        ui.on_answered(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_asked(false);
            }
        });
        let editor = ui.global::<EditorModel>();
        editor.set_new_dialog_open(true);
        pump(50);
        ui.set_asked(true);
        pump(50);

        keys(&ui, "Escape");
        pump(100);
        pump(100);
        assert!(!ui.get_asked());
        assert!(editor.get_new_dialog_open());
        keys(&ui, "Escape");
        pump(50);
        assert!(!editor.get_new_dialog_open());
    });
}

#[test]
fn tab_reaches_every_field_of_the_empty_form() {
    const FIELDS: [&str; 5] = [
        "Half-Width of the Rough",
        "Length over Width of the Rough",
        "Depth of the Rough",
        "Teeth on the Custom Gear",
        "Symmetry Order",
    ];
    on_ui_thread(|| {
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        answer_holder!(ui);
        // Nothing is scrolled out, so every field is in the element tree.
        pleochroma_cut_ui_units::resize!(ui, 900.0, 1600.0);
        let editor = ui.global::<EditorModel>();
        editor.set_gear_options(list(&[
            "96", "80", "77", "72", "64", "120", "Custom",
        ]));
        editor.set_new_template_index(0);
        editor.set_new_gear_index(6);
        editor.set_new_preform_half_width("1".into());
        editor.set_new_preform_length_over_width("2".into());
        editor.set_new_preform_depth("3".into());
        editor.set_new_gear_custom_text("96".into());
        editor.set_new_symmetry_order_text("8".into());
        editor.set_new_dialog_open(true);
        pump(50);

        let values = || {
            FIELDS.map(|label| find(&ui, AccessibleRole::TextInput, label).accessible_value())
        };
        for chord in ["Tab", "Shift+Tab"] {
            let mut reached = BTreeSet::new();
            for _ in 0..40 {
                keys(&ui, chord);
                let path = focus_path(&ui);
                assert!(
                    path.iter().any(|entry| entry.ends_with("::dialog")),
                    "{chord} left the dialog: {path:?}"
                );
                let before = values();
                keys(&ui, "End");
                type_text(&ui, "7");
                let after = values();
                for ((label, was), now) in FIELDS.iter().zip(&before).zip(&after) {
                    if was != now {
                        reached.insert(*label);
                    }
                }
            }
            assert_eq!(reached, BTreeSet::from(FIELDS), "{chord}");
            assert!(editor.get_new_dialog_open(), "{chord}");
        }
    });
}

#[test]
fn the_material_box_keeps_nothing_chosen() {
    on_ui_thread(|| {
        let ui = NewDesignDialogUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_new_template_index(6);
        let gallery = ui.global::<TemplateGalleryModel>();
        gallery.set_gear_options(list(&["96"]));
        gallery.set_material_options(list(&["Diamond", "MyGarnet", "Quartz"]));
        gallery.set_material_index(1);
        let chosen = Calls::default();
        gallery.on_material_chosen(chosen.sink());
        editor.set_new_dialog_open(true);
        pump(0);

        let material = || find(&ui, AccessibleRole::Combobox, "Material");
        let create = || find(&ui, AccessibleRole::Button, "Create");
        assert_eq!(material().accessible_value().as_deref(), Some("MyGarnet"));
        assert_eq!(create().accessible_enabled(), Some(true));

        gallery.set_material_options(list(&["Diamond", "Quartz"]));
        gallery.set_material_index(-1);
        gallery.set_material_note(REMOVED.into());
        pump(300);
        assert_eq!(gallery.get_material_index(), -1);
        assert_eq!(material().accessible_value().as_deref(), Some(""));
        assert_eq!(create().accessible_enabled(), Some(false));
        assert_eq!(create().accessible_description().as_deref(), Some(REMOVED));

        // A click focuses the box and opens its list; Escape closes the list again.
        click(&material());
        keys(&ui, "Escape");
        for _ in 0..3 {
            if material().accessible_value().as_deref() == Some("Quartz") {
                break;
            }
            keys(&ui, "Down");
        }
        assert_eq!(gallery.get_material_index(), 1);
        assert_eq!(create().accessible_enabled(), Some(true));
        assert_eq!(chosen.take().last(), Some(&1));
    });
}
