//! The small controls of the planner and the photo windows.

mod states;

use super::command_bar::point_away;
use crate::wrapping::wraps_at_words;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, ImportSlot, MarkToolsUnit, NoteTextUnit, ParamEditRow,
    PhotoFilesRowUnit, RigPickerUnit, RoughPlanModel, RoughPlanResult, SaveNameRowUnit,
    SectionHeaderUnit, SelectRowUnit, StepButtonsUnit, StepStripUnit, WizardMarkToolsUnit, ZoneEditorUnit,
    ZoneListRow, click, exists, find, focus_path, holds_focus, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

const NOT_SAVED: &str = "New rig, not saved yet";

/// While a job runs the marking pills are greyed, say why and take no press; the zoom goes on.
#[test]
fn the_marking_tools_are_off_while_a_job_runs() {
    const WAIT: &str = "The marking step is still running.";
    on_ui_thread(|| {
        let ui = MarkToolsUnit::new().expect("the unit is built");
        ui.set_wait(WAIT.into());
        let (asked, undone, cleared) = (
            Calls::<i32>::default(),
            Calls::<()>::default(),
            Calls::<()>::default(),
        );
        ui.on_mode_changed(asked.sink());
        let sink = undone.sink();
        ui.on_undone(move || sink(()));
        let sink = cleared.sink();
        ui.on_cleared(move || sink(()));
        ui.set_busy(true);
        pump(0);

        for label in ["Undo Click", "Clear", "Point", "Line", "Polygon", "Outline"] {
            let pill = find(&ui, AccessibleRole::Button, label);
            assert_eq!(pill.accessible_enabled(), Some(false), "{label}");
            assert_eq!(
                pill.accessible_description().unwrap_or_default().as_str(),
                WAIT,
                "{label}"
            );
            click(&pill);
            pump(600);
            pill.invoke_accessible_default_action();
        }
        click(&find(&ui, AccessibleRole::Button, "2x"));
        assert_eq!(ui.get_zoom(), 2);
        assert_eq!(asked.take(), [] as [i32; 0]);
        assert_eq!(undone.take(), [] as [(); 0]);
        assert_eq!(cleared.take(), [] as [(); 0]);

        ui.set_busy(false);
        pump(600);
        let undo = find(&ui, AccessibleRole::Button, "Undo Click");
        assert_eq!(undo.accessible_enabled(), Some(true));
        assert_eq!(
            undo.accessible_description().unwrap_or_default().as_str(),
            "Take back the last click of the chosen tool in this view."
        );
        click(&undo);
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Clear"));
        assert_eq!(undone.take(), [()]);
        assert_eq!(cleared.take(), [()]);
    });
}

/// The row of `SelectRowUnit` whose label is `label`.
fn row(ui: &SelectRowUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::RadioButton, label)
}

