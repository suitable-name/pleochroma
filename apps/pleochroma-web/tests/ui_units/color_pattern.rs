//! The layer sliders and the layer list of the Color Pattern dialog.

use std::{cell::RefCell, rc::Rc};

use pleochroma_ui_kit::rows::push_rows;
use pleochroma_web_ui_units::{
    AccessibleRole, Calls, ColorPatternModel, ElementHandle, KeyboardHolder, KeyboardModel,
    PatternParamRow, PatternUi, PatternZoneRow, WebLayersUnit, WebSliderUnit, click, exists, find,
    holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, VecModel,
    platform::{PointerEventButton, WindowEvent},
};

fn press_at<C: ComponentHandle>(ui: &C, x: f32, y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
    pump(0);
}

fn move_to<C: ComponentHandle>(ui: &C, x: f32, y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    pump(0);
}

fn release_at<C: ComponentHandle>(ui: &C, x: f32, y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
    pump(0);
}

fn click_point<C: ComponentHandle>(ui: &C, (x, y): (f32, f32)) {
    press_at(ui, x, y);
    release_at(ui, x, y);
}

// ---- the slider --------------------------------------------------------------------------------

fn param(value: f32) -> PatternParamRow {
    PatternParamRow {
        label: "Rotation".into(),
        value,
        min: 0.0,
        max: 10.0,
        step: 1.0,
        unit: "".into(),
        text: format!("{value}").into(),
        enabled: true,
        hint: "Turns the layer.".into(),
    }
}

fn set_params(ui: &WebSliderUnit, rows: &[PatternParamRow; 2]) {
    push_rows(&ui.get_rows(), rows.to_vec(), |new| ui.set_rows(new));
    pump(0);
}

fn assert_moves(log: &RefCell<Vec<(i32, f32)>>, expected: &[(i32, f32)]) {
    let got = std::mem::take(&mut *log.borrow_mut());
    assert_eq!(got.len(), expected.len(), "{got:?}");
    for ((index, value), (wanted_index, wanted)) in got.iter().zip(expected) {
        assert_eq!(index, wanted_index, "{got:?}");
        assert!((value - wanted).abs() < 1e-4, "{got:?}");
    }
}

#[test]
fn a_dragged_layer_slider_moves_step_by_step_and_follows_its_row() {
    on_ui_thread(|| {
        let ui = WebSliderUnit::new().expect("the unit is built");
        let start = ModelRc::new(VecModel::from(vec![param(2.0), param(4.0)]));
        ui.set_rows(start.clone());
        let log = Rc::new(RefCell::new(Vec::new()));
        let weak = ui.as_weak();
        let seen = Rc::clone(&log);
        ui.on_moved(move |index, value| {
            seen.borrow_mut().push((index, value));
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut rows: Vec<PatternParamRow> = ui.get_rows().iter().collect();
            if let Some(row) = usize::try_from(index).ok().and_then(|i| rows.get_mut(i)) {
                *row = param(value);
            }
            push_rows(&ui.get_rows(), rows, |new| ui.set_rows(new));
        });
        pump(0);

        // The thumb runs over 166 px from x 106, so one step is 16.6 px and the value 2
        // stands at x 146.2.
        press_at(&ui, 146.2, 14.0);
        for x in [162.8, 179.4, 196.0] {
            move_to(&ui, x, 14.0);
        }
        release_at(&ui, 196.0, 14.0);
        assert_moves(&log, &[(0, 3.0), (0, 4.0), (0, 5.0)]);
        let value = |row: usize| ui.get_rows().row_data(row).expect("a row").value;
        assert!((value(0) - 5.0).abs() < 1e-4);
        assert!((value(1) - 4.0).abs() < 1e-4);
        assert_eq!(ui.get_rows(), start);

        set_params(&ui, &[param(7.0), param(4.0)]);
        keys(&ui, "Right");
        assert_moves(&log, &[(0, 8.0)]);

        let disabled = PatternParamRow {
            enabled: false,
            ..param(7.0)
        };
        set_params(&ui, &[disabled, param(4.0)]);
        keys(&ui, "Right");
        assert_moves(&log, &[]);
    });
}

// ---- the layer list ------------------------------------------------------------------------

fn zone(id: i32, title: &str, name: &str) -> PatternZoneRow {
    PatternZoneRow {
        id,
        title: title.into(),
        name: name.into(),
        selected: id == 3,
        shape_icon: if id == 0 { -1 } else { 0 },
        is_base: id == 0,
        ..PatternZoneRow::default()
    }
}

