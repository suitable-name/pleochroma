//! The metadata editor: the keyboard after its question, what Enter does and what a save sends.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DiagramDetailData, KeyboardHolder, KeyboardModel, LibraryModel,
    MetadataDraft, MetadataEditorDialogUnit, click, click_at, exists, find, focus_path,
    keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

use crate::holder::answer_holder;

/// The record the dialog opens with.
fn record(title: &str) -> DiagramDetailData {
    DiagramDetailData {
        title: title.into(),
        ..DiagramDetailData::default()
    }
}

/// Opens the dialog anew on `seed`, closing it first when it is open.
fn open(ui: &MetadataEditorDialogUnit, seed: DiagramDetailData) {
    let model = ui.global::<LibraryModel>();
    model.set_metadata_editor_open(false);
    pump(50);
    model.set_metadata_editor_seed(seed);
    model.set_metadata_editor_open(true);
    pump(50);
}

/// Answers like the app: "" for an untouched text, else "No: <field>" for a text that holds
/// "abc" or "bad".
fn answer_problems(ui: &MetadataEditorDialogUnit) {
    ui.global::<LibraryModel>()
        .on_metadata_problem(|field, typed, stored| {
            if typed != stored && (typed.contains("abc") || typed.contains("bad")) {
                format!("No: {field:?}").into()
            } else {
                SharedString::new()
            }
        });
}

/// The dialog open on a design titled "Stone".
fn editor() -> MetadataEditorDialogUnit {
    let ui = MetadataEditorDialogUnit::new().expect("the unit is built");
    answer_problems(&ui);
    open(&ui, record("Stone"));
    answer_holder!(ui);
    ui
}

/// Clicks the field `label` and types `text` behind what it holds.
fn type_into(ui: &MetadataEditorDialogUnit, label: &str, text: &str) {
    click(&find(ui, AccessibleRole::TextInput, label));
    type_text(ui, text);
}

#[test]
fn escape_works_again_after_a_question_was_cancelled() {
    on_ui_thread(|| {
        let ui = editor();
        let model = ui.global::<LibraryModel>();
        type_into(&ui, "Title:", "x");
        keys(&ui, "Escape");
        pump(50);
        assert!(exists(&ui, "Discard Changes?"));

        keys(&ui, "Escape");
        pump(150);
        assert!(!exists(&ui, "Discard Changes?"));
        assert!(model.get_metadata_editor_open());

        keys(&ui, "Escape");
        pump(50);
        assert!(exists(&ui, "Discard"), "the question is asked again");
        assert!(model.get_metadata_editor_open());
        assert_eq!(ui.get_leaked(), 0);
    });
}

#[test]
fn enter_saves_the_metadata_from_a_field() {
    on_ui_thread(|| {
        let ui = editor();
        let model = ui.global::<LibraryModel>();
        let saves = Calls::<String>::default();
        let sink = saves.sink();
        model.on_save_metadata(move |draft| sink(draft.title.to_string()));
        let enter = || {
            keys(&ui, "Return");
            pump(0);
        };

        type_into(&ui, "Title:", " 2");
        enter();
        assert_eq!(saves.take(), ["Stone 2"]);

        // A wrong field: nothing is saved and the text stays.
        type_into(&ui, "L/W Ratio:", "abc");
        enter();
        assert_eq!(saves.take(), [] as [String; 0]);
        assert!(model.get_metadata_editor_open());
        let ratio = find(&ui, AccessibleRole::TextInput, "L/W Ratio:");
        assert_eq!(ratio.accessible_value().as_deref(), Some("abc"));

        // A save is on its way.
        open(&ui, record("Stone"));
        model.set_metadata_editor_busy(true);
        pump(50);
        enter();
        assert_eq!(saves.take(), [] as [String; 0]);
        assert!(model.get_metadata_editor_open());
        model.set_metadata_editor_busy(false);

        open(&ui, record("Stone"));
        type_into(&ui, "Title:", " 2");
        click(&find(&ui, AccessibleRole::Button, "Save Metadata"));
        assert_eq!(saves.take(), ["Stone 2"]);
    });
}

/// While the save runs every way out is off and says why; when it is not, the save button
/// says what it needs.
#[test]
fn a_saving_metadata_dialog_says_so_and_cannot_be_closed() {
    const HELD: &str = "The details are being saved. The dialog closes when that is done.";
    const SAVE_HINT: &str = "Save these details to the library.";
    const WRONG: &str = "Fix the fields marked in red to save.";
    on_ui_thread(|| {
        let ui = editor();
        let model = ui.global::<LibraryModel>();
        type_into(&ui, "Title:", "x");

        model.set_metadata_editor_busy(true);
        pump(150);
        for label in ["Close without saving", "Cancel", "Saving..."] {
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(false), "{label}");
            let said = button.accessible_description();
            assert_eq!(said.as_deref(), Some(HELD), "{label}");
        }
        let title = find(&ui, AccessibleRole::TextInput, "Title:");
        assert_eq!(title.accessible_enabled(), Some(false));
        let shape = find(&ui, AccessibleRole::Combobox, "Shape");
        assert_eq!(shape.accessible_enabled(), Some(false));
        keys(&ui, "Escape");
        pump(50);
        click_at(&ui, 5.0, 5.0);
        pump(50);
        assert!(model.get_metadata_editor_open());
        assert!(!exists(&ui, "Discard Changes?"));

        model.set_metadata_editor_busy(false);
        pump(150);
        for label in ["Close without saving", "Cancel", "Save Metadata"] {
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(true), "{label}");
        }
        let save = find(&ui, AccessibleRole::Button, "Save Metadata");
        assert_eq!(save.accessible_description().as_deref(), Some(SAVE_HINT));
        let title = find(&ui, AccessibleRole::TextInput, "Title:");
        assert_eq!(title.accessible_enabled(), Some(true));
        keys(&ui, "Escape");
        pump(50);
        assert!(exists(&ui, "Discard"));
        keys(&ui, "Escape");
        pump(150);

        type_into(&ui, "L/W Ratio:", "abc");
        pump(50);
        let save = find(&ui, AccessibleRole::Button, "Save Metadata");
        assert_eq!(save.accessible_enabled(), Some(false));
        assert_eq!(save.accessible_description().as_deref(), Some(WRONG));
    });
}

