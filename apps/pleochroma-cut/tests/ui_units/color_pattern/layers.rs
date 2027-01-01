//! Tests of the layer controls of the Color Pattern window.

use std::rc::Rc;

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ColorPatternModel, ElementHandle, PatternLayersUnit, PatternSliderUnit,
    PatternUi, PatternZoneRow, click, click_at, exists, find, holds_focus, keys, on_ui_thread,
    pump, type_text,
};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, SharedString, VecModel};

use crate::keyboard_step::answer_steps;

mod shape;

/// What the stand-in does with a `move_layer`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Moves {
    /// The list stays.
    No,
    /// The row of the layer is taken out and put in again, so its card is made anew.
    Recreate,
    /// The row it changes places with is moved, so the card of the layer is kept.
    Keep,
}

fn zone(id: i32, title: &str, name: &str, selected: bool) -> PatternZoneRow {
    PatternZoneRow {
        id,
        title: title.into(),
        name: name.into(),
        selected,
        is_base: id == 0,
        shape_icon: -1,
        ..PatternZoneRow::default()
    }
}

/// The layer list with A (selected), B, C and the base. Every layer callback is logged and the
/// rename is answered as Rust does.
fn layers() -> (PatternLayersUnit, Calls<String>) {
    let (ui, calls, _) = layers_with(Moves::No);
    (ui, calls)
}

/// [`layers`] with the list, and a stand-in that plays a move as `moves` says.
fn layers_with(
    moves: Moves,
) -> (
    PatternLayersUnit,
    Calls<String>,
    Rc<VecModel<PatternZoneRow>>,
) {
    let ui = PatternLayersUnit::new().expect("the unit is built");
    let calls = Calls::<String>::default();
    let list = Rc::new(VecModel::from(vec![
        zone(3, "Zone 3", "A", true),
        zone(2, "Zone 2", "B", false),
        zone(1, "Zone 1", "C", false),
        zone(0, "Base", "Base", false),
    ]));
    let model = ui.global::<ColorPatternModel>();
    model.set_zone_rows(ModelRc::from(Rc::clone(&list)));

    answer_steps(&ui);
    let log = calls.sink();
    model.on_select_layer(move |id| log(format!("select_layer {id}")));
    let log = calls.sink();
    model.on_add_zone(move |shape| log(format!("add_zone {shape}")));
    let log = calls.sink();
    model.on_duplicate_layer(move |id| log(format!("duplicate_layer {id}")));
    let log = calls.sink();
    model.on_delete_layer(move |id| log(format!("delete_layer {id}")));
    let (log, held) = (calls.sink(), Rc::clone(&list));
    model.on_move_layer(move |id, delta| {
        log(format!("move_layer {id} {delta}"));
        let Some(at) = row_of(&held, id) else {
            return;
        };
        let Some(other) = at.checked_add_signed(if delta < 0 { -1 } else { 1 }) else {
            return;
        };
        match moves {
            Moves::No => {}
            Moves::Recreate => {
                let row = held.remove(at);
                held.insert(other, row);
            }
            Moves::Keep => {
                let row = held.remove(other);
                held.insert(at, row);
            }
        }
    });
    let log = calls.sink();
    model.on_reorder_layer(move |id, to| log(format!("reorder_layer {id} {to}")));
    let log = calls.sink();
    model.on_toggle_layer(move |id| log(format!("toggle_layer {id}")));
    let (log, weak) = (calls.sink(), ui.as_weak());
    let names = Rc::clone(&list);
    model.on_start_rename(move |id| {
        log(format!("start_rename {id}"));
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let name = row_of(&names, id)
            .and_then(|at| names.row_data(at))
            .map_or_default(|row| row.name);
        let model = ui.global::<ColorPatternModel>();
        model.set_rename_text(name);
        model.set_rename_id(id);
    });
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_commit_rename(move || {
        log("commit_rename".to_owned());
        if let Some(ui) = weak.upgrade() {
            ui.global::<ColorPatternModel>().set_rename_id(-1);
        }
    });
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_cancel_rename(move || {
        log("cancel_rename".to_owned());
        if let Some(ui) = weak.upgrade() {
            ui.global::<ColorPatternModel>().set_rename_id(-1);
        }
    });
    pump(0);
    (ui, calls, list)
}

