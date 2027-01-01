//! The header over the picture: the title and shape prompts, and what a remote library greys out.

use crate::{holder::answer_holder, keyboard_step::answer_steps};
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DetailActionsUnit, DetailHeaderUnit, DiagramDetailData, EditorModel,
    KeyboardHolder, KeyboardModel, LibraryModel, PreferencesModel, RemoteWorkerModel, click,
    exists, find, focus_path, holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

const PENCIL: &str = "DetailHeaderView::rename_pencil";
const SHAPE_PENCIL: &str = "DesignChipsRow::shape_pencil";
const BASE: &str = "DetailHeaderUnit::base";

fn detail(id: i32, title: &str) -> DiagramDetailData {
    DiagramDetailData {
        id,
        title: title.into(),
        url: "local://5".into(),
        is_local: true,
        ..DiagramDetailData::default()
    }
}

fn header(title: &str) -> DetailHeaderUnit {
    let ui = DetailHeaderUnit::new().expect("the unit is built");
    answer_holder!(ui);
    answer_steps(&ui);
    let library = ui.global::<LibraryModel>();
    library.set_current_detail(detail(5, title));
    library.set_requested_entry_id(5);
    pump(0);
    ui
}

/// Presses Tab until `id` has the keyboard.
fn tab_to(ui: &DetailHeaderUnit, id: &str) {
    for _ in 0..60 {
        if holds_focus(ui, id) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("{id} is never reached: {:?}", focus_path(ui));
}

fn renames(ui: &DetailHeaderUnit) -> Calls<(i32, SharedString)> {
    let calls = Calls::default();
    let sink = calls.sink();
    ui.global::<LibraryModel>()
        .on_rename_diagram(move |id, title| sink((id, title)));
    calls
}

fn open_prompt(ui: &DetailHeaderUnit) {
    tab_to(ui, PENCIL);
    keys(ui, "Space");
    pump(0);
}

fn title_field(ui: &DetailHeaderUnit) -> String {
    find(ui, AccessibleRole::TextInput, "Design Title")
        .accessible_value()
        .map_or_default(String::from)
}

fn settle() {
    pump(100);
    pump(100);
    pump(0);
}

fn assert_closed(ui: &DetailHeaderUnit) {
    let library = ui.global::<LibraryModel>();
    assert_eq!(library.get_renaming_id(), -1);
    assert_eq!(library.get_rename_text(), "");
    assert!(!exists(ui, "Design Title"));
}

#[test]
fn a_renamed_title_is_stored_once_and_the_pencil_has_the_keyboard() {
    on_ui_thread(|| {
        let ui = header("Old");
        let calls = renames(&ui);
        let library = ui.global::<LibraryModel>();
        let call = |title: &str| (5, SharedString::from(title));

        open_prompt(&ui);
        assert_eq!(library.get_renaming_id(), 5);
        assert_eq!(title_field(&ui), "Old");
        assert!(holds_focus(&ui, "InlineEdit::field"));

        type_text(&ui, "New");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(calls.take(), [call("New")]);
        assert_closed(&ui);
        assert!(holds_focus(&ui, PENCIL));
        library.set_current_detail(detail(5, "New"));

        keys(&ui, "Space");
        pump(0);
        type_text(&ui, "X");
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
        assert_closed(&ui);
        assert!(holds_focus(&ui, PENCIL));

        keys(&ui, "Space");
        pump(0);
        type_text(&ui, "Two");
        keys(&ui, "Shift+Tab");
        pump(0);
        assert_eq!(calls.take(), [call("Two")]);
        assert_closed(&ui);
        assert!(!holds_focus(&ui, PENCIL));
        library.set_current_detail(detail(5, "Two"));

        open_prompt(&ui);
        type_text(&ui, "Three");
        click(&find(&ui, AccessibleRole::Button, "Save the New Title"));
        settle();
        assert_eq!(calls.take(), [call("Three")]);
        assert_closed(&ui);
        assert!(holds_focus(&ui, BASE));
        library.set_current_detail(detail(5, "Three"));

        open_prompt(&ui);
        type_text(&ui, "X");
        click(&find(&ui, AccessibleRole::Button, "Cancel the Rename"));
        settle();
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
        assert_closed(&ui);

        nothing_to_store_and_no_tab_stop(&ui, &calls);
    });
}

/// Return without a change and with an empty field store nothing; Tab never rests on the check
/// or the cross.
fn nothing_to_store_and_no_tab_stop(ui: &DetailHeaderUnit, calls: &Calls<(i32, SharedString)>) {
    open_prompt(ui);
    keys(ui, "Return");
    pump(0);
    assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
    assert_closed(ui);
    assert!(holds_focus(ui, PENCIL));

    keys(ui, "Space");
    pump(0);
    keys(ui, "Backspace");
    keys(ui, "Return");
    pump(0);
    assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
    assert_closed(ui);
    assert!(holds_focus(ui, PENCIL));

    keys(ui, "Space");
    pump(0);
    for _ in 0..40 {
        keys(ui, "Tab");
        pump(0);
        assert!(!holds_focus(ui, "DetailHeaderView::rename_save"));
        assert!(!holds_focus(ui, "DetailHeaderView::rename_cancel"));
    }
}

#[test]
fn a_title_prompt_outlives_a_refresh_and_ends_when_its_header_goes() {
    on_ui_thread(|| {
        let ui = header("Old");
        let calls = renames(&ui);
        let library = ui.global::<LibraryModel>();

        open_prompt(&ui);
        type_text(&ui, "New");
        library.set_current_detail(DiagramDetailData {
            gear: "96".into(),
            ..detail(5, "Old")
        });
        pump(0);
        assert_eq!(title_field(&ui), "New");

        library.set_current_detail(DiagramDetailData {
            id: -1,
            ..DiagramDetailData::default()
        });
        settle();
        library.set_current_detail(detail(5, "Old"));
        pump(0);
        assert_eq!(title_field(&ui), "New");
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);

        ui.set_user_collapsed(true);
        settle();
        assert_eq!(calls.take(), [(5, SharedString::from("New"))]);
        assert_eq!(library.get_renaming_id(), -1);

        ui.set_user_collapsed(false);
        pump(0);
        open_prompt(&ui);
        type_text(&ui, "Z");
        library.set_requested_entry_id(6);
        library.set_current_detail(detail(6, "Other"));
        settle();
        assert!(!exists(&ui, "Design Title"));
        assert_eq!(calls.take(), [(5, SharedString::from("Z"))]);

        library.set_requested_entry_id(5);
        library.set_current_detail(detail(5, "Old"));
        pump(0);
        open_prompt(&ui);
        type_text(&ui, "New");
        // The watcher's call while a text field has the keyboard: no surface may take it.
        let keyboard = ui.global::<KeyboardModel>();
        keyboard.set_home_layer(10);
        keyboard.set_home_call(keyboard.get_home_call() + 1);
        pump(0);
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
        assert_eq!(title_field(&ui), "New");
    });
}

