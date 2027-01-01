//! The Variants view: what the tile of a picture says, the menu of a card, the delete question,
//! the text comparison, and the keyboard through rows that change and go.

use crate::keyboard_step::answer_steps;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, ElementHandle, KeyboardHolder, KeyboardModel,
    PreferencesModel, VariantDiffRow, VariantRowData, VariantsModel, VariantsSectionUnit, click,
    exists, find, holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

mod compare;
mod hints;

/// The row of the variant with the id `key`.
fn entry(key: &str) -> VariantRowData {
    VariantRowData {
        key: key.into(),
        name: format!("Variant {key}").into(),
        ..VariantRowData::default()
    }
}

/// Tabs until F2, which only a focused card takes, names a variant.
fn tab_to_a_card(ui: &VariantsSectionUnit, renames: &Calls<SharedString>) -> Option<SharedString> {
    (0..20).find_map(|_| {
        keys(ui, "Tab");
        keys(ui, "F2");
        renames.take().pop()
    })
}

/// How often `label` stands on screen.
fn shown(ui: &VariantsSectionUnit, label: &str) -> usize {
    ElementHandle::find_by_accessible_label(ui, label).count()
}

#[test]
fn a_card_says_no_picture_only_when_there_is_none() {
    on_ui_thread(|| {
        let ui = VariantsSectionUnit::new().expect("the unit");
        ui.global::<EditorModel>().set_enabled(true);
        let model = ui.global::<VariantsModel>();
        model.set_design_open(true);
        model.set_loaded(true);
        let rows = Rc::new(VecModel::from(vec![
            VariantRowData {
                picture_loading: true,
                ..entry("1")
            },
            entry("2"),
            VariantRowData {
                has_picture: true,
                ..entry("3")
            },
        ]));
        model.set_rows(ModelRc::from(Rc::clone(&rows)));
        let renames = Calls::default();
        model.on_begin_rename(renames.sink());
        let deletes = Calls::default();
        model.on_begin_delete(deletes.sink());
        pump(0);
        assert_eq!(shown(&ui, "No picture"), 1);

        assert_eq!(tab_to_a_card(&ui, &renames), Some("1".into()));
        let mut edited = rows.row_data(0).expect("the first row");
        edited.name = "Renamed".into();
        rows.set_row_data(0, edited);
        pump(0);
        assert!(keyboard_is_held(&ui));
        assert_eq!(shown(&ui, "Renamed"), 1);
        keys(&ui, "F2");
        assert_eq!(renames.take(), [SharedString::from("1")]);

        keys(&ui, "Delete");
        assert_eq!(deletes.take(), [SharedString::from("1")]);
        model.set_form_mode(4);
        pump(0);
        model.set_form_mode(0);
        pump(0);
        rows.remove(0);
        pump(0);
        keys(&ui, "F2");
        assert_eq!(
            renames.take(),
            [SharedString::from("2")],
            "the card that moved up holds the keyboard"
        );
    });
}

type Unit = (
    VariantsSectionUnit,
    Rc<VecModel<VariantRowData>>,
    Rc<Calls<String>>,
);

/// A card's row: key "k-<name>", saved a minute ago.
fn named(name: &str) -> VariantRowData {
    VariantRowData {
        key: format!("k-{name}").into(),
        name: name.into(),
        age: "1 minute ago".into(),
        ..VariantRowData::default()
    }
}

/// A handler that notes "<callback> <key>", with ", menu open" when the menu of "steep" is
/// still on screen.
fn noting(
    ui: &VariantsSectionUnit,
    calls: &Calls<String>,
    callback: &'static str,
) -> impl Fn(SharedString) + use<> {
    let sink = calls.sink();
    let weak = ui.as_weak();
    move |key| {
        let open = weak.upgrade().is_some_and(|ui| exists(&ui, "Rename steep"));
        let note = if open { ", menu open" } else { "" };
        sink(format!("{callback} {key}{note}"));
    }
}