/// Every field that Rust judges shows its line, speaks it and turns Save off.
#[test]
fn the_dialog_marks_a_field_and_turns_save_off() {
    const WRONG: &str = "Fix the fields marked in red to save.";
    on_ui_thread(|| {
        let ui = editor();
        for (label, field, hint) in [
            (
                "Title:",
                "Title",
                "The name the library shows for this design.",
            ),
            (
                "Facet Count:",
                "Facets",
                "How many facets the finished stone has. A second number after a plus is the \
                 girdle: 57+8 means 57 facets and 8 girdle facets.",
            ),
            (
                "L/W Ratio:",
                "LwRatio",
                "Length divided by width. 1.0 is round or square; a higher number is a longer \
                 stone.",
            ),
            ("H/W Ratio:", "HwRatio", "Total height divided by width."),
            ("C/W Ratio:", "CwRatio", "Crown height divided by width."),
            ("P/W Ratio:", "PwRatio", "Pavilion depth divided by width."),
            (
                "Volume (Vol/W\u{b3}):",
                "Volume",
                "The stone's volume divided by its width cubed. A rough guide to how much it \
                 weighs for its size.",
            ),
        ] {
            open(&ui, record("Stone"));
            let line = format!("No: {field}");
            let input = find(&ui, AccessibleRole::TextInput, label);
            assert!(!exists(&ui, &line), "{label}");
            assert_eq!(input.accessible_description().as_deref(), Some(hint));
            let save = find(&ui, AccessibleRole::Button, "Save Metadata");
            assert_eq!(save.accessible_enabled(), Some(true), "{label}");

            click(&input);
            keys(&ui, "Ctrl+A");
            type_text(&ui, "bad");
            pump(50);

            assert!(exists(&ui, &line), "{label}");
            let input = find(&ui, AccessibleRole::TextInput, label);
            assert_eq!(input.accessible_description().as_deref(), Some(line.as_str()));
            let save = find(&ui, AccessibleRole::Button, "Save Metadata");
            assert_eq!(save.accessible_enabled(), Some(false), "{label}");
            assert_eq!(save.accessible_description().as_deref(), Some(WRONG));
        }
    });
}

/// The app's close guard reads the flag, which a new dialog writes afresh.
#[test]
fn the_metadata_editor_tells_the_model_when_it_holds_edits() {
    on_ui_thread(|| {
        let ui = editor();
        let model = ui.global::<LibraryModel>();
        pump(0);
        assert!(!model.get_metadata_editor_dirty());
        click(&find(&ui, AccessibleRole::TextInput, "Title:"));
        keys(&ui, "End");
        type_text(&ui, "x");
        pump(0);
        assert!(model.get_metadata_editor_dirty());
        keys(&ui, "Backspace");
        pump(0);
        assert!(!model.get_metadata_editor_dirty());
        type_text(&ui, "x");
        pump(0);
        assert!(model.get_metadata_editor_dirty());
        model.set_metadata_editor_open(false);
        pump(0);
        model.set_metadata_editor_open(true);
        pump(0);
        assert!(!model.get_metadata_editor_dirty());
    });
}

#[test]
fn the_dialog_sends_what_was_typed() {
    on_ui_thread(|| {
        let ui = MetadataEditorDialogUnit::new().expect("the unit is built");
        let model = ui.global::<LibraryModel>();
        let shapes: Vec<SharedString> = ["Unclassified", "Round", "Oval"]
            .into_iter()
            .map(SharedString::from)
            .collect();
        model.set_metadata_editor_shapes(ModelRc::new(VecModel::from(shapes)));
        let saves = Calls::<MetadataDraft>::default();
        model.on_save_metadata(saves.sink());
        let seed = |shape: &str| DiagramDetailData {
            designer: "A".into(),
            shape: shape.into(),
            lw_ratio: "1.0".into(),
            volume: "0.4".into(),
            ..record("S")
        };
        let sent = |designer: &str, shape: &str| MetadataDraft {
            title: "S".into(),
            designer: designer.into(),
            shape: shape.into(),
            lw_ratio: "1.0".into(),
            volume: "0.4".into(),
            ..MetadataDraft::default()
        };
        let save = || click(&find(&ui, AccessibleRole::Button, "Save Metadata"));

        model.set_metadata_editor_shape_index(1);
        open(&ui, seed("Round"));
        answer_holder!(ui);
        type_into(&ui, "Designer:", "B");
        keys(&ui, "Tab");
        keys(&ui, "Down");
        save();
        assert_eq!(saves.take(), [sent("AB", "Oval")]);

        model.set_metadata_editor_shape_index(1);
        open(&ui, seed("Round"));
        save();
        assert_eq!(saves.take(), [sent("A", "Round")]);

        model.set_metadata_editor_shape_index(1);
        open(&ui, seed("Round"));
        click(&find(&ui, AccessibleRole::TextInput, "Designer:"));
        keys(&ui, "Tab");
        keys(&ui, "Up");
        save();
        assert_eq!(saves.take(), [sent("A", "")]);

        model.set_metadata_editor_shape_index(-1);
        open(&ui, seed("Barrel"));
        save();
        assert_eq!(saves.take(), [sent("A", "Barrel")]);
    });
}