fn described(element: &ElementHandle) -> String {
    element
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

/// A row is a radio button of its list for the keyboard and a screen reader.
#[test]
fn a_photo_row_is_chosen_with_tab_and_space() {
    on_ui_thread(|| {
        let ui = SelectRowUnit::new().expect("the unit is built");
        let picked = Calls::<i32>::default();
        ui.on_picked(picked.sink());
        pump(0);
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert!(holds_focus(&ui, "SelectRowUnit::second"));
        assert_eq!(picked.take(), [1]);

        ui.set_chosen(1);
        pump(0);
        let labels = ["View 1, no photo", "View 2, b.png", "View 3"];
        for (label, chosen) in labels.into_iter().zip([false, true, false]) {
            assert_eq!(row(&ui, label).accessible_checked(), Some(chosen), "{label}");
        }
        assert!(holds_focus(&ui, "SelectRowUnit::second"));
        assert_eq!(
            described(&row(&ui, "View 2, b.png")),
            "b.png. Show the photo of this view."
        );

        click(&row(&ui, "View 3"));
        pump(600);
        assert_eq!(picked.take(), [2]);
        assert!(holds_focus(&ui, "SelectRowUnit::third"));

        ui.set_second_enabled(false);
        pump(0);
        let second = row(&ui, "View 2, b.png");
        assert_eq!(second.accessible_enabled(), Some(false));
        assert_eq!(described(&second), "Load a rig first.");
        click(&second);
        pump(600);
        second.invoke_accessible_default_action();
        assert_eq!(picked.take(), [] as [i32; 0]);
        row(&ui, "View 1, no photo").invoke_accessible_default_action();
        assert_eq!(picked.take(), [0]);
    });
}

/// An empty second line changes neither label nor tooltip into a broken sentence.
#[test]
fn the_label_of_a_row_without_a_detail_has_no_comma() {
    on_ui_thread(|| {
        let ui = SelectRowUnit::new().expect("the unit is built");
        pump(0);
        let third = row(&ui, "View 3");
        assert_eq!(third.accessible_label().as_deref(), Some("View 3"));
        assert_eq!(described(&third), "Show the photo of this view.");
    });
}

/// A press of a tool pill reaches the callback with the pill's number.
#[test]
fn each_tool_pill_asks_for_its_own_tool_and_writes_nothing() {
    on_ui_thread(|| {
        let ui = MarkToolsUnit::new().expect("the unit is built");
        let asked = Calls::<i32>::default();
        ui.on_mode_changed(asked.sink());
        pump(0);
        for label in ["Point", "Line", "Polygon", "Outline"] {
            click(&find(&ui, AccessibleRole::Button, label));
            pump(600);
        }
        assert_eq!(asked.take(), [0, 1, 2, 3]);
        for _ in 0..8 {
            if holds_focus(&ui, "MarkTools::line-tool") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, "MarkTools::line-tool"));
        keys(&ui, "Space");
        assert_eq!(asked.take(), [1]);
    });
}

const NAME_ROW_HINT: &str = "Save the layouts under this name. Enter does the same.";

/// The name row of a save over `results` layouts, with a count of its `confirm_save` calls.
fn name_row(results: usize) -> (SaveNameRowUnit, Calls<()>) {
    let ui = SaveNameRowUnit::new().expect("the unit is built");
    let model = ui.global::<RoughPlanModel>();
    model.set_results(list(vec![RoughPlanResult::default(); results]));
    let calls = Calls::<()>::default();
    let sink = calls.sink();
    model.on_confirm_save(move || sink(()));
    pump(0);
    (ui, calls)
}

fn save_state(ui: &SaveNameRowUnit) -> (Option<bool>, String) {
    let button = find(ui, AccessibleRole::Button, "Save");
    let text = button
        .accessible_description()
        .map_or_default(|text| text.to_string());
    (button.accessible_enabled(), text)
}

#[test]
fn the_save_buttons_wait_for_a_running_save() {
    on_ui_thread(|| {
        let (ui, calls) = name_row(1);
        let model = ui.global::<RoughPlanModel>();
        let saving_text = "Wait for the save to finish.";
        let running_text = "Wait for the plan to finish: saving reads the layouts it is producing.";
        let rows = [
            (false, false, true, NAME_ROW_HINT),
            (true, false, false, saving_text),
            (false, true, false, running_text),
            (true, true, false, saving_text),
        ];
        for (index, (saving, running, enabled, text)) in rows.into_iter().enumerate() {
            model.set_saving(saving);
            model.set_running(running);
            pump(600);
            assert_eq!(save_state(&ui), (Some(enabled), text.to_string()));
            if index < 2 {
                press(&ui, "Save");
            }
        }
        assert_eq!(calls.take().len(), 1);

        model.set_saving(false);
        model.set_running(false);
        model.set_confirm_overwrite_open(true);
        pump(600);
        assert_eq!(save_state(&ui).0, Some(false));
    });
}

#[test]
fn the_name_row_counts_the_stars_and_greys_save_without_one() {
    on_ui_thread(|| {
        let (ui, calls) = name_row(3);
        let model = ui.global::<RoughPlanModel>();
        let no_star = "Star at least one layout first.";
        let rows = [
            (true, 2, "Save 2 starred layouts", true, NAME_ROW_HINT),
            (true, 1, "Save 1 starred layout", true, NAME_ROW_HINT),
            (true, 0, "Save 0 starred layouts", false, no_star),
            (false, 0, "Save all 3 layouts", true, NAME_ROW_HINT),
        ];
        for (selected_only, kept, title, enabled, text) in rows {
            model.set_save_selected_only(selected_only);
            model.set_keep_count(kept);
            pump(600);
            assert!(exists(&ui, title), "{title}");
            assert_eq!(save_state(&ui), (Some(enabled), text.to_string()), "{title}");
            if !enabled {
                assert_eq!(calls.take(), [] as [(); 0]);
                click(&find(&ui, AccessibleRole::TextInput, "Plan Name"));
                keys(&ui, "Return");
                assert_eq!(calls.take().len(), 1, "Rust answers Enter");
            }
        }
    });
}

