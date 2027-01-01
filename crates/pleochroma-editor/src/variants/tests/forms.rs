//! The forms, the branch book and the text comparison.

use super::{
    super::{
        branch::Branch,
        diff::{self, compare_designs, diff_view, failure_view},
        form::{self, Form},
    },
    UUID_A, UUID_B, entry, round_brilliant, steeper_crown, unsolvable_design,
};
use crate::raw_text::diff_lines;

// --- the forms -----------------------------------------------------------------------------

#[test]
fn each_form_has_its_own_code_and_the_closed_form_is_the_default() {
    assert_eq!(Form::default(), Form::Closed);
    assert_eq!(Form::Closed.code(), 0);
    assert_eq!(
        Form::Save {
            position: None,
            revision: None,
            design: (UUID_A.to_owned(), 0),
            offered: String::new(),
        }
        .code(),
        1
    );
    assert_eq!(Form::Rename(3).code(), 2);
    assert_eq!(Form::Note(3).code(), 3);
    assert_eq!(Form::Delete(3).code(), 4);
}

#[test]
fn the_save_form_corrects_its_offer_until_the_cutter_changes_it() {
    let mut form = Form::Save {
        position: None,
        revision: None,
        design: (UUID_A.to_owned(), 0),
        offered: "Variant 1".to_owned(),
    };
    let one = [entry(1, "Variant 1", 10, None, None)];
    assert_eq!(
        form.corrected_offer("Variant 1", &one),
        Some("Variant 2".to_owned())
    );
    assert!(matches!(&form, Form::Save { offered, .. } if offered == "Variant 2"));
    assert_eq!(form.corrected_offer("Variant 2", &one), None);
    assert_eq!(form.corrected_offer("Mine", &[]), None);
    assert!(matches!(&form, Form::Save { offered, .. } if offered == "Variant 2"));
    assert_eq!(form.corrected_offer("", &one), None);
    assert_eq!(Form::Rename(3).corrected_offer("Variant 1", &one), None);
    assert_eq!(Form::Closed.corrected_offer("Variant 1", &one), None);
}

#[test]
fn the_save_form_says_which_design_it_keeps() {
    let now = form::save_view(None, "Variant 1".to_owned());
    assert_eq!(now.name, "Variant 1");
    assert_eq!(now.note, "");
    assert_eq!(now.hint, "Keeps the design as it is now.");
    let start = form::save_view(Some((0, "")), "Variant 2".to_owned());
    assert!(start.hint.contains("at the start"), "{}", start.hint);
    let step = form::save_view(Some((3, "Set P1 angle to 41.0 degrees")), "V".to_owned());
    assert!(step.hint.contains("step 3"), "{}", step.hint);
    assert!(
        step.hint.contains("Set P1 angle to 41.0 degrees"),
        "{}",
        step.hint
    );
}

#[test]
fn the_other_forms_start_from_the_variant() {
    let variant = entry(5, "Steeper", 100, None, Some("Crown 37"));
    let rename = form::rename_view(&variant);
    assert_eq!(rename.name, "Steeper");
    assert_eq!(rename.ok, "Rename");
    let note = form::note_view(&variant);
    assert_eq!(note.note, "Crown 37");
    assert!(note.title.contains("Steeper"), "{}", note.title);
    let delete = form::delete_view(&variant);
    assert_eq!(delete.ok, "Delete");
    assert!(delete.hint.contains("Steeper"), "{}", delete.hint);
    assert!(delete.hint.contains("cannot be undone"), "{}", delete.hint);
    assert!(
        delete.hint.contains("current design is not changed"),
        "{}",
        delete.hint
    );
}

// --- the branch book -----------------------------------------------------------------------

#[test]
fn a_branch_belongs_to_one_design_and_one_opening() {
    let mut branch = Branch::default();
    assert_eq!(branch.get(UUID_A, 0), None);
    branch.set(UUID_A, 0, 7);
    assert_eq!(branch.get(UUID_A, 0), Some(7));
    // Another design, or the same file opened again, has none.
    assert_eq!(branch.get(UUID_B, 0), None);
    assert_eq!(branch.get(UUID_A, 1), None);
    // The newest wins.
    branch.set(UUID_A, 0, 9);
    assert_eq!(branch.get(UUID_A, 0), Some(9));
}

#[test]
fn deleting_the_branch_variant_forgets_it_and_other_deletes_do_not() {
    let mut branch = Branch::default();
    branch.set(UUID_A, 2, 7);
    branch.forget(8);
    assert_eq!(branch.get(UUID_A, 2), Some(7));
    branch.forget(7);
    assert_eq!(branch.get(UUID_A, 2), None);
}

