//! The typed tier note on the printed sheets: the section lines, the HTML page and the PDF.

use super::{
    SheetDetails, SheetLayout, SheetMaterials, cutting_sheet_pdf,
    html::{cutting_sheet_html, html_escape},
    pdf::test_reader::all_texts,
    tests::round_brilliant_design,
};
use pleochroma_cut_core::{Design, with_typed_note};

/// The instruction column of every section line of `design`'s sheet.
fn instructions(design: &Design) -> Vec<String> {
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    layout
        .pavilion_lines()
        .into_iter()
        .chain(layout.crown_lines())
        .map(|line| line.instruction)
        .collect()
}

#[test]
fn one_section_line_gets_the_note_and_a_blank_note_changes_nothing() {
    let mut design = round_brilliant_design();
    let plain = instructions(&design);
    design.tier_notes.insert(0, " \t ".to_owned());
    assert_eq!(instructions(&design), plain);

    design.tier_notes.insert(0, "Polish twice".to_owned());
    let noted = instructions(&design);
    assert_eq!(noted.len(), plain.len());
    let changed: Vec<_> = noted
        .iter()
        .zip(&plain)
        .filter(|(after, before)| after != before)
        .collect();
    assert_eq!(changed.len(), 1);
    assert_eq!(
        changed[0].0,
        &with_typed_note(changed[0].1, Some("Polish twice"))
    );
}

#[test]
fn the_html_sheet_escapes_the_note() {
    let mut design = round_brilliant_design();
    design
        .tier_notes
        .insert(0, "stop <here> & \"look\"".to_owned());
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert!(html.contains(&html_escape("stop <here> & \"look\"")), "{html}");
    assert!(!html.contains("<here>"));
}

/// A long note wraps in the instruction column, and the page break counts its lines.
#[test]
fn the_pdf_prints_the_note_and_continues_a_long_one_on_a_new_page() {
    let mut design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    design.tier_notes.insert(0, "Zq7polish".to_owned());
    let texts = |design: &Design| {
        let pdf = cutting_sheet_pdf(design, &solved, SheetMaterials::default())
            .expect("the stone closes");
        all_texts(&pdf.bytes)
    };
    let short = texts(&design);
    assert!(short.iter().any(|text| text.contains("Zq7polish")));
    assert!(!short.iter().any(|text| text.contains("continued")));

    design
        .tier_notes
        .insert(0, format!("{}Zq7end", "slowly ".repeat(600)));
    let long = texts(&design);
    assert!(long.iter().any(|text| text.contains("continued")));
    assert!(long.iter().any(|text| text.contains("Zq7end")));
}
