//! The prompts of the Color Variants section and of the color editor inside a dialog: where they
//! stand, what Escape closes, and which control has the keyboard afterwards.

use crate::{
    holder::answer_holder,
    keyboard_step::answer_steps,
    support::{answer_hex, pick},
};
use pleochroma_cut_ui_units::{
    AccessibleRole, BodyColorEditorModel, Calls, ColorEditorHost, ColorVariantRow,
    ColorVariantsModel, ColorVariantsUnit, ElementHandle, KeyboardHolder, KeyboardModel,
    LchEditorDialogUnit, PhysicscolorModel, click, element_holds_keyboard, exists, find,
    focus_path, holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::Cell, rc::Rc};

const QUESTION: &str = "Delete this variant for good?";
const NAME_FIELD: &str = "New Variant Name";

/// The row of `key`; a row with a token is a saved one.
fn row(key: &str, label: &str, token: &str) -> ColorVariantRow {
    ColorVariantRow {
        key: key.into(),
        edit_token: token.into(),
        label: label.into(),
        ..ColorVariantRow::default()
    }
}

/// The section with sixteen built-in rows and the saved "My Blue" and "My Red", scrolled to its
/// end. The test plays the library.
struct Section {
    ui: ColorVariantsUnit,
    rows: Rc<VecModel<ColorVariantRow>>,
    renamed: Calls<(SharedString, SharedString, SharedString)>,
    deleted: Calls<(SharedString, SharedString)>,
    dismissed: Calls<()>,
    /// Whether a request starts a write (else its target is stale and nothing happens).
    writes: Rc<Cell<bool>>,
}

impl Section {
    fn new() -> Self {
        let ui = ColorVariantsUnit::new().expect("the unit is built");
        answer_steps(&ui);
        answer_holder!(&ui);
        let mut listed: Vec<_> = (1..=16)
            .map(|n| row(&format!("b{n}"), &format!("Built In {n}"), ""))
            .collect();
        listed.push(row("u1", "My Blue", "t1"));
        listed.push(row("u2", "My Red", "t2"));
        let rows = Rc::new(VecModel::from(listed));
        let model = ui.global::<ColorVariantsModel>();
        model.set_materials(ModelRc::new(VecModel::from(vec![
            SharedString::from("Sapphire"),
            SharedString::from("Ruby"),
        ])));
        model.set_rows(ModelRc::from(Rc::clone(&rows)));

        let writes = Rc::new(Cell::new(true));
        let renamed = Calls::<(SharedString, SharedString, SharedString)>::default();
        let (sink, starts, weak) = (renamed.sink(), Rc::clone(&writes), ui.as_weak());
        model.on_rename_requested(move |key, token, name| {
            sink((key, token, name));
            if starts.get()
                && let Some(ui) = weak.upgrade()
            {
                ui.global::<ColorVariantsModel>().set_saving(true);
            }
        });
        let deleted = Calls::<(SharedString, SharedString)>::default();
        let (sink, starts, weak) = (deleted.sink(), Rc::clone(&writes), ui.as_weak());
        model.on_delete_requested(move |key, token| {
            sink((key, token));
            if starts.get()
                && let Some(ui) = weak.upgrade()
            {
                ui.global::<ColorVariantsModel>().set_saving(true);
            }
        });
        let weak = ui.as_weak();
        model.on_material_selected(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let model = ui.global::<ColorVariantsModel>();
            model.set_rows(ModelRc::new(VecModel::from(vec![row("r1", "Rose", "t")])));
            model.set_prompt_key("".into());
        });
        let dismissed = Calls::<()>::default();
        let sink = dismissed.sink();
        ui.on_dismissed(move || sink(()));
        pump(0);