/// The list row of the layer `id`.
fn row_of(list: &VecModel<PatternZoneRow>, id: i32) -> Option<usize> {
    (0..list.row_count()).find(|&at| list.row_data(at).is_some_and(|row| row.id == id))
}

fn ids(list: &VecModel<PatternZoneRow>) -> Vec<i32> {
    list.iter().map(|row| row.id).collect()
}

/// No card is selected, so every card is collapsed and in view.
fn collapse(list: &VecModel<PatternZoneRow>) {
    for at in 0..list.row_count() {
        if let Some(mut row) = list.row_data(at) {
            row.selected = false;
            list.set_row_data(at, row);
        }
    }
    pump(0);
}

fn card(ui: &PatternLayersUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::RadioButton, label)
}

/// The point on the name of the card `label`.
fn name_of(ui: &PatternLayersUnit, label: &str) -> (f32, f32) {
    let at = card(ui, label).absolute_position();
    (at.x + 100.0, at.y + 18.0)
}

fn double_click(ui: &PatternLayersUnit, label: &str) {
    let (x, y) = name_of(ui, label);
    click_at(ui, x, y);
    pump(100);
    click_at(ui, x, y);
    pump(0);
}

/// The calls of the rename, without the selections around it.
fn renames(calls: &Calls<String>) -> Vec<String> {
    calls
        .take()
        .into_iter()
        .filter(|call| !call.starts_with("select_layer"))
        .collect()
}

#[test]
fn the_layer_name_field_reports_commits_and_cancels() {
    on_ui_thread(|| {
        let start = |typed: &str| {
            let (ui, calls) = layers();
            let behind = Calls::<String>::default();
            let sink = behind.sink();
            ui.on_window_key(move |text| sink(text.to_string()));
            double_click(&ui, "Zone 2: B");
            assert_eq!(
                calls.take().last().map(String::as_str),
                Some("start_rename 2")
            );
            if !typed.is_empty() {
                type_text(&ui, typed);
                assert_eq!(ui.global::<ColorPatternModel>().get_rename_text(), typed);
                assert_eq!(renames(&calls), [] as [String; 0]);
            }
            (ui, calls, behind)
        };

        for (chord, expected) in [("Return", "commit_rename"), ("Escape", "cancel_rename")] {
            let (ui, calls, behind) = start("Rim");
            keys(&ui, chord);
            assert_eq!(renames(&calls), [expected], "{chord}");
            assert_eq!(ui.global::<ColorPatternModel>().get_rename_text(), "Rim");
            assert!(holds_focus(&ui, "PatternLayerCard::press"), "{chord}");
            assert_eq!(behind.take(), [] as [String; 0], "{chord}");
            keys(&ui, "F2");
            assert_eq!(renames(&calls), ["start_rename 2"], "{chord}");
        }

        for (typed, expected) in [("Rim", "commit_rename"), ("", "cancel_rename")] {
            let (ui, calls, _behind) = start(typed);
            let (x, y) = name_of(&ui, "Zone 1: C");
            click_at(&ui, x, y);
            pump(0);
            assert_eq!(renames(&calls), [expected], "{typed:?}");
            keys(&ui, "F2");
            assert_eq!(renames(&calls), ["start_rename 1"], "{typed:?}");
        }
    });
}

/// Fails when a card that is built again during a rename shows the old name.
#[test]
fn a_card_built_again_keeps_the_typed_name() {
    on_ui_thread(|| {
        let (ui, _calls, list) = layers_with(Moves::No);
        double_click(&ui, "Zone 2: B");
        type_text(&ui, "Rim");
        let at = row_of(&list, 2).expect("the card");
        let row = list.remove(at);
        list.insert(at, row);
        pump(0);
        let field = find(&ui, AccessibleRole::TextInput, "Layer Name");
        assert_eq!(field.accessible_value().as_deref(), Some("Rim"));
    });
}

