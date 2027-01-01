//! The Trials view as a unit: the card of the picked trial and the picked row's hint print what
//! they are given, the note is a typed draft, and the row takes the keyboard when the card goes
//! with it.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, TrialCellItem, TrialFigureGroup, TrialFigureRow, TrialRow,
    TrialsModel, TrialsViewUnit, TypedDrafts, click, exists, find, focus_path, holds_focus,
    keyboard_is_held, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// A row of the list as Rust hands it to the view.
fn row(number: i32, label: &str) -> TrialRow {
    TrialRow {
        number,
        label: label.into(),
        origin: "Manual".into(),
        ..TrialRow::default()
    }
}

/// The accessible description of the list item labelled `label`.
fn description(ui: &TrialsViewUnit, label: &str) -> Option<String> {
    find(ui, AccessibleRole::ListItem, label)
        .accessible_description()
        .map(|text| text.to_string())
}

#[test]
fn the_sort_segments_say_what_they_sort_by() {
    on_ui_thread(|| {
        let ui = TrialsViewUnit::new().expect("the unit is built");
        ui.global::<TrialsModel>()
            .set_sort_options(ModelRc::new(VecModel::from(vec![
                SharedString::from("Number"),
                SharedString::from("Brilliance"),
            ])));
        pump(0);
        for (label, sentence) in [
            ("Number", "List the trials in the order they were kept."),
            ("Brilliance", "Sort the trials by Brilliance."),
        ] {
            assert_eq!(
                find(&ui, AccessibleRole::RadioButton, label)
                    .accessible_description()
                    .as_deref(),
                Some(sentence),
                "{label}"
            );
        }
    });
}

#[test]
fn the_card_prints_the_text_it_is_given() {
    on_ui_thread(|| {
        let ui = TrialsViewUnit::new().expect("the unit is built");
        let trials = ui.global::<TrialsModel>();
        trials.set_rows(ModelRc::new(VecModel::from(vec![
            row(1, "First trial"),
            row(2, "P1 41.00 \u{2192} 41.50"),
        ])));
        trials.set_selected(2);
        trials.set_selected_label("Trial 2: P1".into());
        ui.global::<EditorModel>().set_enabled(true);

        trials.set_selected_preview("shown on the stone".into());
        trials.set_selected_hint("Hint A".into());
        pump(0);
        assert!(exists(&ui, "shown on the stone"));
        assert_eq!(
            description(&ui, "Trial 2, P1 41.00 \u{2192} 41.50, Manual").as_deref(),
            Some("Hint A")
        );
        assert_eq!(
            description(&ui, "Trial 1, First trial, Manual").as_deref(),
            Some("Click to preview this trial on the stone.")
        );

        trials.set_selected_preview("".into());
        pump(0);
        assert!(!exists(&ui, "shown on the stone"));
        assert!(exists(&ui, "Trial 2: P1"));
    });
}

/// A unit whose draft store shows the saved text, with one row per number.
fn trials(numbers: &[i32]) -> (TrialsViewUnit, Rc<VecModel<TrialRow>>) {
    let ui = TrialsViewUnit::new().expect("the unit is built");
    ui.global::<TypedDrafts>().on_text(|_, saved, _| saved);
    ui.global::<EditorModel>().set_enabled(true);
    let rows = Rc::new(VecModel::from(
        numbers
            .iter()
            .map(|&number| row(number, &format!("Label {number}")))
            .collect::<Vec<_>>(),
    ));
    ui.global::<TrialsModel>()
        .set_rows(ModelRc::from(Rc::clone(&rows)));
    (ui, rows)
}