        let section = Self {
            ui,
            rows,
            renamed,
            deleted,
            dismissed,
            writes,
        };
        section.scroll("Color Variants", -5000.0);
        section
    }

    fn model(&self) -> ColorVariantsModel<'_> {
        self.ui.global::<ColorVariantsModel>()
    }

    /// Turns the wheel over the element called `anchor`.
    fn scroll(&self, anchor: &str, delta: f32) {
        let element = ElementHandle::find_by_accessible_label(&self.ui, anchor)
            .next()
            .unwrap_or_else(|| panic!("nothing is labelled {anchor}"));
        wheel(&element, delta);
        pump(500);
    }

    /// The button called `button` in the row whose name is `row`.
    fn button(&self, row: &str, button: &str) -> ElementHandle {
        let middle =
            |element: &ElementHandle| element.absolute_position().y + element.size().height / 2.0;
        let at = middle(&find(&self.ui, AccessibleRole::Text, row));
        ElementHandle::find_by_accessible_label(&self.ui, button)
            .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
            .min_by(|a, b| (middle(a) - at).abs().total_cmp(&(middle(b) - at).abs()))
            .unwrap_or_else(|| panic!("no button {button} beside {row}"))
    }

    /// Presses `button` of `row`.
    fn press(&self, row: &str, button: &str) {
        pump(600);
        click(&self.button(row, button));
        pump(100);
    }

    fn holds(&self, row: &str, button: &str) -> bool {
        element_holds_keyboard(&self.ui, &self.button(row, button))
    }

    /// The text of the open rename field.
    fn typed(&self) -> Option<SharedString> {
        find(&self.ui, AccessibleRole::TextInput, NAME_FIELD).accessible_value()
    }

    /// The write ends without a change: a refused name.
    fn refuse(&self) {
        self.model().set_saving(false);
        pump(100);
    }

    /// The write is stored.
    fn store(&self) {
        let model = self.model();
        model.set_edits_done(model.get_edits_done() + 1);
        model.set_saving(false);
        pump(100);
    }
}

#[test]
fn the_delete_question_stands_in_its_row_and_in_view() {
    on_ui_thread(|| {
        let section = Section::new();
        let ui = &section.ui;
        section.press("My Red", "Delete");

        assert!(exists(ui, QUESTION));
        let keep = find(ui, AccessibleRole::Button, "Keep");
        assert!(element_holds_keyboard(ui, &keep));
        let top = keep.absolute_position().y;
        assert!((0.0..=400.0).contains(&top), "{top}");
        let name = find(ui, AccessibleRole::Text, "My Red");
        let apart = (keep.absolute_position().y + keep.size().height / 2.0)
            - (name.absolute_position().y + name.size().height / 2.0);
        assert!(apart.abs() < 40.0, "{apart}");

        for label in ["Rename", "Delete"] {
            let button = section.button("My Blue", label);
            assert_eq!(button.accessible_enabled(), Some(false), "{label}");
            assert_eq!(
                button.accessible_description().as_deref(),
                Some("Finish the open rename or delete first."),
                "{label}"
            );
        }
        assert_eq!(section.deleted.take().len(), 0);
        let model = section.model();
        assert_eq!(model.get_prompt_key(), "u2");
        assert_eq!(model.get_prompt_token(), "t2");
        assert!(model.get_prompt_deletes());
    });
}

#[test]
fn the_answers_of_the_delete_question() {
    on_ui_thread(|| {
        let section = Section::new();
        let ui = &section.ui;

        section.press("My Red", "Delete");
        keys(ui, "Return");
        pump(100);
        assert_eq!(section.deleted.take().len(), 0);
        assert!(!exists(ui, QUESTION));
        assert!(exists(ui, "My Red"));

        section.press("My Red", "Delete");
        section.press("My Red", "Delete");
        assert_eq!(section.deleted.take(), [("u2".into(), "t2".into())]);
        assert_eq!(
            section.button("My Red", "Delete").accessible_enabled(),
            Some(false)
        );
        section.rows.remove(17);
        section.model().set_prompt_key("".into());
        section.store();
        assert!(!exists(ui, QUESTION));

        section.writes.set(false);
        section.press("My Blue", "Delete");
        section.press("My Blue", "Delete");
        assert_eq!(section.deleted.take(), [("u1".into(), "t1".into())]);
        assert!(exists(ui, QUESTION));
        assert_eq!(
            section.button("My Blue", "Delete").accessible_enabled(),
            Some(true)
        );

        section.scroll("My Blue", 5000.0);
        pick(ui, "Material of the Color Variants", 1);
        assert!(!exists(ui, QUESTION));
        assert_eq!(section.deleted.take().len(), 0);
    });
}