/// The view over one variant per name. `calls` holds "<callback> <key>".
fn variants(names: &[&str]) -> Unit {
    let ui = VariantsSectionUnit::new().expect("the unit");
    let editor = ui.global::<EditorModel>();
    editor.set_enabled(true);
    answer_steps(&ui);
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        if weak.upgrade().is_some_and(|ui| keyboard_is_held(&ui)) {
            KeyboardHolder::Control
        } else {
            KeyboardHolder::Nothing
        }
    });
    let model = ui.global::<VariantsModel>();
    model.set_design_open(true);
    model.set_loaded(true);
    let rows = Rc::new(VecModel::from(
        names.iter().map(|name| named(name)).collect::<Vec<_>>(),
    ));
    model.set_rows(ModelRc::from(Rc::clone(&rows)));
    let calls = Rc::new(Calls::<String>::default());
    model.on_begin_rename(noting(&ui, &calls, "rename"));
    model.on_begin_note(noting(&ui, &calls, "note"));
    model.on_begin_delete(noting(&ui, &calls, "delete"));
    model.on_open_variant(noting(&ui, &calls, "open"));
    pump(0);
    (ui, rows, calls)
}

/// A handler that notes the call and opens the form `mode`, as the app does.
fn opening(
    ui: &VariantsSectionUnit,
    calls: &Calls<String>,
    callback: &'static str,
    mode: i32,
) -> impl Fn(SharedString) + use<> {
    let note = noting(ui, calls, callback);
    let weak = ui.as_weak();
    move |key| {
        note(key);
        if let Some(ui) = weak.upgrade() {
            let model = ui.global::<VariantsModel>();
            if mode == 4 {
                model.set_form_title("Delete This Variant?".into());
                model.set_form_ok("Delete".into());
            }
            model.set_form_mode(mode);
        }
    }
}

/// Rename, note and delete open their forms; cancel closes the form.
fn with_forms(ui: &VariantsSectionUnit, calls: &Calls<String>) {
    let model = ui.global::<VariantsModel>();
    model.on_begin_rename(opening(ui, calls, "rename", 2));
    model.on_begin_note(opening(ui, calls, "note", 3));
    model.on_begin_delete(opening(ui, calls, "delete", 4));
    let sink = calls.sink();
    let weak = ui.as_weak();
    model.on_cancel_form(move || {
        sink("cancel".to_owned());
        if let Some(ui) = weak.upgrade() {
            ui.global::<VariantsModel>().set_form_mode(0);
        }
    });
}

/// The form's confirm button closes the form, as a finished save does.
fn submit_closes(ui: &VariantsSectionUnit) {
    let weak = ui.as_weak();
    ui.global::<VariantsModel>().on_submit_form(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<VariantsModel>().set_form_mode(0);
        }
    });
}

fn set_form_mode(ui: &VariantsSectionUnit, mode: i32) {
    ui.global::<VariantsModel>().set_form_mode(mode);
}

/// The position in `names` of the card that holds the keyboard.
fn held_card(ui: &VariantsSectionUnit, names: &[&str]) -> Option<usize> {
    names.iter().position(|name| {
        ElementHandle::find_by_accessible_label(ui, &format!("{name}, 1 minute ago"))
            .any(|card| card.accessible_item_selected() == Some(true))
    })
}