/// Presses Tab until `done` holds, at most 60 times.
fn tab_until(ui: &TrialsViewUnit, done: impl Fn(&TrialsViewUnit) -> bool) {
    for _ in 0..60 {
        if done(ui) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("Tab never arrived: {:?}", focus_path(ui));
}

fn tab_to(ui: &TrialsViewUnit, id: &str) {
    tab_until(ui, |ui| holds_focus(ui, id));
}

fn tab_to_part(ui: &TrialsViewUnit, part: &str) {
    tab_until(ui, |ui| focus_path(ui).iter().any(|name| name == part));
}

#[test]
fn the_note_field_stages_what_is_typed_and_counts_it() {
    on_ui_thread(|| {
        let ui = TrialsViewUnit::new().expect("the unit is built");
        let drafts = ui.global::<TypedDrafts>();
        drafts.on_text(|_, saved, _| saved);
        let staged = Calls::<(SharedString, SharedString, SharedString)>::default();
        let sink = staged.sink();
        drafts.on_stage(move |id, text, saved| sink((id, text, saved)));
        ui.global::<EditorModel>().set_enabled(true);
        let model = ui.global::<TrialsModel>();
        model.set_rows(ModelRc::new(VecModel::from(vec![
            row(1, "One"),
            row(2, "Two"),
            row(3, "Three"),
        ])));
        model.set_note_limit(200);
        model.set_selected_note("old".into());
        model.set_selected(1);
        pump(0);
        assert!(exists(&ui, "3 of 200 characters"));

        click(&find(&ui, AccessibleRole::TextInput, "Trial Note"));
        keys(&ui, "End");
        type_text(&ui, " x");
        let last = staged.take().pop().expect("typing stages");
        assert_eq!(
            (last.0.as_str(), last.1.as_str(), last.2.as_str()),
            ("trial-note:1", "old x", "old")
        );
        assert!(exists(&ui, "5 of 200 characters"));

        drafts.on_text(|_, _, _| "a".repeat(201).into());
        drafts.set_revision(1);
        pump(0);
        assert!(exists(&ui, "201 of 200 characters"));
        assert!(!exists(&ui, "Only the first 200 characters are kept."));

        drafts.on_problem(|_, _| "Use a shorter note.".into());
        drafts.set_revision(2);
        pump(0);
        assert!(exists(&ui, "Use a shorter note."));
        assert!(!exists(&ui, "201 of 200 characters"));
    });
}

#[test]
fn trial_chips_and_row_keys_both_choose_their_trial() {
    on_ui_thread(|| {
        let (ui, rows) = trials(&[1, 2]);
        let model = ui.global::<TrialsModel>();
        model.set_columns(ModelRc::new(VecModel::from(vec![SharedString::from(
            "Brilliance",
        )])));
        for (index, reading) in [(0, "80"), (1, "90")] {
            let mut item = rows.row_data(index).expect("a trial exists");
            item.cells = ModelRc::new(VecModel::from(vec![TrialCellItem {
                text: reading.into(),
                tooltip: "Table-up brilliance.".into(),
                ..TrialCellItem::default()
            }]));
            rows.set_row_data(index, item);
        }
        let selected = Calls::<i32>::default();
        model.on_select(selected.sink());
        pump(0);
        for (name, number) in [("Brilliance 80", 1), ("Brilliance 90", 2)] {
            click(&find(&ui, AccessibleRole::Text, name));
            pump(0);
            assert_eq!(selected.take(), [number]);
        }

        let mut reached = Vec::new();
        for _ in 0..60 {
            keys(&ui, "Tab");
            if holds_focus(&ui, "TrialLine::row-focus") {
                keys(&ui, "Space");
                reached.extend(selected.take());
            }
            if reached.contains(&1) && reached.contains(&2) {
                break;
            }
        }
        assert!(reached.contains(&1) && reached.contains(&2), "{reached:?}");

        ui.global::<EditorModel>().set_enabled(false);
        pump(0);
        keys(&ui, "Return");
        click(&find(&ui, AccessibleRole::Text, "Brilliance 80"));
        assert_eq!(selected.take(), [] as [i32; 0]);
    });
}

/// The row of the trial takes the keyboard and Space picks it.
fn assert_row_holds(ui: &TrialsViewUnit, selected: &Calls<i32>, number: i32, case: &str) {
    pump(0);
    assert!(
        holds_focus(ui, "TrialLine::row-focus"),
        "{case}: {:?}",
        focus_path(ui)
    );
    selected.clear();
    keys(ui, "Space");
    assert_eq!(selected.take(), [number], "{case}");
}

/// Trials 1, 2 and 3 with trial 2 picked, and the calls of `select`.
fn picked_two() -> (TrialsViewUnit, Rc<VecModel<TrialRow>>, Calls<i32>) {
    let (ui, rows) = trials(&[1, 2, 3]);
    let selected = Calls::<i32>::default();
    let model = ui.global::<TrialsModel>();
    model.on_select(selected.sink());
    model.set_selected(2);
    pump(0);
    (ui, rows, selected)
}

/// Unpicks from outside the view, as a click on the picked row or an Undo does.
fn unpick(ui: &TrialsViewUnit) {
    ui.global::<TrialsModel>().set_selected(-1);
}

#[test]
fn the_row_takes_the_keyboard_when_the_card_takes_it_away() {
    on_ui_thread(|| {
        let (ui, _rows, selected) = picked_two();
        let weak = ui.as_weak();
        ui.global::<TrialsModel>().on_restore(move || {
            unpick(&weak.upgrade().expect("the unit is there"));
        });
        tab_to(&ui, "TrialsView::restore-button");
        keys(&ui, "Return");
        assert_row_holds(&ui, &selected, 2, "Restore");

        let (ui, rows, selected) = picked_two();
        let weak = ui.as_weak();
        ui.global::<TrialsModel>().on_delete(move || {
            rows.remove(1);
            unpick(&weak.upgrade().expect("the unit is there"));
            3
        });
        tab_to(&ui, "TrialsView::delete-button");
        keys(&ui, "Return");
        assert_row_holds(&ui, &selected, 3, "Delete");

        let (ui, _rows, selected) = picked_two();
        tab_to(&ui, "TrialsView::compare-button");
        unpick(&ui);
        assert_row_holds(&ui, &selected, 2, "unpicked from outside");

        let (ui, _rows, selected) = picked_two();
        tab_to_part(&ui, "LineEditBase::text-input");
        unpick(&ui);
        assert_row_holds(&ui, &selected, 2, "note field");

        let (ui, _rows, selected) = picked_two();
        ui.global::<TrialsModel>().set_pattern_missing(true);
        pump(0);
        tab_to_part(&ui, "R3Link");
        unpick(&ui);
        assert_row_holds(&ui, &selected, 2, "link");

        let (ui, rows) = trials(&[2]);
        ui.global::<TrialsModel>().set_selected(2);
        pump(0);
        let weak = ui.as_weak();
        ui.global::<TrialsModel>().on_delete(move || {
            rows.remove(0);
            unpick(&weak.upgrade().expect("the unit is there"));
            -1
        });
        tab_to(&ui, "TrialsView::delete-button");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(focus_path(&ui), Vec::<String>::new(), "nothing is left");
    });
}

#[test]
fn a_card_that_goes_without_the_keyboard_moves_nothing() {
    on_ui_thread(|| {
        // A click on Restore takes no keyboard: the field keeps it.
        for (tabbed_first, typed) in [(false, "a"), (true, "b")] {
            let (ui, _rows, _selected) = picked_two();
            let weak = ui.as_weak();
            ui.global::<TrialsModel>().on_restore(move || {
                unpick(&weak.upgrade().expect("the unit is there"));
            });
            if tabbed_first {
                tab_to(&ui, "TrialsView::restore-button");
            }
            click(&find(&ui, AccessibleRole::TextInput, "Elsewhere"));
            if tabbed_first {
                unpick(&ui);
            } else {
                click(&find(&ui, AccessibleRole::Button, "Restore"));
            }
            pump(0);
            type_text(&ui, typed);
            let field = find(&ui, AccessibleRole::TextInput, "Elsewhere");
            assert_eq!(field.accessible_value().as_deref(), Some(typed));
        }

        // Another trial is picked: the card stays and keeps the keyboard.
        let (ui, _rows, _selected) = picked_two();
        let restored = Calls::<()>::default();
        let sink = restored.sink();
        ui.global::<TrialsModel>().on_restore(move || sink(()));
        tab_to(&ui, "TrialsView::restore-button");
        ui.global::<TrialsModel>().set_selected(3);
        pump(0);
        assert!(!holds_focus(&ui, "TrialLine::row-focus"));
        keys(&ui, "Return");
        assert_eq!(restored.take().len(), 1);

        // A row that is not on screen does not take the keyboard later.
        let numbers: Vec<i32> = (1..=40).collect();
        let (ui, _rows) = trials(&numbers);
        ui.global::<TrialsModel>().set_selected(40);
        pump(0);
        tab_to(&ui, "TrialsView::restore-button");
        unpick(&ui);
        pump(0);
        pump(100);
        pump(100);
        // The walk with Tab may have scrolled the list by a part of a row, which puts the middle
        // of the first row above it: the wheel turns over a row further down.
        let inside = find(&ui, AccessibleRole::ListItem, "Trial 5, Label 5, Manual");
        wheel(&inside, -5000.0);
        pump(500);
        assert!(exists(&ui, "Trial 40, Label 40, Manual"));
        assert!(!keyboard_is_held(&ui));

        // A locked view moves nothing.
        let (ui, _rows, _selected) = picked_two();
        tab_to(&ui, "TrialsView::restore-button");
        ui.global::<EditorModel>().set_enabled(false);
        unpick(&ui);
        pump(0);
        assert!(!keyboard_is_held(&ui));
    });
}

#[test]
fn the_card_shows_the_heading_and_the_legend_rust_gives() {
    on_ui_thread(|| {
        let (ui, _rows) = trials(&[1]);
        let model = ui.global::<TrialsModel>();
        model.set_selected(1);
        model.set_selected_figures(ModelRc::new(VecModel::from(vec![TrialFigureGroup {
            title: "Table up".into(),
            rows: ModelRc::new(VecModel::from(vec![TrialFigureRow {
                label: "Scintillation".into(),
                value: "50 %".into(),
                ..TrialFigureRow::default()
            }])),
        }])));
        model.set_figures_against("VS START".into());
        model.set_legend_text("How to read".into());
        pump(0);
        assert!(exists(&ui, "VS START"));
        assert!(exists(&ui, "How to read"));
        assert!(!exists(&ui, "VS BASELINE"));

        model.set_rows(ModelRc::new(VecModel::<TrialRow>::default()));
        assert_eq!(model.get_rows().row_count(), 0);
        pump(0);
        assert!(!exists(&ui, "How to read"));
    });
}