#[test]
fn a_name_is_asked_once_and_a_refused_one_stays() {
    on_ui_thread(|| {
        let section = Section::new();
        let ui = &section.ui;
        let field_held = || holds_focus(ui, "InlineEdit::field");

        section.press("My Red", "Rename");
        assert_eq!(section.typed().as_deref(), Some("My Red"));
        assert!(field_held());

        keys(ui, "Ctrl+A");
        type_text(ui, "My Blue");
        keys(ui, "Return");
        pump(0);
        assert_eq!(
            section.renamed.take(),
            [("u2".into(), "t2".into(), "My Blue".into())]
        );
        section.refuse();
        assert_eq!(section.typed().as_deref(), Some("My Blue"));
        assert!(field_held());

        section.writes.set(false);
        keys(ui, "Return");
        pump(100);
        assert_eq!(section.renamed.take().len(), 1);
        assert!(field_held());

        section.writes.set(true);
        keys(ui, "Ctrl+A");
        type_text(ui, "Garnet");
        pump(600);
        click(&find(ui, AccessibleRole::Button, "Save"));
        pump(0);
        assert_eq!(
            section.renamed.take(),
            [("u2".into(), "t2".into(), "Garnet".into())]
        );
        section.rows.set_row_data(17, row("u2", "Garnet", "t2"));
        section.store();
        assert!(!exists(ui, NAME_FIELD));

        section.press("Garnet", "Rename");
        pump(600);
        click(&find(ui, AccessibleRole::Button, "Save"));
        pump(100);
        assert!(!exists(ui, NAME_FIELD));

        section.press("Garnet", "Rename");
        type_text(ui, "x");
        pump(600);
        click(&find(ui, AccessibleRole::Button, "Cancel"));
        pump(100);
        assert!(!exists(ui, NAME_FIELD));
        assert_eq!(section.renamed.take().len(), 0);

        section.press("Garnet", "Rename");
        keys(ui, "Ctrl+A");
        keys(ui, "Backspace");
        pump(0);
        assert_eq!(
            find(ui, AccessibleRole::Button, "Save").accessible_enabled(),
            Some(false)
        );
        keys(ui, "Escape");
        pump(100);

        section.press("My Blue", "Rename");
        type_text(ui, "Sky");
        section.scroll("Garnet", 5000.0);
        pick(ui, "Material of the Color Variants", 1);
        assert_eq!(
            section.renamed.take(),
            [("u1".into(), "t1".into(), "Sky".into())]
        );
        assert!(exists(ui, "Rose"));
        assert!(!exists(ui, NAME_FIELD));
    });
}

#[test]
fn a_prompt_belongs_to_the_revision_it_was_opened_on() {
    on_ui_thread(|| {
        let section = Section::new();
        section.writes.set(false);
        section.press("My Red", "Delete");
        section.rows.remove(17);
        section.rows.insert(16, row("u2", "My Red", "t9"));
        pump(100);
        section.press("My Red", "Delete");
        assert_eq!(section.deleted.take(), [("u2".into(), "t2".into())]);
        assert!(exists(&section.ui, QUESTION));
        assert_eq!(section.model().get_prompt_key(), "u2");
    });
}

#[test]
fn escape_closes_only_the_innermost_prompt() {
    on_ui_thread(|| {
        let section = Section::new();
        let ui = &section.ui;

        section.press("My Red", "Rename");
        type_text(ui, "abc");
        keys(ui, "Escape");
        pump(100);
        assert!(exists(ui, "My Red"));
        assert!(!exists(ui, NAME_FIELD));

        section.press("My Red", "Delete");
        keys(ui, "Escape");
        pump(100);
        assert!(!exists(ui, QUESTION));
        assert!(exists(ui, "My Red"));

        section.press("My Red", "Delete");
        keys(ui, "A");
        pump(100);
        assert!(exists(ui, QUESTION));
        assert_eq!(section.renamed.take().len(), 0);
        assert_eq!(section.deleted.take().len(), 0);

        keys(ui, "Escape");
        pump(100);
        assert!(!exists(ui, QUESTION));
        assert_eq!(section.dismissed.take().len(), 0);
        keys(ui, "Escape");
        pump(100);
        assert_eq!(section.dismissed.take().len(), 1);
    });
}

