//! The saved lightings of the Lighting tab: the keyboard after each action, the lighting the
//! open options belong to, and the save row.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, LightingPresetItem, LightingSectionUnit, SaveLightingAnswer,
    ViewportModel, click, exists, find, holds_focus, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::NAME_FIELD;

const RENAME: &str = "Rename this saved lighting";
const DELETE: &str = "Delete this saved lighting";
const EXPORT: &str = "Usable for Export";
const EXPORT_ADD: &str = "Add this lighting to the export dialog's list of lightings.";
const EXPORT_TAKE_OUT: &str = "In the export dialog's list of lightings. Click to take it out.";
const SAVE_CURRENT: &str = "Save Current...";
const VIEW_FIELD: &str = "Name for the Saved View";

const EXPORT_ACTION: &str = "LightingPresetsSection::export-action";
const KEEP_DELETE: &str = "LightingPresetsSection::keep-delete";
const KEEP_REPLACE: &str = "LightingPresetsSection::keep-action";
const SAVE_LINK: &str = "LightingPresetsSection::save-link";
const EDIT: &str = "LightingPresetsSection::edit";
const MORE: &str = "PresetChip::more";

/// The section with a list the test holds, answering every callback on it.
struct Section {
    ui: LightingSectionUnit,
    rows: Rc<VecModel<LightingPresetItem>>,
    renames: Calls<(String, String)>,
    deletes: Calls<String>,
    toggles: Calls<(String, bool)>,
    saves: Calls<(String, bool, bool)>,
    accepts_rename: Rc<Cell<bool>>,
    question: Rc<RefCell<String>>,
}

fn item(id: &str, name: &str, built_in: bool) -> LightingPresetItem {
    LightingPresetItem {
        id: id.into(),
        name: name.into(),
        built_in,
        export_usable: false,
        has_env_map: false,
        selected: false,
    }
}

fn row_of(rows: &VecModel<LightingPresetItem>, id: &str) -> Option<usize> {
    (0..rows.row_count()).find(|&row| rows.row_data(row).is_some_and(|data| data.id == id))
}

impl Section {
    fn new(items: Vec<LightingPresetItem>) -> Self {
        let ui = LightingSectionUnit::new().expect("the unit is built");
        let section = Self {
            ui,
            rows: Rc::new(VecModel::from(items)),
            renames: Calls::default(),
            deletes: Calls::default(),
            toggles: Calls::default(),
            saves: Calls::default(),
            accepts_rename: Rc::new(Cell::new(true)),
            question: Rc::default(),
        };
        let model = section.ui.global::<ViewportModel>();
        model.set_lighting_presets(ModelRc::from(Rc::clone(&section.rows)));
        model.on_suggest_lighting_name(|| "Lighting 3".into());

        let (rows, sink) = (Rc::clone(&section.rows), section.renames.sink());
        let accepts = Rc::clone(&section.accepts_rename);
        model.on_rename_lighting_preset(move |id: SharedString, name: SharedString| {
            sink((id.to_string(), name.to_string()));
            let row = row_of(&rows, &id).filter(|_| accepts.get());
            let Some((row, mut data)) =
                row.and_then(|row| rows.row_data(row).map(|data| (row, data)))
            else {
                return false;
            };
            data.name = name;
            rows.set_row_data(row, data);
            true
        });
        let (rows, sink) = (Rc::clone(&section.rows), section.deletes.sink());
        model.on_delete_lighting_preset(move |id: SharedString| {
            sink(id.to_string());
            if let Some(row) = row_of(&rows, &id) {
                rows.remove(row);
            }
        });
        let (rows, sink) = (Rc::clone(&section.rows), section.toggles.sink());
        model.on_toggle_preset_export_usable(move |id: SharedString, usable: bool| {
            sink((id.to_string(), usable));
            let row = row_of(&rows, &id);
            if let Some((row, mut data)) =
                row.and_then(|row| rows.row_data(row).map(|data| (row, data)))
            {
                data.export_usable = usable;
                rows.set_row_data(row, data);
            }
        });
        let (question, sink) = (Rc::clone(&section.question), section.saves.sink());
        model.on_save_lighting(move |name, with_pose, replace| {
            sink((name.to_string(), with_pose, replace));
            let question = question.borrow().clone();
            SaveLightingAnswer {
                saved: question.is_empty(),
                question: question.into(),
            }
        });
        pump(0);
        section
    }