fn tab_to_card(ui: &VariantsSectionUnit, names: &[&str], at: usize) {
    for _ in 0..200 {
        if held_card(ui, names) == Some(at) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("Tab never reached card {at}");
}

fn tab_to(ui: &VariantsSectionUnit, id: &str) {
    for _ in 0..40 {
        if holds_focus(ui, id) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("Tab never reached {id}");
}

fn button(ui: &VariantsSectionUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

fn search_field(ui: &VariantsSectionUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, "Search")
}

fn search_text(ui: &VariantsSectionUnit) -> Option<SharedString> {
    search_field(ui).accessible_value()
}

#[test]
fn a_chosen_entry_closes_the_variant_menu_first() {
    on_ui_thread(|| {
        let entries = [
            ("Rename steep", "rename k-steep", 0),
            ("Edit the Note of steep", "note k-steep", 1),
            ("Delete steep", "delete k-steep", 2),
        ];
        let names = ["steep", "flat", "wide"];
        for (entry, expected, downs) in entries {
            for way in ["key", "click", "screen reader"] {
                let (ui, _, calls) = variants(&names);
                if way == "key" {
                    tab_to_card(&ui, &names, 0);
                    keys(&ui, "Space");
                    pump(0);
                    for _ in 0..downs {
                        keys(&ui, "Down");
                    }
                    keys(&ui, "Return");
                } else {
                    click(&button(&ui, "More for steep"));
                    pump(0);
                    if way == "click" {
                        click(&button(&ui, entry));
                    } else {
                        button(&ui, entry).invoke_accessible_default_action();
                    }
                }
                pump(0);
                assert_eq!(calls.take(), [expected], "{entry} by {way}");
                assert!(!exists(&ui, "Rename steep"), "{entry} by {way}");
            }
        }
    });
}

#[test]
fn the_menu_of_a_variant_is_off_with_the_reason_while_something_runs() {
    on_ui_thread(|| {
        let names = ["steep", "flat", "wide"];
        let (ui, _, calls) = variants(&names);
        ui.global::<VariantsModel>().set_busy(true);
        pump(0);
        tab_to_card(&ui, &names, 0);
        keys(&ui, "Space");
        pump(0);
        for entry in ["Rename steep", "Edit the Note of steep", "Delete steep"] {
            let element = button(&ui, entry);
            assert_eq!(element.accessible_enabled(), Some(false), "{entry}");
            assert_eq!(
                element.accessible_description().as_deref(),
                Some("Switched off while something is being worked out."),
                "{entry}"
            );
        }
        keys(&ui, "Return");
        pump(0);
        assert_eq!(calls.take(), [] as [String; 0]);
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, "Rename steep"));
        assert!(holds_focus(&ui, "VariantRowView::row-keys"));
    });
}

#[test]
fn the_menu_acts_on_the_card_it_was_opened_for() {
    on_ui_thread(|| {
        let names = ["steep", "flat", "wide"];
        let (ui, _, _) = variants(&names);
        click(&button(&ui, "More for flat"));
        pump(0);
        assert!(exists(&ui, "Rename flat"));
        let entry = ui.global::<VariantsModel>().get_menu_entry();
        assert_eq!(entry.key.as_str(), "k-flat");
        keys(&ui, "Escape");
        pump(0);
        tab_to_card(&ui, &names, 2);
        keys(&ui, "Space");
        pump(0);
        assert!(exists(&ui, "Rename wide"));
        let entry = ui.global::<VariantsModel>().get_menu_entry();
        assert_eq!(entry.key.as_str(), "k-wide");
    });
}

const CARDS: [&str; 3] = ["steep", "flat", "wide"];

#[test]
fn the_delete_question_rests_on_cancel() {
    on_ui_thread(|| {
        let (ui, _, calls) = variants(&CARDS);
        with_forms(&ui, &calls);
        tab_to_card(&ui, &CARDS, 1);
        keys(&ui, "Delete");
        pump(0);
        assert!(holds_focus(&ui, "VariantForm::cancel-button"));
        keys(&ui, "Return");
        pump(0);
        assert_eq!(calls.take(), ["delete k-flat", "cancel"]);
        assert_eq!(held_card(&ui, &CARDS), Some(1));

        let (ui, _, calls) = variants(&CARDS);
        with_forms(&ui, &calls);
        tab_to_card(&ui, &CARDS, 1);
        keys(&ui, "F2");
        pump(0);
        set_form_mode(&ui, 4);
        pump(0);
        assert!(holds_focus(&ui, "VariantForm::cancel-button"));
    });
}

#[test]
fn a_card_is_silent_while_the_question_is_open() {
    on_ui_thread(|| {
        let (ui, _, calls) = variants(&CARDS);
        with_forms(&ui, &calls);
        tab_to_card(&ui, &CARDS, 1);
        keys(&ui, "Delete");
        pump(0);
        tab_to_card(&ui, &CARDS, 0);
        calls.clear();
        let outer = Calls::<SharedString>::default();
        ui.on_outer_key(outer.sink());
        for key in ["Return", "F2", "Delete", "Space"] {
            keys(&ui, key);
        }
        pump(0);
        assert_eq!(calls.take(), [] as [String; 0]);
        assert_eq!(outer.take().len(), 4);
        assert!(!exists(&ui, "Rename steep"));
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(calls.take(), ["cancel"]);
        assert_eq!(outer.take(), [] as [slint::SharedString; 0]);

        let (ui, _, calls) = variants(&CARDS);
        with_forms(&ui, &calls);
        tab_to_card(&ui, &CARDS, 1);
        keys(&ui, "Delete");
        pump(0);
        calls.clear();
        click(&button(&ui, "Open flat"));
        assert_eq!(calls.take(), ["open k-flat"]);
    });
}