/// The elements with `label` and the button role, from the top.
fn buttons(ui: &PatternLayersUnit, label: &str) -> Vec<ElementHandle> {
    let mut found: Vec<_> = ElementHandle::find_by_accessible_label(ui, label)
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .collect();
    found.sort_by(|a, b| a.absolute_position().y.total_cmp(&b.absolute_position().y));
    found
}

#[test]
fn every_layer_callback_names_the_layer() {
    on_ui_thread(|| {
        let (ui, calls) = layers();
        click(&card(&ui, "Zone 2: B"));
        assert_eq!(calls.take(), ["select_layer 2"]);
        pump(600);
        click(&buttons(&ui, "Hide layer")[1]);
        assert_eq!(calls.take(), ["toggle_layer 2"]);
        for _ in 0..3 {
            keys(&ui, "Tab");
        }
        keys(&ui, "Space");
        assert_eq!(calls.take(), ["select_layer 1"]);

        let (ui, calls) = layers();
        let from = grip(&ui, "Zone 3: A");
        press(&ui, from);
        move_to(&ui, (from.0, from.1 + 60.0));
        release(&ui, (from.0, from.1 + 60.0));
        assert_eq!(calls.take(), ["reorder_layer 3 1"]);

        let grips = ElementHandle::find_by_element_id(&ui, "PatternLayerCard::grip_touch").count();
        assert_eq!(grips, 3, "the base has no grip");
        assert_eq!(buttons(&ui, "Hide layer").len(), 3, "and no eye");
        assert!(exists(&ui, "Base layer, locked"));
    });
}

/// The point on the grip of the card `label`.
fn grip(ui: &PatternLayersUnit, label: &str) -> (f32, f32) {
    let at = card(ui, label).absolute_position();
    (at.x + 14.0, at.y + 26.0)
}

fn send(ui: &PatternLayersUnit, event: WindowEvent) {
    ui.window().dispatch_event(event);
    pump(0);
}

fn press(ui: &PatternLayersUnit, (x, y): (f32, f32)) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    send(ui, WindowEvent::PointerMoved { position });
    send(ui, WindowEvent::PointerPressed { position, button });
}

fn move_to(ui: &PatternLayersUnit, (x, y): (f32, f32)) {
    let position = LogicalPosition::new(x, y);
    send(ui, WindowEvent::PointerMoved { position });
}

fn release(ui: &PatternLayersUnit, (x, y): (f32, f32)) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    send(ui, WindowEvent::PointerReleased { position, button });
}

#[test]
fn a_drag_moves_the_layer_that_was_grabbed() {
    on_ui_thread(|| {
        for row in 1..=8 {
            let (ui, calls, list) = layers_with(Moves::No);
            let from = grip(&ui, "Zone 3: A");
            let at = |dy: f32| (from.0, from.1 + dy);
            let mut end = at(0.0);
            press(&ui, from);
            match row {
                1 | 8 => {
                    end = at(60.0);
                    move_to(&ui, end);
                }
                3 => {
                    move_to(&ui, at(60.0));
                    move_to(&ui, end);
                }
                4 => {
                    end = at(600.0);
                    move_to(&ui, end);
                }
                5 => {
                    move_to(&ui, at(60.0));
                    list.insert(0, zone(4, "Zone 4", "X", false));
                    pump(0);
                    let _ = exists(&ui, "Color");
                    pump(0);
                    end = at(120.0);
                    move_to(&ui, end);
                }
                6 => {
                    end = at(60.0);
                    move_to(&ui, end);
                    let _ = list.remove(0);
                    ui.global::<ColorPatternModel>().set_drag_id(-1);
                    pump(0);
                }
                7 => {
                    let taken = list.remove(0);
                    list.insert(1, taken);
                    pump(0);
                    let _ = exists(&ui, "Color");
                    pump(0);
                }
                // Row 2 releases where it pressed.
                _ => {}
            }
            if row <= 5 {
                assert!(!exists(&ui, "Color"), "row {row}: every card is collapsed");
            }
            if row == 8 {
                send(&ui, WindowEvent::PointerExited);
            } else {
                release(&ui, end);
            }
            let expected: &[&str] = match row {
                1 => &["reorder_layer 3 1"],
                4 | 5 => &["reorder_layer 3 2"],
                _ => &[],
            };
            assert_eq!(calls.take(), expected, "row {row}");
            assert_eq!(ui.global::<ColorPatternModel>().get_drag_id(), -1, "row {row}");
            if row != 6 {
                assert!(exists(&ui, "Color"), "row {row}: the selected card shows its body");
            }
        }
    });
}

