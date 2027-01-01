//! The Meets and Unit choices of the flat form: a typed value is saved before the choice changes,
//! and a choice that needs a value waits for it.

use pleochroma_cut_ui_units::{
    AccessibleRole, PreferencesModel, TierDraft, click, find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, Model, SharedString};
use std::{cell::RefCell, rc::Rc};

use super::{
    ANGLE, EditorInspectorUnit, EditorModel, Tiers, empty_unit, enter, field, flat, pick, press,
    refuse,
};

const SCALE: &str = "Exact Scale Value";
const MILLIMETERS: &str = "Value in Millimeters";
const DEPTH: &str = "Cut to Depth (mm)";
const GIRDLE: &str = "Girdle Thickness (mm)";

/// Every save the form asked for: meet kind, value text and angle.
type Saves = Rc<RefCell<Vec<(i32, String, String)>>>;

/// Answers a save like the design: "x" and an empty value of a kind that needs one are refused.
fn refusing_saves(ui: &EditorInspectorUnit, tiers: &Rc<Tiers>) -> Saves {
    let saves = Saves::default();
    let log = Rc::clone(&saves);
    let shared_tiers = Rc::clone(tiers);
    let weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_save_tier(move |row, angle, kind, text, name, indices| {
            let ui = weak.upgrade().expect("the unit is there");
            log.borrow_mut()
                .push((kind, text.to_string(), angle.to_string()));
            if text == "x" || (text.is_empty() && (1..=5).contains(&kind)) {
                refuse(&ui, "Give a value.", "constraint");
                return;
            }
            let Ok(row) = usize::try_from(row) else {
                return;
            };
            let mut item = flat(&angle);
            let share = text.strip_suffix('%');
            item.constraint_kind = kind;
            item.constraint_share = share.is_some();
            item.constraint_text = share.map_or_else(|| text.clone(), SharedString::from);
            item.name = name;
            item.indices_full = indices;
            shared_tiers.rows.set_row_data(row, item);
            shared_tiers.state.borrow_mut().revision += 1;
            shared_tiers.publish(&ui);
        });
    saves
}

/// Row 0 (41 degrees) on the given meet, row 1 (42 degrees) on the vertex; row 0 is loaded in the
/// Advanced interface of a design with a stone size.
fn choice_unit(kind: i32, text: &str) -> (EditorInspectorUnit, Rc<Tiers>, Saves) {
    let (ui, tiers) = empty_unit();
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ui.global::<EditorModel>()
        .set_design_girdle_diameter_text("10".into());
    let mut row = flat("41");
    row.constraint_kind = kind;
    row.constraint_text = text.into();
    tiers.append(&ui, row, None);
    tiers.push_flat(&ui, "42");
    let saves = refusing_saves(&ui, &tiers);
    pump(0);
    pick(&ui, 0);
    (ui, tiers, saves)
}

fn scale_unit() -> (EditorInspectorUnit, Rc<Tiers>, Saves) {
    choice_unit(2, "0.5")
}

fn segment(ui: &EditorInspectorUnit, name: &str) {
    click(&find(ui, AccessibleRole::RadioButton, name));
    pump(0);
    pump(600);
}

fn saved(saves: &Saves) -> Vec<(i32, String)> {
    saves
        .borrow()
        .iter()
        .map(|(kind, text, _)| (*kind, text.clone()))
        .collect()
}

/// What the form holds: meet kind and value text.
fn form(ui: &EditorInspectorUnit) -> (i32, String) {
    let draft = ui.global::<TierDraft>();
    (
        draft.get_tier_constraint_kind(),
        draft.get_tier_constraint_text().into(),
    )
}

fn error(ui: &EditorInspectorUnit) -> (String, String) {
    let model = ui.global::<EditorModel>();
    (
        model.get_tier_form_error().into(),
        model.get_tier_form_error_field().into(),
    )
}