fn zones() -> Vec<PatternZoneRow> {
    vec![
        zone(3, "Zone 3", "A"),
        zone(2, "Zone 2", "B"),
        zone(1, "Zone 1", "C"),
        zone(0, "Base", "Base"),
    ]
}

/// The unit of the layer list, its callback log and its rows. The unit answers the rename
/// callbacks as the app does.
fn layers(
    rows: Vec<PatternZoneRow>,
) -> (WebLayersUnit, Calls<String>, Rc<VecModel<PatternZoneRow>>) {
    let ui = WebLayersUnit::new().expect("the unit is built");
    let list = Rc::new(VecModel::from(rows));
    let log = Calls::<String>::default();
    let model = ui.global::<ColorPatternModel>();
    model.set_zone_rows(ModelRc::from(Rc::clone(&list)));
    let sink = log.sink();
    model.on_select_layer(move |id| sink(format!("select_layer {id}")));
    let sink = log.sink();
    model.on_toggle_layer(move |id| sink(format!("toggle_layer {id}")));
    let sink = log.sink();
    model.on_open_menu(move |id| sink(format!("open_menu {id}")));
    let sink = log.sink();
    model.on_reorder_layer(move |id, to| sink(format!("reorder_layer {id} {to}")));
    let sink = log.sink();
    let weak = ui.as_weak();
    let held = Rc::clone(&list);
    model.on_start_rename(move |id| {
        sink(format!("start_rename {id}"));
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if let Some(row) = held.iter().find(|row| row.id == id) {
            let model = ui.global::<ColorPatternModel>();
            model.set_rename_text(row.name);
            model.set_rename_id(id);
        }
    });
    let sink = log.sink();
    let weak = ui.as_weak();
    model.on_commit_rename(move || {
        sink("commit_rename".to_owned());
        if let Some(ui) = weak.upgrade() {
            ui.global::<ColorPatternModel>().set_rename_id(-1);
        }
    });
    let sink = log.sink();
    let weak = ui.as_weak();
    model.on_cancel_rename(move || {
        sink("cancel_rename".to_owned());
        if let Some(ui) = weak.upgrade() {
            ui.global::<ColorPatternModel>().set_rename_id(-1);
        }
    });
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        if weak.upgrade().is_some_and(|ui| keyboard_is_held(&ui)) {
            KeyboardHolder::Control
        } else {
            KeyboardHolder::Nothing
        }
    });
    let sink = log.sink();
    ui.on_window_key(move |text| sink(format!("window {text}")));
    pump(0);
    (ui, log, list)
}

/// A point on the name of the card labeled `label`.
fn on_card(ui: &WebLayersUnit, label: &str) -> (f32, f32) {
    let corner = find(ui, AccessibleRole::RadioButton, label).absolute_position();
    (corner.x + 100.0, corner.y + 18.0)
}

/// The log without the selections that every click on a card makes.
fn told(log: &Calls<String>) -> Vec<String> {
    let mut calls = log.take();
    calls.retain(|call| !call.starts_with("select_layer"));
    calls
}

/// A new unit whose card of B shows its name field.
fn renaming_b() -> (WebLayersUnit, Calls<String>) {
    let (ui, log, _rows) = layers(zones());
    let at = on_card(&ui, "Zone 2: B");
    click_point(&ui, at);
    click_point(&ui, at);
    pump(0);
    assert_eq!(told(&log), ["start_rename 2"]);
    (ui, log)
}

fn typed_rim() -> (WebLayersUnit, Calls<String>) {
    let (ui, log) = renaming_b();
    type_text(&ui, "Rim");
    assert_eq!(ui.global::<ColorPatternModel>().get_rename_text(), "Rim");
    assert_eq!(told(&log), [] as [String; 0]);
    (ui, log)
}