#[test]
fn alt_up_moves_the_card_that_has_the_keyboard() {
    on_ui_thread(|| {
        for moves in [Moves::Recreate, Moves::Keep] {
            let (ui, calls, list) = layers_with(moves);
            collapse(&list);
            let behind = Calls::<SharedString>::default();
            ui.on_window_key(behind.sink());
            let settle = || {
                pump(0);
                let _ = exists(&ui, "Color");
                pump(0);
            };
            click(&card(&ui, "Zone 1: C"));
            calls.clear();
            let moved = ui.global::<PatternUi>();
            for (chord, expected, order) in [
                ("Alt+Up", Some("move_layer 1 -1"), [3, 1, 2, 0]),
                ("Alt+Up", Some("move_layer 1 -1"), [1, 3, 2, 0]),
                ("Alt+Up", None, [1, 3, 2, 0]),
                ("Alt+Down", Some("move_layer 1 1"), [3, 1, 2, 0]),
            ] {
                keys(&ui, chord);
                settle();
                assert_eq!(calls.take(), expected.into_iter().collect::<Vec<_>>(), "{chord}");
                assert_eq!(ids(&list), order, "{chord}");
                assert_eq!(moved.get_moved_id(), -1, "{chord}");
            }
            keys(&ui, "F2");
            assert_eq!(calls.take(), ["start_rename 1"], "C keeps the keyboard");
            keys(&ui, "Escape");
            settle();
            calls.clear();

            for (label, chords) in [
                ("Zone 2: B", &["Alt+Down"][..]),
                ("Base: Base", &["Alt+Up", "Alt+Down"][..]),
            ] {
                pump(600);
                click(&card(&ui, label));
                calls.clear();
                for chord in chords {
                    keys(&ui, chord);
                    settle();
                    assert_eq!(calls.take(), [] as [String; 0], "{label} {chord}");
                    assert_eq!(ids(&list), [3, 1, 2, 0], "{label} {chord}");
                    assert_eq!(moved.get_moved_id(), -1, "{label} {chord}");
                }
            }
            assert_eq!(behind.take(), [] as [SharedString; 0]);
        }
    });
}

#[test]
fn the_card_answers_its_other_keys_and_the_pointer() {
    on_ui_thread(|| {
        let (ui, calls, list) = layers_with(Moves::No);
        collapse(&list);
        let behind = Calls::<SharedString>::default();
        ui.on_window_key(behind.sink());
        click(&card(&ui, "Zone 2: B"));
        calls.clear();
        for chord in ["Space", "Return"] {
            keys(&ui, chord);
            assert_eq!(calls.take(), ["select_layer 2"], "{chord}");
        }
        keys(&ui, "X");
        assert_eq!(behind.take().len(), 1, "another key reaches the window");
        keys(&ui, "F2");
        assert_eq!(calls.take(), ["start_rename 2"]);
        keys(&ui, "Escape");
        calls.clear();

        let at = card(&ui, "Zone 2: B").absolute_position();
        for (x, y) in [(3.0, 40.0), (100.0, 18.0)] {
            pump(600);
            click_at(&ui, at.x + x, at.y + y);
            assert_eq!(calls.take(), ["select_layer 2"], "({x}, {y})");
            assert!(holds_focus(&ui, "PatternLayerCard::press"), "({x}, {y})");
        }
        pump(600);
        double_click(&ui, "Zone 2: B");
        assert_eq!(calls.take().last().map(String::as_str), Some("start_rename 2"));
        keys(&ui, "Escape");
        calls.clear();

        pump(600);
        click(&buttons(&ui, "Hide layer")[1]);
        assert_eq!(calls.take(), ["toggle_layer 2"]);
        pump(600);
        click(&buttons(&ui, "Layer menu")[1]);
        assert_eq!(calls.take(), [] as [String; 0]);
        keys(&ui, "Escape");
        pump(0);

        pump(600);
        click_at(&ui, at.x + 100.0, at.y + 18.0);
        keys(&ui, "F2");
        calls.clear();
        pump(600);
        click(&find(&ui, AccessibleRole::TextInput, "Layer Name"));
        keys(&ui, "Alt+Up");
        keys(&ui, "F2");
        assert_eq!(calls.take(), [] as [String; 0]);
        assert!(
            !behind.take().iter().any(|key| key.as_str() == String::from(char::from(slint::platform::Key::UpArrow))),
            "Alt+Up stays in the card"
        );
        let before = ui.global::<ColorPatternModel>().get_rename_text();
        type_text(&ui, "q");
        assert_ne!(ui.global::<ColorPatternModel>().get_rename_text(), before);
        assert_eq!(card(&ui, "Zone 2: B").size().height.to_bits(), 52.0_f32.to_bits());
    });
}