    /// Clicks the button with this accessible name and lets the section follow.
    fn press(&self, label: &str) {
        click(&find(&self.ui, AccessibleRole::Button, label));
        pump(0);
    }

    fn key(&self, chord: &str) {
        keys(&self.ui, chord);
        pump(0);
    }

    fn open_options(&self, name: &str) {
        self.press(&format!("Saved Lighting Options {name}"));
    }

    fn holds(&self, id: &str) -> bool {
        holds_focus(&self.ui, id)
    }

    fn tab_to(&self, id: &str) {
        for _ in 0..40 {
            if self.holds(id) {
                return;
            }
            self.key("Tab");
        }
        panic!("Tab never reaches {id}");
    }

    /// The keyboard is on the "..." button of the lighting whose options are open: Space
    /// closes them and opens them again.
    fn expect_on_options_button(&self) {
        assert!(self.holds(MORE), "the keyboard is not on a \"...\" button");
        self.key("Space");
        assert!(!exists(&self.ui, RENAME), "another lighting's button");
        self.key("Space");
        assert!(exists(&self.ui, RENAME));
    }

    fn field_text(&self, name: &str) -> Option<String> {
        let label = format!("New Name for Saved Lighting {name}");
        find(&self.ui, AccessibleRole::TextInput, &label)
            .accessible_value()
            .map(|text| text.to_string())
    }

    /// Presses the export chip and checks that its sentence says what the next press does.
    fn press_export(&self) {
        let chip = find(&self.ui, AccessibleRole::Button, EXPORT);
        let sentence = if chip.accessible_checked() == Some(true) {
            EXPORT_TAKE_OUT
        } else {
            EXPORT_ADD
        };
        assert_eq!(chip.accessible_description().as_deref(), Some(sentence));
        self.press(EXPORT);
    }

    /// The open options are those of `id` and stand under the chip called `name`.
    fn expect_options_of(&self, id: &str, name: &str) {
        self.press_export();
        let ids: Vec<_> = self.toggles.take().into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, [id]);
        let chip = find(
            &self.ui,
            AccessibleRole::Button,
            &format!("Saved Lighting Options {name}"),
        );
        let strip = find(&self.ui, AccessibleRole::Button, RENAME);
        let below = strip.absolute_position().y - chip.absolute_position().y;
        assert!(below > 0.0 && below < 80.0, "{name}: {below}");
    }
}

fn three() -> Vec<LightingPresetItem> {
    vec![
        item("a", "A", false),
        item("b", "B", false),
        item("c", "C", false),
    ]
}

#[test]
fn each_action_of_a_saved_lighting_leaves_the_keyboard_where_it_is_needed() {
    on_ui_thread(|| {
        let section = Section::new(three());
        section.open_options("B");

        section.tab_to(EXPORT_ACTION);
        section.key("Space");
        assert_eq!(section.toggles.take(), [("b".to_owned(), true)]);
        assert!(section.holds(EXPORT_ACTION));

        section.press(RENAME);
        assert!(section.holds(EDIT));
        assert_eq!(section.field_text("B").as_deref(), Some("B"));
        type_text(&section.ui, "D");
        assert_eq!(section.field_text("B").as_deref(), Some("D"));
        section.key("Escape");
        assert_eq!(section.renames.take(), [] as [(String, String); 0]);
        section.expect_on_options_button();

        section.press(RENAME);
        section.accepts_rename.set(false);
        type_text(&section.ui, "A");
        section.key("Return");
        assert_eq!(section.renames.take(), [("b".to_owned(), "A".to_owned())]);
        assert_eq!(section.field_text("B").as_deref(), Some("A"));
        assert!(section.holds(EDIT));

        section.accepts_rename.set(true);
        section.key("Ctrl+A");
        type_text(&section.ui, "D");
        section.key("Return");
        assert_eq!(section.renames.take(), [("b".to_owned(), "D".to_owned())]);
        assert!(exists(&section.ui, "Saved Lighting Options D"));
        section.expect_on_options_button();

        section.press(DELETE);
        assert!(exists(&section.ui, "Keep the saved lighting D"));
        assert!(section.holds(KEEP_DELETE));
        section.key("Space");
        assert_eq!(section.deletes.take(), [] as [String; 0]);
        section.expect_on_options_button();

        section.press(DELETE);
        section.press("Confirm deleting the saved lighting D");
        assert_eq!(section.deletes.take(), ["b".to_owned()]);
        assert!(!exists(&section.ui, DELETE));
        section.open_options("C");
        assert!(exists(&section.ui, RENAME));
        assert!(!exists(
            &section.ui,
            "Confirm deleting the saved lighting C"
        ));
    });
}