#[test]
fn a_closed_prompt_gives_the_keyboard_back_to_its_button() {
    on_ui_thread(|| {
        let section = Section::new();
        let ui = &section.ui;
        let tab_to_duplicate = |name: &str| {
            keys(ui, "Tab");
            pump(0);
            assert!(section.holds(name, "Duplicate"), "{name}");
        };

        section.press("My Red", "Rename");
        keys(ui, "Ctrl+A");
        type_text(ui, "Aqua");
        keys(ui, "Return");
        pump(0);
        section.rows.remove(17);
        section.rows.insert(16, row("u2", "Aqua", "t2"));
        section.store();
        // The exchanged row left the view one row above its end: the title and the last row are
        // clipped away, so the wheel turns over a row in the middle.
        section.scroll("Built In 14", -5000.0);
        assert!(keyboard_is_held(ui));
        assert!(section.holds("Aqua", "Rename"));
        tab_to_duplicate("Aqua");
        assert_eq!(section.renamed.take().len(), 1);

        section.press("Aqua", "Rename");
        keys(ui, "Escape");
        pump(100);
        assert!(section.holds("Aqua", "Rename"));
        tab_to_duplicate("Aqua");

        section.press("Aqua", "Rename");
        pump(600);
        click(&find(ui, AccessibleRole::Button, "Cancel"));
        pump(100);
        assert!(section.holds("Aqua", "Rename"));
        tab_to_duplicate("Aqua");

        section.press("Aqua", "Delete");
        pump(600);
        click(&find(ui, AccessibleRole::Button, "Keep"));
        pump(100);
        assert!(section.holds("Aqua", "Delete"));

        section.press("Aqua", "Rename");
        type_text(ui, "Z");
        // The open field stands in place of the name, so the row is found by its color.
        section.scroll("Color of Aqua", 5000.0);
        pump(600);
        click(&find(
            ui,
            AccessibleRole::Combobox,
            "Material of the Color Variants",
        ));
        pump(100);
        keys(ui, "Escape");
        pump(100);
        assert_eq!(section.renamed.take().len(), 1);
        section.rows.set_row_data(16, row("u2", "Z", "t2"));
        section.store();
        let list = find(
            ui,
            AccessibleRole::Combobox,
            "Material of the Color Variants",
        );
        assert!(element_holds_keyboard(ui, &list));

        section.scroll("Color Variants", -5000.0);
        section.press("Z", "Delete");
        section.press("Z", "Delete");
        section.rows.remove(16);
        section.model().set_prompt_key("".into());
        section.store();
        pump(100);
        assert!(keyboard_is_held(ui));
        keys(ui, "Tab");
        pump(0);
        assert!(keyboard_is_held(ui));
    });
}

/// The color editor in its dialog, with what it asks the program for.
struct Editor {
    ui: LchEditorDialogUnit,
    picked: Calls<slint::Color>,
    closed: Calls<ColorEditorHost>,
    dismissed: Calls<()>,
}

impl Editor {
    fn new() -> Self {
        let ui = LchEditorDialogUnit::new().expect("the unit is built");
        answer_steps(&ui);
        answer_holder!(&ui);
        answer_hex(&ui.global::<PhysicscolorModel>());
        let model = ui.global::<BodyColorEditorModel>();
        model.set_edited_color(slint::Color::from_rgb_u8(0x3a, 0x6b, 0x9c));
        model.set_has_solution(true);
        let picked = Calls::default();
        model.on_picker_picked(picked.sink());
        let closed = Calls::default();
        model.on_close_requested(closed.sink());
        let weak = ui.as_weak();
        model.on_suggest_variant_name(move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<BodyColorEditorModel>().set_naming(true);
            }
        });
        let dismissed = Calls::<()>::default();
        let sink = dismissed.sink();
        ui.on_dismissed(move || sink(()));
        pump(0);
        Self {
            ui,
            picked,
            closed,
            dismissed,
        }
    }

    /// Presses the first button called `label`: the innermost open part comes first.
    fn press(&self, label: &str) {
        pump(600);
        let button = ElementHandle::find_by_accessible_label(&self.ui, label)
            .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
            .unwrap_or_else(|| panic!("no button {label}"));
        click(&button);
        pump(100);
    }

    fn escape(&self) {
        keys(&self.ui, "Escape");
        pump(100);
    }

    /// Tabs until `element` has the keyboard.
    fn tab_to(&self, element: impl Fn() -> ElementHandle) {
        for _ in 0..40 {
            if element_holds_keyboard(&self.ui, &element()) {
                return;
            }
            keys(&self.ui, "Tab");
            pump(0);
        }
        panic!("Tab never reached the control: {:?}", focus_path(&self.ui));
    }
}