#[test]
fn the_layer_menus_work_from_the_keyboard() {
    on_ui_thread(|| {
        let (ui, calls) = layers();
        ui.global::<ColorPatternModel>()
            .set_shape_options(ModelRc::new(VecModel::from(
                ["Half Space", "Slab", "Cylinder", "Prism", "Sector"]
                    .map(SharedString::from)
                    .to_vec(),
            )));
        pump(0);
        for _ in 0..12 {
            if holds_focus(&ui, "PatternLayers::add_button") {
                break;
            }
            keys(&ui, "Tab");
        }
        for chord in ["Space", "Down", "Down", "Return"] {
            keys(&ui, chord);
            pump(0);
        }
        assert_eq!(calls.take(), ["add_zone 2"]);
        assert!(!exists(&ui, "Slab"));
        keys(&ui, "Space");
        pump(0);
        assert!(exists(&ui, "Slab"), "Add has the keyboard again");
        keys(&ui, "Escape");
        pump(0);

        for chord in ["Tab", "Tab", "Tab", "Space", "Down", "Down", "Return"] {
            keys(&ui, chord);
            pump(0);
        }
        assert_eq!(calls.take(), ["move_layer 3 1"]);
        assert!(!exists(&ui, "Duplicate"));
        for chord in ["Space", "End", "Return"] {
            keys(&ui, chord);
            pump(0);
        }
        assert_eq!(calls.take(), ["delete_layer 3"]);
        assert!(!exists(&ui, "Duplicate"));
    });
}

const ENTRIES: [&str; 5] = ["Rename", "Duplicate", "Move Up", "Move Down", "Delete"];
const BASE_STAYS: &str =
    "The base layer fills everything the other layers do not cover. It stays last.";
const FULL: &str = "A pattern holds at most 4 zones besides the base.";

/// A collapsed list with the menu of the card in row `row` open.
fn menu_of(row: usize, full: bool) -> (PatternLayersUnit, Calls<String>, Rc<VecModel<PatternZoneRow>>) {
    let (ui, calls, list) = layers_with(Moves::No);
    collapse(&list);
    if full {
        let model = ui.global::<ColorPatternModel>();
        model.set_can_add_zone(false);
        model.set_add_zone_hint(FULL.into());
    }
    click(&buttons(&ui, "Layer menu")[row]);
    pump(0);
    (ui, calls, list)
}