fn unit(names: &[&str], editing: bool, index: i32, busy: bool) -> RigPickerUnit {
    let ui = RigPickerUnit::new().expect("the unit is built");
    let names: Vec<SharedString> = names.iter().map(|&name| name.into()).collect();
    ui.set_names(ModelRc::new(VecModel::from(names)));
    ui.set_editing(editing);
    ui.set_index(index);
    ui.set_busy(busy);
    pump(0);
    ui
}

fn button(ui: &RigPickerUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

fn combo(ui: &RigPickerUnit) -> ElementHandle {
    find(ui, AccessibleRole::Combobox, "Camera Rig")
}

fn shown(element: &ElementHandle) -> String {
    element
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

fn list<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn texts(items: &[&str]) -> ModelRc<SharedString> {
    list(items.iter().map(|&item| item.into()).collect())
}

/// Presses the button `label` of a unit and lets a double click pass.
fn press<T: ComponentHandle>(ui: &T, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
    pump(600);
}

fn param(name: &str, value: &str) -> ParamEditRow {
    ParamEditRow {
        name: name.into(),
        hint: "What the number means.".into(),
        value: value.into(),
        locked: false,
    }
}

/// A zone editor with the base zone, one cylinder and the rows `params`.
fn zone_editor(params: Vec<ParamEditRow>) -> ZoneEditorUnit {
    let ui = ZoneEditorUnit::new().expect("the unit is built");
    let zone = |title: &str| ZoneListRow {
        title: title.into(),
        summary: "Numbers".into(),
        selected: false,
    };
    ui.set_zone_rows(list(vec![zone("Base Zone"), zone("Zone 1: Cylinder")]));
    ui.set_param_rows(list(params));
    ui.set_shape_names(texts(&["Half Space", "Slab"]));
    pump(0);
    ui
}

/// The calls of the header's `toggled` and of the button in its slot.
fn header_unit() -> (SectionHeaderUnit, Calls<()>, Calls<()>) {
    let ui = SectionHeaderUnit::new().expect("the unit is built");
    let toggled = Calls::<()>::default();
    let sink = toggled.sink();
    ui.on_toggled(move || sink(()));
    let slot = Calls::<()>::default();
    let sink = slot.sink();
    ui.on_slot(move || sink(()));
    pump(0);
    (ui, toggled, slot)
}

/// The keyboard, the name, the state and the description of a section header are on one
/// element, and every way of pressing it toggles once.
#[test]
fn a_focused_section_header_is_the_button_it_draws() {
    on_ui_thread(|| {
        let (ui, toggled, _slot) = header_unit();
        keys(&ui, "Tab");
        let path = focus_path(&ui);
        let place = |id: &str| path.iter().position(|name| name == id);
        let head = place("SectionHeader::head");
        let header = place("SectionHeaderUnit::header");
        assert!(head.is_some() && head < header, "{path:?}");

        let button = || find(&ui, AccessibleRole::Button, "INSPECTOR");
        assert_eq!(button().accessible_expanded(), Some(true));
        assert_eq!(
            button().accessible_description().as_deref(),
            Some("What the inspector holds.")
        );
        let plain = find(&ui, AccessibleRole::Button, "PLAIN");
        assert_eq!(
            plain.accessible_description().as_deref(),
            Some("Click to show or hide this section.")
        );

        for (key, calls) in [("Space", 1), ("Return", 1), ("A", 0)] {
            keys(&ui, key);
            assert_eq!(toggled.take().len(), calls, "{key}");
        }
        click(&button());
        pump(600);
        assert_eq!(toggled.take().len(), 1, "click");
        button().invoke_accessible_default_action();
        assert_eq!(toggled.take().len(), 1, "default action");

        ui.set_collapsed(true);
        pump(0);
        assert_eq!(button().accessible_expanded(), Some(false));
    });
}

/// A button in the slot is a control of its own: a click and the keys reach it, not the header.
#[test]
fn the_slot_of_a_header_keeps_its_own_clicks() {
    on_ui_thread(|| {
        let (ui, toggled, slot) = header_unit();
        press(&ui, "Slot");
        point_away(&ui);
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(slot.take().len(), 2);
        assert_eq!(toggled.take(), [] as [(); 0]);
    });
}

/// The strip, the last row, the marking tools and the files of a view report every press.
#[test]
fn the_moved_parts_of_the_window_forward_every_press() {
    on_ui_thread(|| {
        let ui = StepStripUnit::new().expect("the unit is built");
        ui.set_titles(texts(&["Checklist", "Photos", "Calibration"]));
        ui.set_step_ok(list(vec![true, true, true]));
        let went = Calls::default();
        ui.on_go(went.sink());
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        ui.on_cancel(move || sink(()));
        pump(0);
        press(&ui, "3 Calibration");
        assert_eq!(went.take(), [2]);
        assert!(!exists(&ui, "Cancel"));
        ui.set_busy(true);
        pump(0);
        press(&ui, "Cancel");
        assert_eq!(cancelled.take(), [()]);

        let ui = StepButtonsUnit::new().expect("the unit is built");
        ui.set_step(1);
        ui.set_step_ok(list(vec![true; 8]));
        let pressed = Calls::<&str>::default();
        let sink = pressed.sink();
        ui.on_back(move || sink("back"));
        let sink = pressed.sink();
        ui.on_next(move || sink("next"));
        pump(0);
        press(&ui, "Back");
        press(&ui, "Next");
        assert_eq!(pressed.take(), ["back", "next"]);

        let ui = WizardMarkToolsUnit::new().expect("the unit is built");
        let pressed = Calls::<&str>::default();
        let sink = pressed.sink();
        ui.on_undo(move || sink("undo"));
        let sink = pressed.sink();
        ui.on_clear(move || sink("clear"));
        press(&ui, "Marking Off");
        assert!(ui.get_mark_mode());
        assert!(exists(&ui, "Marking On"));
        press(&ui, "Undo Point");
        press(&ui, "Clear Marks");
        assert_eq!(pressed.take(), ["undo", "clear"]);

        let ui = PhotoFilesRowUnit::new().expect("the unit is built");
        let loaded = Calls::default();
        ui.on_load(loaded.sink());
        let cleared = Calls::<()>::default();
        let sink = cleared.sink();
        ui.on_clear(move || sink(()));
        pump(0);
        for label in ["Stone", "White", "Dark", "2nd Exposure", "Clear"] {
            press(&ui, label);
        }
        assert_eq!(loaded.take(), [0, 1, 2, 3]);
        assert_eq!(cleared.take(), [()]);
    });
}

/// Each pill says what a second press does; the frames of one kind have their own button.
#[test]
fn the_pills_say_what_a_second_press_does() {
    on_ui_thread(|| {
        let ui = PhotoFilesRowUnit::new().expect("the unit is built");
        let kinds = Calls::default();
        ui.on_clear_frames(kinds.sink());
        let cleared = Calls::<()>::default();
        let sink = cleared.sink();
        ui.on_clear(move || sink(()));
        let hint = |label: &str| {
            find(&ui, AccessibleRole::Button, label)
                .accessible_description()
                .map_or_default(|text| text.to_string())
        };
        let show = |slot: ImportSlot| {
            ui.set_slot(slot);
            pump(0);
        };

        show(ImportSlot::default());
        assert_eq!(hint("White"), "Load a white frame (empty rig, backlight on).");
        assert!(!exists(&ui, "Clear White"));
        assert!(!exists(&ui, "Clear Dark"));

        show(ImportSlot {
            white: "a.png".into(),
            white_count: 1,
            ..ImportSlot::default()
        });
        assert_eq!(
            hint("White"),
            "a.png. Press again to add another white frame; the frames are averaged."
        );
        assert!(exists(&ui, "Clear White"));
        assert!(!exists(&ui, "Clear Dark"));

        show(ImportSlot {
            white: "a.png, b.png".into(),
            white_count: 2,
            dark: "d.png".into(),
            dark_count: 1,
            ..ImportSlot::default()
        });
        assert_eq!(
            hint("White (2)"),
            "a.png, b.png. Press again to add another white frame; the frames are averaged."
        );
        assert_eq!(
            hint("Dark"),
            "d.png. Press again to add another dark frame; the frames are averaged."
        );
        assert_eq!(hint("Clear"), "Forget all files of this view.");
        press(&ui, "Clear White");
        press(&ui, "Clear Dark");
        press(&ui, "Clear");
        assert_eq!(kinds.take(), [1, 2]);
        assert_eq!(cleared.take(), [()]);

        ui.set_busy(true);
        pump(0);
        for label in [
            "Stone",
            "White (2)",
            "Dark",
            "2nd Exposure",
            "Clear",
            "Clear White",
            "Clear Dark",
        ] {
            let pill = find(&ui, AccessibleRole::Button, label);
            assert_eq!(pill.accessible_enabled(), Some(false), "{label}");
        }
        ui.set_busy(false);

        show(ImportSlot {
            stone: "s.png".into(),
            second: "t.png".into(),
            ..ImportSlot::default()
        });
        assert_eq!(hint("Stone"), "s.png. Press again to choose another file.");
        assert_eq!(
            hint("2nd Exposure"),
            "t.png. Press again to choose another file."
        );
    });
}

/// The zone editor reports every press, and its two fields write their properties.
#[test]
fn the_zone_editor_forwards_every_press() {
    on_ui_thread(|| {
        let ui = zone_editor(vec![param("outer radius", "3")]);
        let calls = Calls::<String>::default();
        let sink = calls.sink();
        ui.on_select_zone(move |i| sink(format!("select {i}")));
        let sink = calls.sink();
        ui.on_remove_zone(move |i| sink(format!("remove {i}")));
        let sink = calls.sink();
        ui.on_undo_zone_edit(move || sink("undo".to_owned()));
        let sink = calls.sink();
        ui.on_add_zone(move |k| sink(format!("add {k}")));
        let sink = calls.sink();
        ui.on_toggle_lock(move |r| sink(format!("lock {r}")));
        let sink = calls.sink();
        ui.on_typed_committed(move || sink("committed".to_owned()));

        click(&find(&ui, AccessibleRole::RadioButton, "Zone 1: Cylinder, Numbers"));
        pump(600);
        for label in ["Remove", "Undo Zone Edit", "Half Space", "Slab", "Lock"] {
            press(&ui, label);
        }
        assert_eq!(
            calls.take(),
            ["select 1", "remove 1", "undo", "add 0", "add 1", "lock 0"]
        );

        for (label, typed) in [("Softness (mm)", "2"), ("Refinement Iterations", "7")] {
            click(&find(&ui, AccessibleRole::TextInput, label));
            type_text(&ui, typed);
            keys(&ui, "Return");
            pump(600);
            assert_eq!(calls.take(), ["committed"], "{label}");
        }
        assert_eq!(ui.get_softness_text().as_str(), "2");
        assert_eq!(ui.get_iterations_text().as_str(), "7");
    });
}

/// A parameter box commits on Enter and on leaving, once per entry, and keeps the keyboard
/// after Enter.
#[test]
fn enter_and_leaving_a_zone_number_commit_and_keep_the_keyboard() {
    on_ui_thread(|| {
        let ui = zone_editor(vec![param("inner radius", ""), param("outer radius", "")]);
        let edited = Calls::default();
        let sink = edited.sink();
        let rows = ui.get_param_rows();
        ui.on_param_edited(move |row, text| {
            let at = usize::try_from(row).expect("a row");
            let mut entry = rows.row_data(at).expect("the row");
            entry.value = text.clone();
            rows.set_row_data(at, entry);
            sink((row, text.to_string()));
        });
        let committed = Calls::<()>::default();
        let sink = committed.sink();
        ui.on_typed_committed(move || sink(()));
        let locked = Calls::default();
        ui.on_toggle_lock(locked.sink());

        click(&find(&ui, AccessibleRole::TextInput, "inner radius"));
        type_text(&ui, "6");
        assert_eq!(edited.take(), [(0, "6".to_owned())]);
        keys(&ui, "Return");
        pump(0);
        assert_eq!(committed.take(), [()]);
        type_text(&ui, "1");
        assert_eq!(edited.take(), [(0, "61".to_owned())]);

        keys(&ui, "Tab");
        pump(0);
        assert_eq!(committed.take(), [()]);
        keys(&ui, "Space");
        assert_eq!(locked.take(), [0]);

        keys(&ui, "Tab");
        type_text(&ui, "7");
        assert_eq!(edited.take(), [(1, "7".to_owned())]);
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(committed.take(), [()]);

        ui.set_busy(true);
        pump(0);
        for label in ["inner radius", "outer radius"] {
            let field = find(&ui, AccessibleRole::TextInput, label);
            assert_eq!(field.accessible_enabled(), Some(false), "{label}");
        }
    });
}

/// A note has the color of its level, and a long one keeps all its lines.
#[test]
fn a_note_has_the_color_of_its_level() {
    on_ui_thread(|| {
        let ui = NoteTextUnit::new().expect("the unit is built");
        for (level, ink) in [
            (3, ui.get_danger()),
            (2, ui.get_amber()),
            (1, ui.get_success()),
            (0, ui.get_secondary()),
            (7, ui.get_secondary()),
        ] {
            ui.set_level(level);
            pump(0);
            assert_eq!(ui.get_ink(), ink, "level {level}");
        }

        let one_line = ui.get_note_height();
        // The test font breaks a text only at its line breaks: several lines show that the note
        // grows with them, the source that it wraps at its words.
        ui.set_text("This stone cannot be worked on:\nits design is gone.".into());
        pump(0);
        assert!(ui.get_note_height() >= 2.0 * one_line, "{one_line}");
        assert!(wraps_at_words(
            "ui/components/rough_planner/fields.slint",
            "level_note"
        ));
    });
}

/// The picker shows the rig its owner names, or says that the rig is not stored; the buttons
/// follow what can be done.
#[test]
fn the_picker_shows_the_rig_or_says_that_it_is_not_stored() {
    on_ui_thread(|| {
        let both: &[&str] = &["Rig 1", "Rig 2"];
        for (names, index, busy, said, delete, pick) in [
            (both, 0, false, false, true, true),
            (both, -1, false, true, false, true),
            (both, 1, true, false, false, false),
            (&[][..], -1, false, true, false, false),
        ] {
            let ui = unit(names, true, index, busy);
            let case = format!("{names:?} {index} {busy}");
            assert_eq!(exists(&ui, NOT_SAVED), said, "{case}");
            let delete_rig = button(&ui, "Delete Rig");
            assert_eq!(delete_rig.accessible_enabled(), Some(delete), "{case}");
            assert_eq!(combo(&ui).accessible_enabled(), Some(pick), "{case}");
            assert_eq!(
                button(&ui, "New Rig").accessible_enabled(),
                Some(!busy),
                "{case}"
            );
            let described = if busy {
                "Wait for the calibration to finish."
            } else if index < 0 {
                "Pick a stored rig first."
            } else {
                "Remove the picked rig from the stored rigs."
            };
            assert_eq!(
                delete_rig.accessible_description().as_deref(),
                Some(described),
                "{case}"
            );
            if index == 0 {
                assert_eq!(shown(&combo(&ui)), "Rig 1");
            }
        }

        let ui = unit(both, false, -1, false);
        assert!(!exists(&ui, NOT_SAVED));
        assert!(!exists(&ui, "Delete Rig"));
        assert!(!exists(&ui, "New Rig"));

        let ui = unit(both, true, 0, false);
        let new_rigs = Calls::<()>::default();
        let sink = new_rigs.sink();
        ui.on_new_rig(move || sink(()));
        let deleted = Calls::<()>::default();
        let sink = deleted.sink();
        ui.on_delete_rig(move || sink(()));
        click(&button(&ui, "New Rig"));
        pump(600);
        click(&button(&ui, "Delete Rig"));
        assert_eq!(new_rigs.take(), [()]);
        assert_eq!(deleted.take(), [()]);

        // The model keeps the first rig: the pick is reported and the list shows it again.
        let ui = unit(both, true, 0, false);
        let picked = Calls::default();
        ui.on_picked(picked.sink());
        keys(&ui, "Tab");
        keys(&ui, "Down");
        pump(0);
        assert_eq!(picked.take(), [1]);
        assert_eq!(shown(&combo(&ui)), "Rig 1");
    });
}