#[test]
fn escape_goes_from_the_picker_to_the_editor_to_the_dialog() {
    on_ui_thread(|| {
        let editor = Editor::new();
        let ui = &editor.ui;

        editor.press("Use Picker...");
        click(&find(ui, AccessibleRole::TextInput, "Color as Hex Digits"));
        editor.escape();
        assert!(!exists(ui, "Color as Hex Digits"));
        assert!(exists(ui, "Apply Color"));

        editor.press("Use Picker...");
        click(&find(
            ui,
            AccessibleRole::Groupbox,
            "Saturation and Brightness",
        ));
        editor.escape();
        assert!(!exists(ui, "Color as Hex Digits"));
        assert!(exists(ui, "Apply Color"));
        assert_eq!(editor.picked.take().len(), 0);

        ui.global::<BodyColorEditorModel>()
            .set_can_save_variant(true);
        pump(0);
        editor.press("Save as Variant...");
        assert!(exists(ui, "Variant Name"));
        editor.escape();
        assert!(!exists(ui, "Variant Name"));
        assert!(!ui.global::<BodyColorEditorModel>().get_naming());
        assert!(exists(ui, "Apply Color"));
        assert_eq!(editor.closed.take().len(), 0);
        assert_eq!(editor.dismissed.take().len(), 0);

        editor.escape();
        assert_eq!(editor.closed.take(), [ColorEditorHost::MaterialDialog]);
        assert!(!ui.get_editing());
        assert_eq!(editor.dismissed.take().len(), 0);

        editor.escape();
        assert_eq!(editor.dismissed.take().len(), 1);
    });
}

#[test]
fn other_keys_pass_an_inline_prompt() {
    on_ui_thread(|| {
        let editor = Editor::new();
        let ui = &editor.ui;
        // A wrapper scope without a control of its own has no name and no id.
        let on_a_control = || {
            focus_path(ui)
                .first()
                .is_some_and(|innermost| innermost != "FocusScope")
        };

        editor.press("Use Picker...");
        click(&find(ui, AccessibleRole::TextInput, "Color as Hex Digits"));
        for _ in 0..8 {
            keys(ui, "Tab");
            pump(0);
            assert!(on_a_control(), "{:?}", focus_path(ui));
        }

        let hue = || {
            ElementHandle::find_by_accessible_label(ui, "Hue")
                .last()
                .expect("the picker's hue strip")
        };
        for _ in 0..40 {
            if holds_focus(ui, "ColorPicker::hue-focus") {
                break;
            }
            keys(ui, "Tab");
            pump(0);
        }
        assert!(holds_focus(ui, "ColorPicker::hue-focus"));
        let degrees = || {
            hue()
                .accessible_value()
                .and_then(|value| value.parse::<i32>().ok())
                .expect("a hue")
        };
        let before = degrees();
        keys(ui, "Right");
        pump(0);
        assert_eq!(degrees(), before + 5);

        editor.press("Hide Picker");
        editor.tab_to(|| find(ui, AccessibleRole::Button, "Use Picker..."));
        for _ in 0..3 {
            keys(ui, "Tab");
            pump(0);
            assert!(on_a_control(), "{:?}", focus_path(ui));
        }
    });
}

#[test]
fn the_color_editor_gives_the_keyboard_back_to_its_buttons() {
    on_ui_thread(|| {
        let editor = Editor::new();
        let ui = &editor.ui;
        let on_picker_button = || holds_focus(ui, "LchEditor::tip-button-picker-open");

        editor.press("Use Picker...");
        editor.press("Use");
        assert!(on_picker_button());

        editor.press("Use Picker...");
        editor.press("Cancel");
        assert!(on_picker_button());

        editor.press("Use Picker...");
        editor.escape();
        assert!(on_picker_button());

        ui.global::<BodyColorEditorModel>()
            .set_can_save_variant(true);
        pump(0);
        editor.press("Save as Variant...");
        editor.press("Cancel");
        assert!(holds_focus(ui, "LchEditor::save-as"));
        editor.press("Save as Variant...");
        editor.escape();
        assert!(holds_focus(ui, "LchEditor::save-as"));

        ui.global::<BodyColorEditorModel>()
            .set_can_save_variant(false);
        pump(0);
        assert!(!exists(ui, "Save as Variant..."));
        editor.tab_to(|| find(ui, AccessibleRole::Button, "Use Picker..."));
        keys(ui, "Tab");
        pump(0);
        let cancel = find(ui, AccessibleRole::Button, "Cancel");
        assert!(element_holds_keyboard(ui, &cancel));
    });
}