/// Opening another lighting's options while a rename is open ends the rename as leaving the
/// field does.
#[test]
fn another_lightings_button_ends_an_open_rename() {
    for (typed, accepted) in [(true, true), (true, false), (false, true)] {
        on_ui_thread(move || {
            let section = Section::new(three());
            section.accepts_rename.set(accepted);
            section.open_options("C");
            section.press(RENAME);
            if typed {
                type_text(&section.ui, "E");
            }
            section.open_options("A");
            let renames = section.renames.take();
            if typed {
                assert_eq!(renames, [("c".to_owned(), "E".to_owned())]);
            } else {
                assert_eq!(renames, [] as [(String, String); 0]);
            }
            if accepted {
                section.press_export();
                assert_eq!(section.toggles.take(), [("a".to_owned(), true)]);
            } else {
                assert_eq!(section.field_text("C").as_deref(), Some("E"));
            }
        });
    }
}

#[test]
fn the_open_options_belong_to_a_lighting_and_not_to_a_place() {
    on_ui_thread(|| {
        let mut items = three();
        items.push(item("d", "D", true));
        let section = Section::new(items);
        section.open_options("B");
        section.expect_options_of("b", "B");

        section.rows.remove(0);
        pump(0);
        section.expect_options_of("b", "B");

        section.rows.insert(0, item("x", "X", false));
        section.rows.insert(0, item("y", "Y", false));
        pump(0);
        section.expect_options_of("b", "B");

        section.open_options("C");
        section.expect_options_of("c", "C");
        section.open_options("C");
        assert!(!exists(&section.ui, RENAME));

        section.open_options("D");
        assert!(exists(&section.ui, EXPORT));
        assert!(!exists(&section.ui, RENAME) && !exists(&section.ui, DELETE));
    });
}

#[test]
fn the_save_row_saves_only_on_enter_or_its_button() {
    on_ui_thread(|| {
        let section = Section::new(three());
        let field = || exists(&section.ui, NAME_FIELD);
        let view_field = || exists(&section.ui, VIEW_FIELD);

        section.press(SAVE_CURRENT);
        click(&find(
            &section.ui,
            AccessibleRole::Checkbox,
            "Include the camera pose",
        ));
        pump(0);
        // With the camera pose the field names a view.
        assert!(view_field() && !field());
        assert_eq!(
            find(&section.ui, AccessibleRole::TextInput, VIEW_FIELD)
                .accessible_description()
                .as_deref(),
            Some(
                "Save the lighting and the camera pose under this name. Enter saves it, and Escape closes the name field."
            )
        );
        assert_eq!(section.saves.take(), [] as [(String, bool, bool); 0]);

        section.key("Return");
        assert_eq!(
            section.saves.take(),
            [("Lighting 3".to_owned(), true, false)]
        );
        assert!(!field() && !view_field());
        assert!(section.holds(SAVE_LINK));

        section.press(SAVE_CURRENT);
        section.key("Escape");
        assert!(!field() && section.holds(SAVE_LINK));
        section.press(SAVE_CURRENT);
        section.press("Cancel");
        assert!(!field() && section.holds(SAVE_LINK));
        assert_eq!(section.saves.take(), [] as [(String, bool, bool); 0]);

        section.press(SAVE_CURRENT);
        section.key("Backspace");
        section.key("Return");
        let check = find(&section.ui, AccessibleRole::Button, "Type a name first");
        assert_eq!(check.accessible_enabled(), Some(false));
        click(&check);
        pump(0);
        assert_eq!(section.saves.take(), [] as [(String, bool, bool); 0]);
        section.press("Cancel");

        *section.question.borrow_mut() = "A saved lighting called Lighting 3 exists.".to_owned();
        section.press(SAVE_CURRENT);
        section.key("Return");
        assert_eq!(
            section.saves.take(),
            [("Lighting 3".to_owned(), false, false)]
        );
        assert!(exists(
            &section.ui,
            "Keep the old look of the saved lighting Lighting 3"
        ));
        assert!(section.holds(KEEP_REPLACE));
        section.key("Space");
        assert!(section.holds("SaveNameRow::name-edit"));
        type_text(&section.ui, "x");
        pump(0);
        assert!(!exists(
            &section.ui,
            "A saved lighting called Lighting 3 exists."
        ));
        assert_eq!(section.saves.take(), [] as [(String, bool, bool); 0]);
    });
}