#[test]
fn the_shape_list_gives_the_keyboard_back() {
    on_ui_thread(|| {
        let ui = header("Old");
        let library = ui.global::<LibraryModel>();
        let options = ["Round", "Oval"].map(SharedString::from).to_vec();
        library.set_shape_picker_options(ModelRc::new(VecModel::from(options)));
        library.set_shape_picker_current_index(0);
        let shapes = Calls::<SharedString>::default();
        library.on_set_shape(shapes.sink());
        let unused = Calls::<SharedString>::default();
        ui.on_base_key(unused.sink());
        pump(0);
        let cancel = "Cancel the Shape Change";

        tab_to(&ui, SHAPE_PENCIL);
        keys(&ui, "Space");
        pump(0);
        assert!(exists(&ui, cancel));
        assert!(keyboard_is_held(&ui) && !holds_focus(&ui, SHAPE_PENCIL));
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(shapes.take(), [] as [slint::SharedString; 0]);
        assert!(holds_focus(&ui, SHAPE_PENCIL));

        keys(&ui, "Space");
        pump(0);
        keys(&ui, "Down");
        pump(0);
        assert_eq!(shapes.take(), [SharedString::from("Oval")]);
        assert!(holds_focus(&ui, SHAPE_PENCIL));

        // The cutter moved on: a pencil built anew leaves the keyboard alone.
        keys(&ui, "Tab");
        pump(0);
        library.set_current_detail(DiagramDetailData {
            id: -1,
            ..DiagramDetailData::default()
        });
        pump(0);
        library.set_current_detail(detail(5, "Old"));
        pump(0);
        assert!(!holds_focus(&ui, SHAPE_PENCIL));

        tab_to(&ui, SHAPE_PENCIL);
        keys(&ui, "Space");
        pump(0);
        click(&find(&ui, AccessibleRole::Button, cancel));
        settle();
        assert_eq!(shapes.take(), [] as [slint::SharedString; 0]);
        assert!(holds_focus(&ui, BASE));

        tab_to(&ui, SHAPE_PENCIL);
        keys(&ui, "Space");
        pump(0);
        library.set_requested_entry_id(6);
        library.set_current_detail(detail(6, "Other"));
        pump(0);
        assert!(!exists(&ui, cancel));

        tab_to(&ui, SHAPE_PENCIL);
        keys(&ui, "Space");
        pump(0);
        library.set_current_detail(DiagramDetailData {
            gear: "96".into(),
            ..detail(6, "Other")
        });
        pump(0);
        assert!(exists(&ui, cancel));
        unused.clear();
        keys(&ui, "F5");
        assert_eq!(unused.take().len(), 1);
    });
}