#[test]
fn the_name_field_reports_what_is_typed_and_how_it_ends() {
    on_ui_thread(|| {
        // Enter commits, and the card keeps the keyboard.
        let (ui, log) = typed_rim();
        keys(&ui, "Return");
        pump(0);
        assert_eq!(told(&log), ["commit_rename"]);
        assert_eq!(ui.global::<ColorPatternModel>().get_rename_text(), "Rim");
        keys(&ui, "F2");
        assert_eq!(told(&log), ["start_rename 2"]);

        // Escape cancels and reaches nothing else.
        let (ui, log) = typed_rim();
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(told(&log), ["cancel_rename"]);
        keys(&ui, "F2");
        assert_eq!(told(&log), ["start_rename 2"]);

        // A click on another card commits, and that card has the keyboard.
        let (ui, log) = typed_rim();
        click_point(&ui, on_card(&ui, "Zone 1: C"));
        pump(0);
        assert_eq!(told(&log), ["commit_rename"]);
        keys(&ui, "F2");
        assert_eq!(told(&log), ["start_rename 1"]);

        // An unchanged name is cancelled.
        let (ui, log) = renaming_b();
        click_point(&ui, on_card(&ui, "Zone 1: C"));
        pump(0);
        assert_eq!(told(&log), ["cancel_rename"]);

        // The field goes away with the keyboard in it: the dialog's scope gets it.
        let (ui, log) = typed_rim();
        ui.global::<ColorPatternModel>().set_rename_id(-1);
        pump(0);
        pump(150);
        pump(0);
        keys(&ui, "X");
        let calls = told(&log);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(calls[0].eq_ignore_ascii_case("window x"), "{calls:?}");

        // A card that took the keyboard keeps it.
        let (ui, log) = typed_rim();
        click_point(&ui, on_card(&ui, "Zone 1: C"));
        pump(0);
        pump(150);
        assert_eq!(told(&log), ["commit_rename"]);
        keys(&ui, "F2");
        assert_eq!(told(&log), ["start_rename 1"]);
    });
}

/// Answers `move_layer` as the app does: the list row is taken out and put in again, so its card
/// is built anew. With `keep`, the neighbor moves instead and the card stays.
fn answer_moves(
    ui: &WebLayersUnit,
    log: &Calls<String>,
    list: &Rc<VecModel<PatternZoneRow>>,
    keep: bool,
) {
    let sink = log.sink();
    let held = Rc::clone(list);
    ui.global::<ColorPatternModel>()
        .on_move_layer(move |id, delta| {
            sink(format!("move_layer {id} {delta}"));
            let at = (0..held.row_count())
                .find(|&at| held.row_data(at).is_some_and(|row| row.id == id));
            let to = at.and_then(|at| at.checked_add_signed(isize::try_from(delta).unwrap_or(0)));
            if let Some((at, to)) = at.zip(to) {
                let (from, into) = if keep { (to, at) } else { (at, to) };
                let row = held.remove(from);
                held.insert(into, row);
            }
        });
}

/// No card is selected, so every card is closed and in view.
fn collapse(list: &VecModel<PatternZoneRow>) {
    for at in 0..list.row_count() {
        if let Some(mut row) = list.row_data(at) {
            row.selected = false;
            list.set_row_data(at, row);
        }
    }
    pump(0);
}

/// The log without the key press of the Alt modifier, which every chord sends first.
fn without_modifier(log: &Calls<String>) -> Vec<String> {
    let alt = format!("window {}", char::from(slint::platform::Key::Alt));
    let mut calls = log.take();
    calls.retain(|call| call != &alt);
    calls
}

/// The layer ids in the order of the list.
fn ids(list: &VecModel<PatternZoneRow>) -> Vec<i32> {
    list.iter().map(|row| row.id).collect()
}