#[test]
fn the_entries_act_on_the_layer_the_menu_was_opened_for() {
    on_ui_thread(|| {
        let top = "This layer is at the top already.";
        let at_bottom = "Only the base is below this layer.";
        // The card's row, and per entry the reason it is off.
        let table: [(usize, bool, [Option<&str>; 5]); 5] = [
            (0, false, [None, None, Some(top), None, None]),
            (1, false, [None; 5]),
            (2, false, [None, None, None, Some(at_bottom), None]),
            (3, false, [None, Some(BASE_STAYS), Some(BASE_STAYS), Some(BASE_STAYS), Some(BASE_STAYS)]),
            (1, true, [None, Some(FULL), None, None, None]),
        ];
        for (row, full, reasons) in table {
            let id = [3, 2, 1, 0][row];
            for (at, (entry, reason)) in ENTRIES.into_iter().zip(reasons).enumerate() {
                let (ui, calls, _) = menu_of(row, full);
                let element = find(&ui, AccessibleRole::Button, entry);
                assert_eq!(element.accessible_enabled(), Some(reason.is_none()), "{row} {entry}");
                if let Some(reason) = reason {
                    assert_eq!(element.accessible_description().as_deref(), Some(reason), "{row} {entry}");
                }
                click(&element);
                pump(0);
                let expected = reason.is_none().then(|| {
                    [
                        format!("start_rename {id}"),
                        format!("duplicate_layer {id}"),
                        format!("move_layer {id} -1"),
                        format!("move_layer {id} 1"),
                        format!("delete_layer {id}"),
                    ][at]
                        .clone()
                });
                assert_eq!(calls.take(), expected.into_iter().collect::<Vec<_>>(), "{row} {entry}");
                assert_eq!(exists(&ui, "Duplicate"), reason.is_some(), "{row} {entry}: open");
            }
        }

        // The list changes while the menu is open: it still acts on its layer.
        let (ui, calls, list) = menu_of(1, false);
        list.insert(0, zone(4, "Zone 4", "X", false));
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Delete"));
        assert_eq!(calls.take(), ["delete_layer 2"]);
    });
}

#[test]
fn add_says_why_it_is_off() {
    on_ui_thread(|| {
        let shapes = ["Half Space", "Slab", "Cylinder", "Prism", "Sector"];
        let open = |can_add: bool| {
            let (ui, calls) = layers();
            let model = ui.global::<ColorPatternModel>();
            model.set_shape_options(ModelRc::new(VecModel::from(
                shapes.map(SharedString::from).to_vec(),
            )));
            model.set_can_add_zone(can_add);
            model.set_add_zone_hint(if can_add { "" } else { FULL }.into());
            pump(0);
            click(&find(&ui, AccessibleRole::Button, "Add"));
            pump(0);
            (ui, calls)
        };
        let (ui, _) = open(true);
        let add = find(&ui, AccessibleRole::Button, "Add");
        assert_eq!(
            add.accessible_description().as_deref(),
            Some("Add a layer of the shape you choose, on top of the others. It starts in the middle of the stone.")
        );
        for shape in shapes {
            assert!(exists(&ui, shape), "{shape}");
        }

        let (ui, _) = open(false);
        let add = find(&ui, AccessibleRole::Button, "Add");
        assert_eq!(add.accessible_enabled(), Some(false));
        assert_eq!(add.accessible_description().as_deref(), Some(FULL));
        assert!(!exists(&ui, "Sector"));

        for (shape, index) in [("Sector", 4), ("Half Space", 0)] {
            let (ui, calls) = open(true);
            click(&find(&ui, AccessibleRole::Button, shape));
            assert_eq!(calls.take(), [format!("add_zone {index}")]);
        }
    });
}

#[test]
fn a_layer_slider_follows_its_value_after_the_user_moved_it() {
    on_ui_thread(|| {
        let ui = PatternSliderUnit::new().expect("the unit is built");
        let moved = Calls::default();
        ui.on_moved(moved.sink());
        click(&find(&ui, AccessibleRole::Slider, "Rotation"));
        moved.clear();

        keys(&ui, "Right");
        keys(&ui, "Right");
        assert_eq!(moved.take(), [3.0_f32, 3.0]);

        ui.set_model_value(7.0);
        keys(&ui, "Right");
        keys(&ui, "Shift+Right");
        let asked: Vec<f32> = moved.take();
        assert_eq!(asked.len(), 2);
        assert!((asked[0] - 8.0).abs() < 1e-5, "{asked:?}");
        assert!((asked[1] - 7.1).abs() < 1e-5, "{asked:?}");

        ui.set_on(false);
        keys(&ui, "Right");
        assert_eq!(moved.take(), [] as [f32; 0]);

        ui.set_on(true);
        let slider = find(&ui, AccessibleRole::Slider, "Rotation");
        assert_eq!(slider.accessible_value().as_deref(), Some("7"));
        assert_eq!(
            slider.accessible_description().as_deref(),
            Some("Turns the layer.")
        );
    });
}