#[test]
fn an_empty_header_asks_for_a_design_of_the_library() {
    on_ui_thread(|| {
        const PROMPT: &str = "Select a design in the library";
        let ui = header("");
        let editor = ui.global::<EditorModel>();
        for (compact, enabled, label, text) in [
            (false, false, "", PROMPT),
            (true, false, "", PROMPT),
            (false, true, "Untitled design", "Untitled design"),
            (true, true, "Untitled design", "Untitled design"),
        ] {
            ui.set_compact(compact);
            editor.set_enabled(enabled);
            editor.set_design_label(label.into());
            pump(0);
            assert!(exists(&ui, text), "{compact} {enabled}: {text}");
            assert_eq!(exists(&ui, PROMPT), text == PROMPT);
        }

        ui.set_compact(false);
        let library = ui.global::<LibraryModel>();
        for (competition, shown) in [("1", true), ("0", false), ("", false)] {
            library.set_current_detail(DiagramDetailData {
                competition: competition.into(),
                ..detail(5, "Old")
            });
            pump(0);
            assert_eq!(exists(&ui, "Competition Design"), shown, "{competition:?}");
            if shown {
                let badge = find(&ui, AccessibleRole::Text, "Competition Design");
                assert_eq!(
                    badge.accessible_description().as_deref(),
                    Some("This design is marked as a competition design in the library.")
                );
            }
        }
    });
}

/// A design with every figure the one-line header can show.
fn measured() -> DiagramDetailData {
    DiagramDetailData {
        shape: "Round".into(),
        gear: "96".into(),
        facets: "57".into(),
        lw_ratio: "1.000".into(),
        cw_ratio: "0.150".into(),
        ri: "1.76".into(),
        material_guess: "Sapphire?".into(),
        ..detail(5, "Round Brilliant")
    }
}

fn resize(ui: &DetailHeaderUnit, width: u16) {
    pleochroma_cut_ui_units::resize!(ui, f32::from(width), 300.0);
}

