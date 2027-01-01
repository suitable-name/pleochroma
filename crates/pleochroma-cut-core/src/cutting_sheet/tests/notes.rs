//! The note the cutter typed for a tier, on the sheet's rows and in its text.

use super::{super::sheet::with_typed_note, round_brilliant_design};

#[test]
fn the_instruction_ends_as_a_sentence_before_the_note() {
    for (instruction, note, expected) in [
        ("Meet P1", Some(" Polish twice "), "Meet P1. Polish twice"),
        ("Set stone size.", Some("Go slowly"), "Set stone size. Go slowly"),
        ("Meet P1 (Frosted)", Some("why?"), "Meet P1 (Frosted). why?"),
        ("", Some("Polish twice"), "Polish twice"),
        ("Meet P1", None, "Meet P1"),
        ("Meet P1", Some("  "), "Meet P1"),
    ] {
        assert_eq!(
            with_typed_note(instruction, note),
            expected,
            "{instruction:?} {note:?}"
        );
    }
}

#[test]
fn a_row_carries_the_typed_note_and_the_text_sheet_prints_it() {
    let mut design = round_brilliant_design();
    let solved = design.solve().expect("the standard design solves");
    let plain = design.try_cutting_sheet(&solved).expect("aligned masts");

    design.tier_notes.insert(0, "  ".to_owned());
    let blank = design.try_cutting_sheet(&solved).expect("aligned masts");
    assert_eq!(blank, plain, "a blank note is no note");

    design.tier_notes.insert(0, " Polish twice ".to_owned());
    let noted = design.try_cutting_sheet(&solved).expect("aligned masts");
    let rows: Vec<_> = noted.rows.iter().filter(|row| row.note.is_some()).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].note.as_deref(), Some("Polish twice"));
    let printed = with_typed_note(&rows[0].instruction(), Some("Polish twice"));
    let text = noted.to_text();
    assert!(text.contains(&format!("meet: {printed}")), "{text}");
    assert_eq!(text.matches("Polish twice").count(), 1, "{text}");
}