#[test]
fn text_typed_for_the_old_choice_is_saved_before_the_choice_changes() {
    on_ui_thread(|| {
        // Saved, then the new choice starts empty.
        let (ui, tiers, saves) = scale_unit();
        enter(&ui, SCALE, "0.9");
        segment(&ui, DEPTH);
        assert_eq!(saved(&saves), [(2, "0.9".to_owned())]);
        let row = tiers.rows.row_data(0).expect("the row");
        assert_eq!(row.constraint_text, "0.9");
        assert_eq!(form(&ui), (3, String::new()));
        assert_eq!(error(&ui).0, "");

        // The rejected focus-loss save blocks the switch without a second attempt.
        let (ui, tiers, saves) = scale_unit();
        enter(&ui, SCALE, "x");
        segment(&ui, DEPTH);
        assert_eq!(saved(&saves), [(2, "x".to_owned())]);
        assert_eq!(form(&ui), (2, "x".to_owned()));
        assert_eq!(error(&ui), ("Give a value.".to_owned(), "constraint".to_owned()));
        let row = tiers.rows.row_data(0).expect("the row");
        assert_eq!(row.constraint_kind, 2);
        assert_eq!(row.constraint_text, "0.5");

        // Correcting the value saves it once and lets the requested choice start empty.
        enter(&ui, SCALE, "0.8");
        segment(&ui, DEPTH);
        assert_eq!(saved(&saves), [(2, "x".to_owned()), (2, "0.8".to_owned())]);
        let row = tiers.rows.row_data(0).expect("the row");
        assert_eq!(row.constraint_kind, 2);
        assert_eq!(row.constraint_text, "0.8");
        assert_eq!(form(&ui), (3, String::new()));
        assert_eq!(error(&ui).0, "");

        // Unchanged, then blank: nothing to save.
        let (ui, _tiers, saves) = scale_unit();
        segment(&ui, DEPTH);
        assert_eq!(form(&ui), (3, String::new()));
        segment(&ui, GIRDLE);
        assert_eq!(form(&ui), (4, String::new()));
        assert_eq!(saved(&saves), []);
        assert_eq!(error(&ui).0, "");

        // Not savable: the angle is over 90.
        let (ui, _tiers, saves) = scale_unit();
        enter(&ui, ANGLE, "95");
        enter(&ui, SCALE, "0.9");
        segment(&ui, DEPTH);
        assert_eq!(saved(&saves), []);
        assert_eq!(form(&ui), (2, "0.9".to_owned()));
        assert_eq!(field(&ui, ANGLE), "95");

        // A new tier has nothing to save.
        let (ui, _tiers, saves) = scale_unit();
        ui.global::<EditorModel>().invoke_begin_new_tier(false);
        pump(0);
        segment(&ui, SCALE);
        enter(&ui, SCALE, "0.9");
        segment(&ui, DEPTH);
        assert_eq!(form(&ui), (3, String::new()));
        assert_eq!(saved(&saves), []);
    });
}

#[test]
fn a_value_of_another_kind_or_unit_is_saved_first() {
    on_ui_thread(|| {
        // The segment of the present kind applies the value and keeps it.
        let (ui, _tiers, saves) = scale_unit();
        enter(&ui, SCALE, "0.9");
        segment(&ui, SCALE);
        assert_eq!(saved(&saves), [(2, "0.9".to_owned())]);
        assert_eq!(form(&ui), (2, "0.9".to_owned()));

        // The text the design has for another kind is not saved for this one.
        let (ui, _tiers, saves) = scale_unit();
        segment(&ui, DEPTH);
        enter(&ui, MILLIMETERS, "0.5");
        segment(&ui, GIRDLE);
        assert_eq!(saved(&saves), [(3, "0.5".to_owned())]);
        assert_eq!(form(&ui), (4, String::new()));

        // Another unit.
        let (ui, _tiers, saves) = choice_unit(4, "1.5");
        enter(&ui, MILLIMETERS, "2");
        segment(&ui, "Percent of Girdle Width");
        assert_eq!(saved(&saves), [(4, "2".to_owned())]);
        assert!(ui.global::<TierDraft>().get_tier_constraint_share());
        assert_eq!(form(&ui), (4, String::new()));
        assert_eq!(error(&ui).0, "");
    });
}

/// [`scale_unit`] with the keyboard in the Angle field when "Cut to Depth" is picked.
fn waiting_unit() -> (EditorInspectorUnit, Rc<Tiers>, Saves) {
    let (ui, tiers, saves) = scale_unit();
    click(&find(&ui, AccessibleRole::TextInput, ANGLE));
    pump(0);
    segment(&ui, DEPTH);
    (ui, tiers, saves)
}

#[test]
fn a_choice_waits_for_its_value() {
    on_ui_thread(|| {
        // Leaving another field saves nothing.
        let (ui, tiers, saves) = waiting_unit();
        assert_eq!(saved(&saves), []);
        assert_eq!(error(&ui).0, "");

        // Visiting an untouched value field and tabbing away keeps the draft pending.
        click(&find(&ui, AccessibleRole::TextInput, MILLIMETERS));
        pump(0);
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(saved(&saves), []);
        assert_eq!(error(&ui).0, "");
        assert_eq!(form(&ui), (3, String::new()));
        let row = tiers.rows.row_data(0).expect("the row");
        assert_eq!(row.constraint_kind, 2);
        assert_eq!(row.constraint_text, "0.5");

        // Enter explicitly validates an empty value, even before an edit.
        click(&find(&ui, AccessibleRole::TextInput, MILLIMETERS));
        pump(0);
        keys(&ui, "Return");
        pump(0);
        assert_eq!(saved(&saves), [(3, String::new())]);
        assert_eq!(error(&ui).1, "constraint");

        // Typing and then clearing the value also asks for validation on blur.
        let (ui, _tiers, saves) = waiting_unit();
        enter(&ui, MILLIMETERS, "0.8");
        enter(&ui, MILLIMETERS, "");
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(saved(&saves), [(3, String::new())]);
        assert_eq!(error(&ui).1, "constraint");

        // A filled value is saved.
        let (ui, _tiers, saves) = waiting_unit();
        enter(&ui, MILLIMETERS, "0.8");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(saved(&saves), [(3, "0.8".to_owned())]);

        // The wait does not outlive the draft.
        let (ui, tiers, saves) = waiting_unit();
        pick(&ui, 1);
        press(&ui, "Discard Draft, Load #2");
        enter(&ui, ANGLE, "41");
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(
            saves.borrow().last().cloned(),
            Some((0, String::new(), "41".to_owned()))
        );
        assert_eq!(tiers.angle(1), "41");
    });
}