#[test]
fn the_one_line_header_drops_its_chips_by_width() {
    on_ui_thread(|| {
        const CHIPS: [&str; 6] = [
            "Shape: Round",
            "Gear: 96",
            "Facets: 57",
            "L/W: 1.000",
            "R.I.: 1.76",
            "Material: Sapphire?",
        ];
        let ui = header("Round Brilliant");
        let library = ui.global::<LibraryModel>();
        library.set_current_detail(measured());
        ui.set_user_collapsed(true);
        let shown = |ui: &DetailHeaderUnit| CHIPS.map(|chip| exists(ui, chip));
        let four = [true, true, true, false, true, false];
        for (width, wanted) in [
            (1500, [true; 6]),
            (1499, four),
            (1100, four),
            (1099, [true, false, false, false, false, false]),
            (1000, [true, false, false, false, false, false]),
            (999, [false; 6]),
        ] {
            resize(&ui, width);
            assert_eq!(shown(&ui), wanted, "{width}");
            assert!(exists(&ui, "Places"), "{width}");
        }

        library.set_current_detail(detail(5, "Round Brilliant"));
        resize(&ui, 1500);
        assert_eq!(shown(&ui), [false; 6]);
    });
}

#[test]
fn the_full_header_has_its_chevron_above_800_px() {
    on_ui_thread(|| {
        let ui = header("Round Brilliant");
        ui.global::<LibraryModel>().set_current_detail(measured());
        ui.set_user_collapsed(false);
        for (width, chevron) in [(800, true), (799, false)] {
            resize(&ui, width);
            assert_eq!(exists(&ui, "Design Header"), chevron, "{width}");
        }

        let top = |label: &str| find(&ui, AccessibleRole::Text, label).absolute_position().y;
        // (width, the chips share the title's line, C/W stands on a line below Shape)
        for (width, inline, split) in [
            (2000, true, false),
            (1999, false, false),
            (1100, false, false),
            (1099, false, true),
        ] {
            resize(&ui, width);
            let title = top("Round Brilliant");
            let shape = top("Shape Round");
            let crown = top("C/W: 0.150");
            assert_eq!(
                (shape - title).abs() < 12.0,
                inline,
                "{width}: {title} {shape}"
            );
            assert_eq!(crown - shape > 12.0, split, "{width}: {shape} {crown}");
        }
    });
}

#[test]
fn delete_in_the_header_closes_the_menu_and_asks() {
    on_ui_thread(|| {
        let ui = header("Old");
        let asked = Calls::<bool>::default();
        let sink = asked.sink();
        let weak = ui.as_weak();
        ui.global::<LibraryModel>().on_delete_diagram(move || {
            if let Some(ui) = weak.upgrade() {
                sink(exists(&ui, "Build This Design"));
            }
        });
        let no_inline_question = || {
            for text in ["Delete this design?", "Yes", "No"] {
                assert!(!exists(&ui, text), "{text}");
            }
        };

        click(&find(&ui, AccessibleRole::Button, "More Actions"));
        assert!(exists(&ui, "Build This Design"));
        no_inline_question();
        keys(&ui, "End");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(asked.take(), [false]);
        no_inline_question();
    });
}