#[test]
fn a_closed_form_gives_the_keyboard_back_to_its_card() {
    /// A name for a way to close the form, and the steps of it.
    type Closing = (&'static str, fn(&VariantsSectionUnit));
    on_ui_thread(|| {
        let cases: [Closing; 6] = [
            ("rename, Escape", |ui| {
                keys(ui, "F2");
                pump(0);
                keys(ui, "Escape");
            }),
            ("rename, Return in the field", |ui| {
                keys(ui, "F2");
                pump(0);
                keys(ui, "Return");
            }),
            ("rename, Return on Cancel", |ui| {
                keys(ui, "F2");
                pump(0);
                tab_to(ui, "VariantForm::cancel-button");
                keys(ui, "Return");
            }),
            ("note from the menu", |ui| {
                keys(ui, "Space");
                pump(0);
                keys(ui, "Down");
                keys(ui, "Return");
                pump(0);
                keys(ui, "Return");
            }),
            ("delete, Return on Cancel", |ui| {
                keys(ui, "Delete");
                pump(0);
                keys(ui, "Return");
            }),
            ("a save that took a while", |ui| {
                keys(ui, "F2");
                pump(0);
                ui.global::<VariantsModel>().set_busy(true);
                pump(0);
                set_form_mode(ui, 0);
                ui.global::<VariantsModel>().set_busy(false);
            }),
        ];
        for (case, run) in cases {
            let (ui, _, calls) = variants(&CARDS);
            with_forms(&ui, &calls);
            submit_closes(&ui);
            tab_to_card(&ui, &CARDS, 1);
            run(&ui);
            pump(0);
            assert_eq!(held_card(&ui, &CARDS), Some(1), "{case}");
        }
    });
}

/// Deletes the card `at` of `names` by the question, up to the press on "Delete".
fn confirm_delete(
    names: &[&str],
    at: usize,
) -> (VariantsSectionUnit, Rc<VecModel<VariantRowData>>) {
    let (ui, rows, calls) = variants(names);
    with_forms(&ui, &calls);
    let submits = calls.sink();
    ui.global::<VariantsModel>()
        .on_submit_form(move || submits("submit".to_owned()));
    tab_to_card(&ui, names, at);
    keys(&ui, "Delete");
    pump(0);
    keys(&ui, "Shift+Tab");
    keys(&ui, "Return");
    pump(0);
    calls.clear();
    (ui, rows)
}

#[test]
fn a_confirmed_delete_leaves_the_keyboard_on_the_next_card() {
    on_ui_thread(|| {
        let left = ["flat", "wide"];

        let (ui, rows) = confirm_delete(&CARDS, 0);
        set_form_mode(&ui, 0);
        rows.remove(0);
        pump(0);
        assert_eq!(held_card(&ui, &left), Some(0), "both at once");

        let (ui, rows) = confirm_delete(&CARDS, 0);
        set_form_mode(&ui, 0);
        pump(0);
        assert_eq!(held_card(&ui, &CARDS), Some(0), "between the two");
        pump(300);
        rows.remove(0);
        pump(0);
        assert_eq!(held_card(&ui, &left), Some(0), "the list is read later");

        let (ui, rows) = confirm_delete(&CARDS, 0);
        rows.remove(0);
        pump(0);
        set_form_mode(&ui, 0);
        pump(0);
        assert_eq!(held_card(&ui, &left), Some(0), "the list comes first");

        let (ui, rows) = confirm_delete(&CARDS, 2);
        set_form_mode(&ui, 0);
        pump(0);
        pump(300);
        rows.remove(2);
        pump(0);
        assert_eq!(held_card(&ui, &["steep", "flat"]), Some(1), "the last card");

        let (ui, rows) = confirm_delete(&["steep"], 0);
        set_form_mode(&ui, 0);
        rows.remove(0);
        pump(0);
        assert!(!keyboard_is_held(&ui), "the only card");
    });
}

#[test]
fn a_new_variant_and_a_foreign_change_move_no_keyboard() {
    on_ui_thread(|| {
        let (ui, rows, _) = variants(&CARDS);
        click(&search_field(&ui));
        rows.insert(0, named("new"));
        pump(0);
        type_text(&ui, "a");
        assert_eq!(search_text(&ui), Some("a".into()), "a row inserted");

        let (ui, _, calls) = variants(&CARDS);
        with_forms(&ui, &calls);
        tab_to_card(&ui, &CARDS, 1);
        keys(&ui, "F2");
        pump(0);
        click(&search_field(&ui));
        set_form_mode(&ui, 0);
        pump(0);
        type_text(&ui, "a");
        assert_eq!(
            search_text(&ui),
            Some("a".into()),
            "a form closed elsewhere"
        );

        let (ui, _, calls) = variants(&CARDS);
        with_forms(&ui, &calls);
        let weak = ui.as_weak();
        ui.global::<VariantsModel>().on_begin_save(move |_| {
            if let Some(ui) = weak.upgrade() {
                set_form_mode(&ui, 1);
            }
        });
        click(&button(&ui, "Save as Variant..."));
        pump(0);
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(held_card(&ui, &CARDS), None, "the save form");

        let (ui, rows, calls) = variants(&CARDS);
        with_forms(&ui, &calls);
        tab_to_card(&ui, &CARDS, 1);
        keys(&ui, "Delete");
        pump(0);
        keys(&ui, "Return");
        pump(0);
        rows.remove(2);
        pump(0);
        assert_eq!(
            held_card(&ui, &["steep", "flat"]),
            Some(1),
            "deleted by another window"
        );

        a_card_out_of_sight_takes_no_keyboard_later();
    });
}

/// The card a form came from is scrolled away when the form closes.
fn a_card_out_of_sight_takes_no_keyboard_later() {
    let owned: Vec<String> = (0..30).map(|number| format!("v{number}")).collect();
    let names: Vec<&str> = owned.iter().map(String::as_str).collect();
    let (ui, _, calls) = variants(&names);
    with_forms(&ui, &calls);
    tab_to_card(&ui, &names, 0);
    keys(&ui, "F2");
    pump(0);
    let first = "v0, 1 minute ago";
    for _ in 0..40 {
        if !exists(&ui, first) {
            break;
        }
        wheel(&find(&ui, AccessibleRole::List, "Variants"), -300.0);
        pump(500);
    }
    assert!(!exists(&ui, first), "the first card is scrolled away");
    keys(&ui, "Escape");
    pump(100);
    pump(100);
    for _ in 0..40 {
        if exists(&ui, first) {
            break;
        }
        wheel(&find(&ui, AccessibleRole::List, "Variants"), 300.0);
        pump(500);
    }
    assert!(exists(&ui, first), "the first card is back");
    assert_eq!(held_card(&ui, &names[..1]), None);
}

/// Makes "Compare Text" usable: the Advanced interface and two different designs.
fn with_compare(ui: &VariantsSectionUnit) {
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let model = ui.global::<VariantsModel>();
    let choices = vec![
        SharedString::from("Current design"),
        SharedString::from("steep"),
    ];
    model.set_choices(ModelRc::new(VecModel::from(choices)));
    model.set_compare_first(0);
    model.set_compare_second(1);
    let weak = ui.as_weak();
    model.on_compare_text(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<VariantsModel>().set_diff_open(true);
        }
    });
    let weak = ui.as_weak();
    model.on_close_diff(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<VariantsModel>().set_diff_open(false);
        }
    });
    pump(0);
}

