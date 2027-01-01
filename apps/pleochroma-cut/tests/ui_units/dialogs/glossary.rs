//! The glossary dialog: its list starts anew with new words, is read with the keyboard and by
//! a screen reader, and keeps no state in its rows.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, GlossaryDialogUnit, GlossaryRow, HelpModel, click, exists, find,
    ManualState, find_id, holds_focus, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, StyledText, VecModel};
use std::rc::Rc;

fn dialog() -> GlossaryDialogUnit {
    let ui = GlossaryDialogUnit::new().expect("the unit is built");
    let rows: Vec<GlossaryRow> = (0..80)
        .map(|number| GlossaryRow {
            term: format!("Term {number:02}").into(),
            text: StyledText::from_plain_text("One line."),
            words: "One line.".into(),
        })
        .collect();
    let model = ui.global::<HelpModel>();
    model.set_manual_state(ManualState::Ready);
    model.set_glossary_rows(ModelRc::new(VecModel::from(rows)));
    model.set_glossary_total(80);
    pump(0);
    ui
}

fn first_top(ui: &GlossaryDialogUnit) -> f32 {
    find(ui, AccessibleRole::Text, "Term 00")
        .absolute_position()
        .y
}

fn at(ui: &GlossaryDialogUnit, top: f32) -> bool {
    exists(ui, "Term 00") && (first_top(ui) - top).abs() < 0.5
}

#[test]
fn a_glossary_row_reads_its_explanation() {
    on_ui_thread(|| {
        let ui = GlossaryDialogUnit::new().expect("the unit is built");
        let row = GlossaryRow {
            term: "Tier".into(),
            text: StyledText::from_markdown("A **ring** of facets.").expect("valid markdown"),
            words: "A ring of facets.".into(),
        };
        let model = ui.global::<HelpModel>();
        model.set_manual_state(ManualState::Ready);
        model.set_glossary_rows(ModelRc::new(VecModel::from(vec![row])));
        model.set_glossary_total(1);
        pump(0);
        let _ = find(&ui, AccessibleRole::Text, "A ring of facets.");
        let _ = find(&ui, AccessibleRole::Text, "Tier");
    });
}

#[test]
fn the_glossary_dialog_shows_the_state() {
    const FAILED: &str =
        "The glossary could not be loaded. Close this window and open it again to try once more.";
    on_ui_thread(|| {
        let ui = GlossaryDialogUnit::new().expect("the unit is built");
        let model = ui.global::<HelpModel>();
        model.set_manual_state(ManualState::Failed);
        pump(0);
        assert!(exists(&ui, FAILED));
        assert!(!exists(&ui, "No term matches \"\"."));
        assert!(!exists(&ui, "0 terms"));

        model.set_manual_state(ManualState::Ready);
        model.set_glossary_rows(ModelRc::new(VecModel::from(vec![GlossaryRow {
            term: "Tier".into(),
            text: StyledText::from_plain_text("One row."),
            words: "One row.".into(),
        }])));
        model.set_glossary_total(1);
        pump(0);
        let _ = find(&ui, AccessibleRole::Text, "Tier");
        assert!(exists(&ui, "1 terms"));
        assert_eq!(model.invoke_glossary_count(), "1 terms");
        assert!(!exists(&ui, FAILED));
    });
}

#[test]
fn the_glossary_does_not_blame_the_words_for_a_failed_build() {
    const LOADING: &str = "Loading the glossary...";
    const FAILED: &str =
        "The glossary could not be loaded. Close this window and open it again to try once more.";
    const NONE: &str = "No term matches \"zzz\".";
    on_ui_thread(|| {
        let ui = dialog();
        let model = ui.global::<HelpModel>();
        let rows = |count: usize| {
            let rows: Vec<GlossaryRow> = (0..count)
                .map(|number| GlossaryRow {
                    term: format!("Term {number:02}").into(),
                    text: StyledText::from_plain_text("One line."),
                    words: "One line.".into(),
                })
                .collect();
            ModelRc::new(VecModel::from(rows))
        };
        model.set_glossary_query("zzz".into());
        for (state, listed, shown, count) in [
            (ManualState::Loading, 0, Some(LOADING), Some("Loading...")),
            (ManualState::Failed, 0, Some(FAILED), None),
            (ManualState::Ready, 0, Some(NONE), Some("0 of 80 terms")),
            (ManualState::Ready, 3, None, Some("3 of 80 terms")),
        ] {
            model.set_manual_state(state);
            model.set_glossary_rows(rows(listed));
            pump(0);
            for sentence in [LOADING, FAILED, NONE] {
                assert_eq!(exists(&ui, sentence), shown == Some(sentence), "{sentence}");
            }
            if let Some(count) = count {
                assert!(exists(&ui, count), "{count}");
            } else {
                assert!(!exists(&ui, "Loading...") && !exists(&ui, "0 of 80 terms"));
            }
        }
    });
}