#[test]
fn a_header_export_that_cannot_work_is_greyed_with_its_reason() {
    on_ui_thread(|| {
        const ASC: &str = "This remote design has no .asc file of its own. A new one can be made \
                           only from a design in the local library.";
        const GCS: &str = "This remote design has no .gcs file of its own. A new one can be made \
                           only from a design in the local library.";
        const ITEM: &str = "Export Gem Cut Studio File";
        let ui = DetailActionsUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let library = ui.global::<LibraryModel>();
        let asc = Calls::<()>::default();
        let sink = asc.sink();
        ui.on_export_asc(move || sink(()));
        let gcs = Calls::<()>::default();
        let sink = gcs.sink();
        ui.on_export_gcs(move || sink(()));
        let state = |label: &str| {
            let button = find(&ui, AccessibleRole::Button, label);
            (
                button.accessible_enabled(),
                button.accessible_description().map(String::from),
            )
        };
        let off = |reason: &str| (Some(false), Some(reason.to_owned()));

        for (reason, calls) in [("", 1), (ASC, 0)] {
            library.set_asc_export_reason(reason.into());
            pump(0);
            if reason.is_empty() {
                assert_eq!(state("Export .asc").0, Some(true));
            } else {
                assert_eq!(state("Export .asc"), off(ASC));
            }
            click(&find(&ui, AccessibleRole::Button, "Export .asc"));
            pump(600);
            assert_eq!(asc.take().len(), calls, "{reason}");
        }

        for (reason, calls) in [("", 1), (GCS, 0)] {
            library.set_gcs_export_reason(reason.into());
            pump(0);
            click(&find(&ui, AccessibleRole::Button, "More Actions"));
            if reason.is_empty() {
                assert_eq!(state(ITEM).0, Some(true));
            } else {
                assert_eq!(state(ITEM), off(GCS));
            }
            click(&find(&ui, AccessibleRole::Button, ITEM));
            pump(600);
            assert_eq!(gcs.take().len(), calls, "{reason}");
            keys(&ui, "Escape");
            pump(600);
        }
    });
}

#[test]
fn a_remote_library_greys_out_every_change_of_a_design() {
    on_ui_thread(|| {
        let ui = header("Old");
        let calls = renames(&ui);
        let library = ui.global::<LibraryModel>();
        let deletes = Calls::<()>::default();
        let sink = deletes.sink();
        library.on_delete_diagram(move || sink(()));
        let edits = Calls::<()>::default();
        let sink = edits.sink();
        library.on_open_metadata_editor(move || sink(()));
        let remote = ui.global::<RemoteWorkerModel>();
        let edit = "Switch to the local library to edit a design.";
        let delete = "Switch to the local library to delete a design.";
        let state = |label: &str| {
            let button = find(&ui, AccessibleRole::Button, label);
            (
                button.accessible_enabled(),
                button.accessible_description().map(String::from),
            )
        };
        let off = |reason: &str| (Some(false), Some(reason.to_owned()));

        remote.set_library_is_remote(true);
        pump(0);
        for label in ["Rename This Design", "Correct the Shape"] {
            assert_eq!(state(label), off(edit), "{label}");
            click(&find(&ui, AccessibleRole::Button, label));
        }
        assert_eq!(library.get_renaming_id(), -1);
        assert!(!exists(&ui, "Cancel the Shape Change"));
        click(&find(&ui, AccessibleRole::Button, "More Actions"));
        assert_eq!(state("Edit Metadata"), off(edit));
        assert_eq!(state("Delete This Design"), off(delete));
        assert_eq!(state("Build This Design").0, Some(true));
        click(&find(&ui, AccessibleRole::Button, "Edit Metadata"));
        click(&find(&ui, AccessibleRole::Button, "Delete This Design"));
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
        assert_eq!(deletes.take(), [] as [(); 0]);
        assert_eq!(edits.take(), [] as [(); 0]);

        remote.set_library_is_remote(false);
        pump(0);
        assert_eq!(state("Edit Metadata").0, Some(true));
        assert_eq!(state("Delete This Design").0, Some(true));
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(
            state("Rename This Design"),
            (
                Some(true),
                Some("Change the title of this design.".to_owned())
            )
        );
        assert_eq!(state("Correct the Shape").0, Some(true));

        // While the metadata dialog's row is being read, only that entry is off.
        library.set_metadata_editor_opening(true);
        click(&find(&ui, AccessibleRole::Button, "More Actions"));
        assert_eq!(state("Edit Metadata").0, Some(false));
        assert_eq!(state("Delete This Design").0, Some(true));
    });
}