/// The view with a usable "Compare Text".
fn comparable() -> (VariantsSectionUnit, Rc<Calls<String>>) {
    let (ui, _, calls) = variants(&CARDS);
    with_forms(&ui, &calls);
    with_compare(&ui);
    (ui, calls)
}

fn open_comparison_by_key(ui: &VariantsSectionUnit) {
    tab_to(ui, "VariantsCompareCard::compare-text-button");
    keys(ui, "Return");
    pump(0);
}

#[test]
fn escape_leaves_the_text_comparison() {
    on_ui_thread(|| {
        for way in ["click", "Return", "while a name is typed"] {
            let (ui, _) = comparable();
            match way {
                "click" => click(&button(&ui, "Compare Text")),
                "Return" => open_comparison_by_key(&ui),
                _ => {
                    tab_to_card(&ui, &CARDS, 1);
                    keys(&ui, "F2");
                    pump(0);
                    click(&button(&ui, "Compare Text"));
                }
            }
            pump(0);
            assert!(holds_focus(&ui, "VariantDiffPage::page-keys"), "{way}");
            let outer = Calls::<SharedString>::default();
            ui.on_outer_key(outer.sink());
            keys(&ui, "X");
            assert!(
                outer.take().iter().any(|key| key.eq_ignore_ascii_case("x")),
                "{way}"
            );
            keys(&ui, "Escape");
            pump(0);
            assert!(!ui.global::<VariantsModel>().get_diff_open(), "{way}");
            assert!(outer.take().is_empty(), "{way}");
        }
    });
}

