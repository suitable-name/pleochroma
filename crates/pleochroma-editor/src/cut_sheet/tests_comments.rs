//! Imported ASC records belong in the design, but only the cutter's notes go on the sheet.

use super::{
    SheetDetails, SheetMaterials, cutting_sheet_html_with, cutting_sheet_pdf_with,
    cutting_sheet_text_with, pdf::test_reader::all_texts, tests::round_brilliant_design,
};
use pleochroma_cut_core::{Design, design::ConcaveTier, native::DesignMetadata};
use pleochroma_vault::local::{SourceStamp, format_source_stamp};

const FACET: &str = "Groove  -42.00  00 02  [concave tier]";
const TOOL: &str = "CYL  +90.00 deg  X = 0.000, Y = 0.120, Z = 0.200  D/W = 0.250, reciprocating  \
                    [concave tier]";

fn source_stamp() -> Vec<String> {
    format_source_stamp(&SourceStamp {
        entry_id: 73,
        catalogue_id: Some("test-catalogue".to_string()),
        design_uuid: Some("7d25ec72-1923-5342-af94-1ea131bc1ef5".to_string()),
    })
}

fn assert_printed_comments(design: &Design, expected: &[&str]) {
    let original = design.meta.footnotes.clone();
    let details = SheetDetails::from_design(design);
    assert_eq!(details.comments, expected);
    let solved = design.solve().expect("round brilliant solves");
    let text = cutting_sheet_text_with(design, &solved, SheetMaterials::default(), &details)
        .expect("text sheet");
    let html = cutting_sheet_html_with(design, &solved, None, SheetMaterials::default(), &details)
        .expect("HTML sheet");
    let pdf = cutting_sheet_pdf_with(design, &solved, SheetMaterials::default(), &details)
        .expect("PDF sheet");
    let texts = all_texts(&pdf.bytes);
    assert_eq!(design.meta.footnotes, original);

    let text_block = text.split_once("\nComments\n");
    let html_block = html.split_once("<h2 class=\"block\">Comments</h2>\n");
    let heading = texts.iter().position(|line| line == "Comments");
    let pavilion = texts
        .iter()
        .position(|line| line == "Pavilion")
        .expect("PDF rows");
    assert!(text.contains("\nPavilion\n"));
    assert!(html.contains("Pavilion"));
    if expected.is_empty() {
        assert!(text_block.is_none());
        assert!(html_block.is_none());
        assert!(heading.is_none());
        return;
    }

    let (_, after) = text_block.expect("text comments");
    let (comments, _) = after.split_once("\n\nPavilion\n").expect("text rows");
    assert_eq!(
        comments.lines().map(str::trim).collect::<Vec<_>>(),
        expected
    );

    let (_, after) = html_block.expect("HTML comments");
    let (comments, _) = after
        .split_once("</section>")
        .expect("end of HTML comments");
    let paragraphs: Vec<_> = expected
        .iter()
        .map(|line| format!("<p>{line}</p>"))
        .collect();
    assert_eq!(comments.lines().collect::<Vec<_>>(), paragraphs);

    assert_eq!(
        &texts[heading.expect("PDF comments") + 1..pavilion],
        expected
    );
}

#[test]
fn sheets_print_only_the_three_user_comments_in_order() {
    let mut design = round_brilliant_design();
    let notes = [
        "Cut dry.",
        "Mind the table.",
        "Read [concave tier] carefully.",
    ];
    design.meta.footnotes = vec![notes[0].to_string()];
    design.meta.footnotes.extend(source_stamp());
    design
        .meta
        .footnotes
        .extend([FACET, notes[1], notes[2]].map(str::to_string));
    assert_printed_comments(&design, &notes);
}

#[test]
fn generated_records_alone_leave_no_comments_heading() {
    let mut design = round_brilliant_design();
    assert_eq!(design.concave_tiers, [] as [ConcaveTier; 0]);
    design.meta.footnotes = source_stamp();
    design
        .meta
        .footnotes
        .extend([format!("  {FACET}  "), TOOL.to_string()]);
    assert_printed_comments(&design, &[]);
}

#[test]
fn legacy_entry_stamp_leaves_malformed_ids_and_single_space_markers_alone() {
    let mut design = round_brilliant_design();
    let notes = [
        "Pleochroma-Source-Entry-Id: check later",
        "See [concave tier]",
    ];
    design.meta.footnotes = format_source_stamp(&SourceStamp {
        entry_id: 17,
        catalogue_id: None,
        design_uuid: None,
    });
    design.meta.footnotes.extend(notes.map(str::to_string));
    assert_eq!(SheetDetails::from_design(&design).comments, notes);
}

#[test]
fn only_exact_legacy_lines_for_live_tiers_are_hidden() {
    let mut design = Design::concave_fixture();
    let facet = "Groove  -42.00  0 2 4 6 8 10 12 14";
    let tool = "CYL  0.00°  X = 0.000, Y = 0.150, Z = 0.030  D/W = 0.250, reciprocating";
    let note = format!("{facet}  check depth");
    design.meta.footnotes = vec![facet.to_string(), note.clone(), tool.to_string()];
    assert_eq!(SheetDetails::from_design(&design).comments, [note]);
    let mut planar = round_brilliant_design();
    planar.meta.footnotes = design.meta.footnotes;
    assert_eq!(
        SheetDetails::from_design(&planar).comments,
        planar.meta.footnotes
    );
}

#[test]
fn native_notes_are_appended_without_filtering_record_shaped_text() {
    let mut design = round_brilliant_design();
    let stamp = source_stamp();
    design.meta.footnotes = vec!["Cut dry.".to_string(), stamp[0].clone(), FACET.to_string()];
    let metadata = DesignMetadata {
        notes: format!("{}\n\n{FACET}", stamp[0]),
        ..DesignMetadata::default()
    };
    let details = SheetDetails::from_metadata(&design, &metadata, "");
    assert_eq!(details.comments, ["Cut dry.", stamp[0].as_str(), FACET]);
}