/// A row that moves in the model shows its own term with its own text. The text of a row is
/// told by its height.
#[test]
fn narrowing_the_glossary_shows_the_right_words() {
    const NAMES: [&str; 6] = ["Table", "Tang", "Tier", "Tilt", "Tooth", "Zircon"];
    on_ui_thread(|| {
        let ui = GlossaryDialogUnit::new().expect("the unit is built");
        let row = |term: &str, lines: usize| GlossaryRow {
            term: term.into(),
            // The test font breaks a text only at a line break, so each line brings one.
            text: StyledText::from_plain_text(&"A line of the text.\n".repeat(lines)),
            words: format!("Words of {term}").into(),
        };
        let rows = Rc::new(VecModel::from(vec![
            row("Table", 1),
            row("Tier", 3),
            row("Tilt", 6),
            row("Zircon", 1),
        ]));
        let model = ui.global::<HelpModel>();
        model.set_manual_state(ManualState::Ready);
        model.set_glossary_rows(ModelRc::from(Rc::clone(&rows)));
        model.set_glossary_total(4);
        pump(0);

        let top = |term: &str| {
            find(&ui, AccessibleRole::Text, term)
                .absolute_position()
                .y
        };
        let step = |a: &str, b: &str| top(b) - top(a);
        let table = step("Table", "Tier");
        let tier = step("Tier", "Tilt");
        let tilt = step("Tilt", "Zircon");
        assert!(table < tier && tier < tilt, "{table} {tier} {tilt}");

        // The terms stand in this order, each above the next by the height of its own text.
        let check = |listed: &[(&str, Option<f32>)]| {
            pump(0);
            for name in NAMES {
                let wanted = listed.iter().any(|&(term, _)| term == name);
                assert_eq!(exists(&ui, name), wanted, "{name}");
                assert_eq!(exists(&ui, &format!("Words of {name}")), wanted, "{name}");
            }
            for pair in listed.windows(2) {
                let (term, height) = pair[0];
                let found = step(term, pair[1].0);
                let height = height.expect("every term but the last has a height");
                assert!((found - height).abs() < 0.5, "{term}: {found} {height}");
            }
        };
        rows.remove(0);
        check(&[("Tier", Some(tier)), ("Tilt", Some(tilt)), ("Zircon", None)]);
        rows.insert(0, row("Tang", 3));
        check(&[
            ("Tang", Some(tier)),
            ("Tier", Some(tier)),
            ("Tilt", Some(tilt)),
            ("Zircon", None),
        ]);
        rows.remove(2);
        check(&[("Tang", Some(tier)), ("Tier", Some(tier)), ("Zircon", None)]);
        rows.set_row_data(1, row("Tooth", 6));
        check(&[("Tang", Some(tier)), ("Tooth", Some(tilt)), ("Zircon", None)]);
    });
}

#[test]
fn new_words_show_the_best_match_first() {
    on_ui_thread(|| {
        let ui = dialog();
        let queries = Calls::<SharedString>::default();
        ui.global::<HelpModel>().on_glossary_search(queries.sink());
        let top = first_top(&ui);

        for change in 0..4 {
            wheel(&find_id(&ui, "GlossaryDialog::term-list"), -900.0);
            pump(500);
            assert!(!exists(&ui, "Term 00") || first_top(&ui) < top, "{change}");
            match change {
                1 => keys(&ui, "Backspace"),
                3 => click(&find(&ui, AccessibleRole::Button, "Clear the Search")),
                _ => type_text(&ui, "t"),
            }
            pump(0);
            assert!(at(&ui, top), "{change}");
        }
        assert_eq!(queries.take(), ["t", "", "t", ""]);
    });
}

/// The list moves while the caret stays in the box.
#[test]
fn the_glossary_is_read_with_the_keyboard() {
    on_ui_thread(|| {
        let ui = dialog();
        let top = first_top(&ui);

        let mut presses = 0;
        while !exists(&ui, "Term 79") && presses < 60 {
            keys(&ui, "PageDown");
            presses += 1;
        }
        assert!(exists(&ui, "Term 79"));
        for _ in 0..presses {
            keys(&ui, "PageUp");
        }
        assert!(at(&ui, top));

        type_text(&ui, "ti");
        // A term further down stays on screen after one step; the first one leaves the list.
        let fourth = || {
            find(&ui, AccessibleRole::Text, "Term 03")
                .absolute_position()
                .y
        };
        let before = fourth();
        keys(&ui, "Down");
        assert!((fourth() - (before - 40.0)).abs() < 0.5);
        keys(&ui, "Up");
        assert!(at(&ui, top));
        assert_eq!(ui.global::<HelpModel>().get_glossary_query(), "ti");

        keys(&ui, "Home");
        type_text(&ui, "x");
        assert_eq!(ui.global::<HelpModel>().get_glossary_query(), "xti");
        assert!(at(&ui, top));

        for _ in 0..10 {
            if holds_focus(&ui, "SearchBox::clear") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, "SearchBox::clear"));
        keys(&ui, "End");
        assert!(exists(&ui, "Term 79"));
        keys(&ui, "Home");
        assert!(at(&ui, top));
        keys(&ui, "A");
        assert!(at(&ui, top));
    });
}