// --- the text comparison -------------------------------------------------------------------

#[test]
fn the_same_text_is_reported_as_the_same() {
    let text = "a\nb\nc\n";
    let view = diff_view("One", "Two", &diff_lines(text, text));
    assert!(
        view.summary
            .starts_with("The cutting instructions are the same."),
        "{}",
        view.summary
    );
    assert!(view.rows.iter().all(|row| row.kind == 0));
    assert_eq!(view.title, diff::title("One", "Two"));
}

#[test]
fn changed_lines_are_marked_and_long_unchanged_runs_are_folded() {
    let old = (1..=20)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let new = old.replace("line 10\n", "line ten\n");
    let view = diff_view("Before", "After", &diff_lines(&old, &new));
    let kinds: Vec<i32> = view.rows.iter().map(|row| row.kind).collect();
    assert!(kinds.contains(&1), "an added line: {kinds:?}");
    assert!(kinds.contains(&2), "a removed line: {kinds:?}");
    assert!(kinds.contains(&3), "a folded run: {kinds:?}");
    let added = view.rows.iter().find(|row| row.kind == 1).unwrap();
    assert_eq!(added.text, "line ten");
    assert_eq!(added.old_line, "");
    assert_eq!(added.new_line, "10");
    let removed = view.rows.iter().find(|row| row.kind == 2).unwrap();
    assert_eq!(removed.text, "line 10");
    assert_eq!(removed.old_line, "10");
    assert_eq!(removed.new_line, "");
    assert!(view.summary.contains("\"After\""), "{}", view.summary);
    assert!(view.summary.contains("\"Before\""), "{}", view.summary);
}

#[test]
fn the_cutting_instructions_of_two_designs_are_compared() {
    let view = compare_designs(
        (&round_brilliant(), "Current design"),
        (&steeper_crown(), "Steeper"),
        &[],
    );
    assert!(
        view.rows.iter().any(|row| row.kind == 1),
        "{:?}",
        view.summary
    );
    assert!(
        view.rows.iter().any(|row| row.kind == 2),
        "{:?}",
        view.summary
    );
    assert!(view.summary.contains("added"), "{}", view.summary);
    // The same design twice is the same.
    let same = compare_designs(
        (&round_brilliant(), "Current design"),
        (&round_brilliant(), "Copy"),
        &[],
    );
    assert!(
        same.summary
            .starts_with("The cutting instructions are the same."),
        "{}",
        same.summary
    );
}

#[test]
fn the_text_comparison_shows_published_cheater_indices() {
    let original = round_brilliant();
    let crown_main = original
        .tiers
        .iter()
        .position(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier");
    let mut shifted = original.clone();
    // 1.875 degrees moves each Crown Main index by half a tooth on this 96 gear.
    shifted.cheater_offsets_deg.insert(crown_main, 1.875);

    let view = compare_designs((&original, "Original"), (&shifted, "Shifted"), &[]);
    for (kind, expected) in [
        (2, "0 n Crown_Main 12 24 36 48 60 72 84"),
        (1, "0.5 n Crown_Main 12.5 24.5 36.5 48.5 60.5 72.5 84.5"),
    ] {
        let row = view
            .rows
            .iter()
            .find(|row| row.kind == kind && row.text.starts_with("a 34.5 "))
            .expect("the Crown Main tier changed in the comparison");
        let fields = row.text.splitn(4, ' ').nth(3).unwrap();
        assert_eq!(fields.split(" G ").next().unwrap(), expected);
    }

    let same = compare_designs((&shifted, "Shifted"), (&shifted, "Copy"), &[]);
    assert!(
        same.summary
            .starts_with("The cutting instructions are the same."),
        "{}",
        same.summary
    );
    assert_ne!(same.rows, [] as [diff::DiffLine; 0]);
    assert!(same.rows.iter().all(|row| row.kind == 0));
}

#[test]
fn a_design_that_does_not_solve_gives_a_view_that_says_so() {
    let view = compare_designs(
        (&round_brilliant(), "Current design"),
        (&unsolvable_design(), "Broken"),
        &[],
    );
    assert_eq!(view.rows.len(), 0);
    assert!(view.summary.contains("\"Broken\""), "{}", view.summary);
    assert!(view.summary.contains("does not solve"), "{}", view.summary);
    let plain = failure_view("A", "B", "Nothing to show.");
    assert_eq!(plain.summary, "Nothing to show.");
    assert_eq!(plain.rows.len(), 0);
}