#[test]
fn alt_up_moves_the_card_that_has_the_keyboard() {
    on_ui_thread(|| {
        for keep in [false, true] {
            let (ui, log, list) = layers(zones());
            answer_moves(&ui, &log, &list, keep);
            collapse(&list);
            let settle = || {
                pump(0);
                let _ = exists(&ui, "Color");
                pump(0);
            };
            let moved = ui.global::<PatternUi>();
            click(&find(&ui, AccessibleRole::RadioButton, "Zone 1: C"));
            let _ = log.take();
            for (chord, expected, order) in [
                ("Alt+Up", Some("move_layer 1 -1"), [3, 1, 2, 0]),
                ("Alt+Up", Some("move_layer 1 -1"), [1, 3, 2, 0]),
                ("Alt+Up", None, [1, 3, 2, 0]),
                ("Alt+Down", Some("move_layer 1 1"), [3, 1, 2, 0]),
            ] {
                keys(&ui, chord);
                settle();
                assert_eq!(
                    without_modifier(&log),
                    expected.into_iter().collect::<Vec<_>>(),
                    "{chord} {keep}"
                );
                assert_eq!(ids(&list), order, "{chord} {keep}");
                assert_eq!(moved.get_moved_id(), -1, "{chord} {keep}");
            }
            keys(&ui, "F2");
            assert_eq!(log.take(), ["start_rename 1"], "C keeps the keyboard");
            keys(&ui, "Escape");
            settle();
            assert_eq!(log.take(), ["cancel_rename"]);

            for (label, id, chords) in [
                ("Zone 2: B", 2, &["Alt+Down"][..]),
                ("Base: Base", 0, &["Alt+Up", "Alt+Down"][..]),
            ] {
                pump(600);
                click(&find(&ui, AccessibleRole::RadioButton, label));
                let _ = log.take();
                for chord in chords {
                    keys(&ui, chord);
                    settle();
                    assert_eq!(without_modifier(&log), [] as [String; 0], "{label} {chord}");
                    assert_eq!(ids(&list), [3, 1, 2, 0], "{label} {chord}");
                    assert_eq!(moved.get_moved_id(), -1, "{label} {chord}");
                }
                keys(&ui, "F2");
                assert_eq!(log.take(), [format!("start_rename {id}")], "{label}");
                keys(&ui, "Escape");
                settle();
                assert_eq!(log.take(), ["cancel_rename"], "{label}");
            }
        }
    });
}

#[test]
fn the_card_answers_its_other_keys_and_the_pointer() {
    on_ui_thread(|| {
        let (ui, log, list) = layers(zones());
        answer_moves(&ui, &log, &list, false);
        collapse(&list);
        let card = || find(&ui, AccessibleRole::RadioButton, "Zone 2: B");
        click(&card());
        let _ = log.take();
        for chord in ["Space", "Return"] {
            keys(&ui, chord);
            assert_eq!(log.take(), ["select_layer 2"], "{chord}");
        }
        keys(&ui, "F2");
        assert_eq!(log.take(), ["start_rename 2"]);
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(log.take(), ["cancel_rename"]);
        keys(&ui, "X");
        let calls = log.take();
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(calls[0].eq_ignore_ascii_case("window x"), "{calls:?}");

        // The padding under the grip, and the name.
        let at = card().absolute_position();
        for (x, y) in [(3.0, 40.0), (100.0, 18.0)] {
            pump(600);
            click_point(&ui, (at.x + x, at.y + y));
            assert_eq!(log.take(), ["select_layer 2"], "({x}, {y})");
            assert!(holds_focus(&ui, "PatternLayerCard::press"), "({x}, {y})");
        }
        pump(600);
        click_point(&ui, (at.x + 100.0, at.y + 18.0));
        click_point(&ui, (at.x + 100.0, at.y + 18.0));
        pump(0);
        assert_eq!(
            log.take().last().map(String::as_str),
            Some("start_rename 2")
        );
        keys(&ui, "Escape");
        pump(0);
        let _ = log.take();

        pump(600);
        click(&from_top(&ui, "Hide layer")[1]);
        assert_eq!(log.take(), ["toggle_layer 2"]);
        pump(600);
        click(&from_top(&ui, "Layer menu")[1]);
        assert_eq!(log.take(), ["open_menu 2"]);

        // With the name field open: a click into it, Alt+Up and F2 stay away from the card.
        pump(600);
        click_point(&ui, (at.x + 100.0, at.y + 18.0));
        keys(&ui, "F2");
        let _ = log.take();
        pump(600);
        click(&find(&ui, AccessibleRole::TextInput, "Layer Name"));
        keys(&ui, "Alt+Up");
        keys(&ui, "F2");
        let up = format!("window {}", char::from(slint::platform::Key::UpArrow));
        let calls = log.take();
        assert!(
            calls.iter().all(|call| {
                !call.starts_with("select_layer")
                    && !call.starts_with("move_layer")
                    && !call.starts_with("start_rename")
                    && call != &up
            }),
            "{calls:?}"
        );
    });
}

/// The elements labeled `label`, from the top.
fn from_top(ui: &WebLayersUnit, label: &str) -> Vec<ElementHandle> {
    let mut found: Vec<ElementHandle> =
        ElementHandle::find_by_accessible_label(ui, label).collect();
    found.sort_by(|a, b| a.absolute_position().y.total_cmp(&b.absolute_position().y));
    found
}