#[test]
fn the_text_comparison_gives_the_keyboard_back() {
    on_ui_thread(|| {
        let compare = "VariantsCompareCard::compare-text-button";

        let (ui, _) = comparable();
        open_comparison_by_key(&ui);
        keys(&ui, "Escape");
        pump(0);
        assert!(holds_focus(&ui, compare), "after Escape");

        let (ui, _) = comparable();
        open_comparison_by_key(&ui);
        tab_to(&ui, "VariantDiffPage::back-button");
        keys(&ui, "Return");
        pump(0);
        assert!(holds_focus(&ui, compare), "after Back to Variants");

        let (ui, _) = comparable();
        click(&search_field(&ui));
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        type_text(&ui, "a");
        assert_eq!(search_text(&ui), Some("a".into()), "a first show");

        let (ui, _) = comparable();
        open_comparison_by_key(&ui);
        ui.global::<VariantsModel>().set_busy(true);
        keys(&ui, "Escape");
        pump(0);
        pump(100);
        pump(100);
        ui.global::<VariantsModel>().set_busy(false);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        assert!(!holds_focus(&ui, compare), "the request has ended");
    });
}

#[test]
fn the_comparison_does_not_take_the_keyboard_from_a_field() {
    on_ui_thread(|| {
        let (ui, _) = comparable();
        click(&search_field(&ui));
        ui.global::<KeyboardModel>()
            .on_holder(|| KeyboardHolder::Line);
        ui.global::<VariantsModel>().set_diff_open(true);
        pump(0);
        type_text(&ui, "a");
        ui.global::<VariantsModel>().set_diff_open(false);
        pump(0);
        type_text(&ui, "b");
        assert_eq!(search_text(&ui), Some("ab".into()));
    });
}

#[test]
fn the_three_texts_of_a_diff_row_share_one_face() {
    on_ui_thread(|| {
        let (ui, _, _) = variants(&CARDS);
        let line = |kind, old: &str, new: &str, text: &str| VariantDiffRow {
            kind,
            old_line: old.into(),
            new_line: new.into(),
            text: text.into(),
        };
        let model = ui.global::<VariantsModel>();
        model.set_diff_rows(ModelRc::new(VecModel::from(vec![
            line(0, "1", "1", "iiii"),
            line(1, "", "2", "WWWW"),
            line(2, "2", "", "WWWW"),
            line(3, "", "", "3 unchanged lines"),
        ])));
        model.set_diff_open(true);
        pump(0);
        let heights: Vec<f32> = ["iiii", "Added: WWWW", "Removed: WWWW", "3 unchanged lines"]
            .into_iter()
            .map(|label| find(&ui, AccessibleRole::ListItem, label).size().height)
            .collect();
        assert!(
            heights
                .iter()
                .all(|height| (height - heights[0]).abs() < 0.01),
            "{heights:?}"
        );
        let texts: Vec<(f32, f32)> =
            ElementHandle::find_by_element_id(&ui, "VariantDiffPage::diff-text")
                .map(|text| (text.absolute_position().x, text.size().width))
                .collect();
        assert_eq!(texts.len(), 4);
        assert!(
            texts.iter().all(
                |(x, width)| (x - texts[0].0).abs() < 0.01 && (width - texts[0].1).abs() < 0.01
            ),
            "{texts:?}"
        );
    });
}