#[test]
fn the_cards_and_the_menu_name_their_layer() {
    on_ui_thread(|| {
        let (ui, log, rows) = layers(zones());
        assert_eq!(
            ElementHandle::find_by_element_id(&ui, "PatternLayerCard::grip-touch").count(),
            3
        );
        assert!(exists(&ui, "Base layer, locked"));

        click_point(&ui, on_card(&ui, "Zone 2: B"));
        click(&from_top(&ui, "Hide layer")[1]);
        click(&from_top(&ui, "Layer menu")[1]);
        rows.insert(0, zone(9, "Zone 4", "X"));
        pump(600);
        click(&from_top(&ui, "Layer menu")[2]);
        assert_eq!(
            log.take(),
            [
                "select_layer 2",
                "toggle_layer 2",
                "open_menu 2",
                "open_menu 2"
            ]
        );
    });
}

/// The grip of the card of A.
const GRIP: (f32, f32) = (26.0, 78.0);

/// A new unit with the left button down on the grip of A.
fn grabbed() -> (WebLayersUnit, Calls<String>, Rc<VecModel<PatternZoneRow>>) {
    let (ui, log, rows) = layers(zones());
    press_at(&ui, GRIP.0, GRIP.1);
    (ui, log, rows)
}

fn drops(log: &Calls<String>) -> Vec<String> {
    let mut calls = log.take();
    calls.retain(|call| call.starts_with("reorder_layer"));
    calls
}

/// The drag is over: no layer is dragged, and the selected card is open again.
fn assert_ended(ui: &WebLayersUnit) {
    assert_eq!(ui.global::<ColorPatternModel>().get_drag_id(), -1);
    assert!(exists(ui, "Color"));
}

fn assert_dragging(ui: &WebLayersUnit) {
    assert_eq!(ui.global::<ColorPatternModel>().get_drag_id(), 3);
    assert!(!exists(ui, "Color"));
}

#[test]
fn a_drag_moves_the_layer_that_was_grabbed() {
    on_ui_thread(|| {
        let (x, y) = GRIP;

        let (ui, log, _rows) = grabbed();
        move_to(&ui, x, y + 60.0);
        assert_dragging(&ui);
        release_at(&ui, x, y + 60.0);
        assert_eq!(drops(&log), ["reorder_layer 3 1"]);
        assert_ended(&ui);

        let (ui, log, _rows) = grabbed();
        assert_dragging(&ui);
        release_at(&ui, x, y);
        assert_eq!(drops(&log), [] as [String; 0]);
        assert_ended(&ui);

        let (ui, log, _rows) = grabbed();
        move_to(&ui, x, y + 60.0);
        move_to(&ui, x, y);
        assert_dragging(&ui);
        release_at(&ui, x, y);
        assert_eq!(drops(&log), [] as [String; 0]);
        assert_ended(&ui);

        // Never the place of the base.
        let (ui, log, _rows) = grabbed();
        move_to(&ui, x, y + 600.0);
        assert_dragging(&ui);
        release_at(&ui, x, y + 600.0);
        assert_eq!(drops(&log), ["reorder_layer 3 2"]);
        assert_ended(&ui);

        // A layer comes in above the dragged one.
        let (ui, log, rows) = grabbed();
        move_to(&ui, x, y + 60.0);
        rows.insert(0, zone(9, "Zone 4", "X"));
        pump(0);
        move_to(&ui, x, y + 120.0);
        assert_dragging(&ui);
        release_at(&ui, x, y + 120.0);
        assert_eq!(drops(&log), ["reorder_layer 3 2"]);
        assert_ended(&ui);

        // The dragged layer goes, as `kept_id` then clears the drag.
        let (ui, log, rows) = grabbed();
        move_to(&ui, x, y + 60.0);
        rows.remove(0);
        ui.global::<ColorPatternModel>().set_drag_id(-1);
        pump(0);
        release_at(&ui, x, y + 60.0);
        assert_eq!(drops(&log), [] as [String; 0]);
        assert_eq!(ui.global::<ColorPatternModel>().get_drag_id(), -1);

        // Its card is built anew.
        let (ui, log, rows) = grabbed();
        let held = rows.remove(0);
        rows.insert(1, held);
        pump(0);
        release_at(&ui, x, y);
        assert_eq!(drops(&log), [] as [String; 0]);
        assert_ended(&ui);

        let (ui, log, _rows) = grabbed();
        move_to(&ui, x, y + 60.0);
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(0);
        assert_eq!(drops(&log), [] as [String; 0]);
        assert_ended(&ui);
    });
}
