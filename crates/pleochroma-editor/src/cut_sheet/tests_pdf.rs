//! Tests for the PDF sheet ([`super::pdf`]): the file's shape, its text, its pages and its
//! determinism, on the same fixtures as the HTML sheet. [`super::pdf::test_reader`] reads the
//! page text from `ActualText` spans and the embedded fonts' `ToUnicode` maps.

use super::{
    SheetDetails, SheetLayout, SheetMaterials, VECTOR_VIEW_HEIGHT, VECTOR_VIEW_WIDTH,
    cutting_sheet_pdf, cutting_sheet_pdf_with,
    pdf::{
        sheet_pages, sheet_pdf, sheet_pdf_measured,
        test_reader::{all_texts, count, pdf_ops},
        view_scale,
    },
    pdf_font::Typesetter,
    render_vector_cut_views,
    tests::round_brilliant_design,
};
use crate::ri_range::{RiSource, RiStatement};
use pleochroma_cut_core::Design;
use pleochroma_solid::diagram2d::MIN_PRINT_PT;

mod overflow;

/// Whether `bytes` contains `needle`.
fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    count(bytes, needle) > 0
}

/// Whether some text of the sheet is exactly `text`.
fn has_text(texts: &[String], text: &str) -> bool {
    texts.iter().any(|candidate| candidate == text)
}

/// The round brilliant is one PDF page: a PDF file, one page in its tree, the title and both
/// section headings as text read back through the `ToUnicode` map, both weights of the font
/// embedded and no standard font.
#[test]
fn the_round_brilliant_is_a_one_page_pdf_with_its_title_and_sections() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: "Round Test".to_string(),
        ..SheetDetails::default()
    };
    let pdf = cutting_sheet_pdf_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the stone closes")
        .bytes;
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(contains(&pdf, b"%%EOF"));
    assert!(contains(&pdf, b"/Count 1"), "one page");
    let texts = all_texts(&pdf);
    assert!(has_text(&texts, "Round Test"), "the title");
    assert!(has_text(&texts, "Pavilion"));
    assert!(has_text(&texts, "Crown"));
    assert!(has_text(&texts, "Facet Data"));
    assert!(contains(&pdf, b"NotoSans-Bold"));
    assert!(!contains(&pdf, b"/Helvetica"));
    assert!(!contains(&pdf, b"/WinAnsiEncoding"));
    assert_eq!(count(&pdf, b"/FontFile2"), 2, "both weights are embedded");
    assert!(
        !texts.iter().any(|text| text.contains("continued")),
        "no continuation page"
    );

    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    let views = render_vector_cut_views(
        &design,
        &solved,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        view_scale(&layout).expect("the fonts open"),
    )
    .expect("the stone closes");
    assert_eq!(
        sheet_pages(&layout, &views)
            .expect("the fonts are cut")
            .len(),
        1
    );
}

/// The index lists print index 0 as the gear's tooth count in the PDF too, and the angle and
/// code columns are there as text.
#[test]
fn the_pdf_rows_carry_the_template_columns() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let pdf =
        cutting_sheet_pdf(&design, &solved, SheetMaterials::default()).expect("the stone closes");
    let texts = all_texts(&pdf.bytes);
    assert!(has_text(&texts, "96-12-24-36-48-60-72-84"));
    assert!(!texts.iter().any(|text| text.starts_with("00-12-24")));
    assert!(has_text(&texts, "Table"));
    assert!(has_text(&texts, "Culet"));
    // The degree sign is a glyph of the font like any other: `41.00°` reads back whole.
    assert!(has_text(&texts, "41.00\u{b0}"));
}

/// The same design gives the same bytes: no date, no document ID.
#[test]
fn the_pdf_is_deterministic() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let first =
        cutting_sheet_pdf(&design, &solved, SheetMaterials::default()).expect("the stone closes");
    let second =
        cutting_sheet_pdf(&design, &solved, SheetMaterials::default()).expect("the stone closes");
    assert_eq!(first, second);
    assert!(!contains(&first.bytes, b"/CreationDate"));
    assert!(!contains(&first.bytes, b"/ID"));
}

/// A long comment block pushes the sheet onto a second page; the template still draws both
/// sections.
#[test]
fn a_long_sheet_runs_onto_further_pages() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let mut layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let views = render_vector_cut_views(
        &design,
        &solved,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        view_scale(&layout).expect("the fonts open"),
    )
    .expect("the stone closes");
    // Sixty comment lines push the sections down past the first page.
    layout.details.comments = (0..60).map(|i| format!("Comment line {i}.")).collect();
    let (pdf, _) = sheet_pdf(
        &layout,
        move |_| Ok(views),
        Typesetter::new().expect("the fonts open"),
    )
    .expect("the fonts are cut");
    let pages = pdf_ops(&pdf);
    assert!(pages.len() > 1, "{} pages", pages.len());
    let texts = all_texts(&pdf);
    assert!(has_text(&texts, "Comment line 59."));
    assert!(texts.iter().any(|text| text.starts_with("Pavilion")));
    assert!(texts.iter().any(|text| text.starts_with("Crown")));
}

/// The RI range's two lines are in the PDF: the long second line wraps at the print minimum
/// instead of shrinking below it, so no text of the whole sheet is smaller than
/// [`MIN_PRINT_PT`].
#[test]
fn the_ri_range_prints_on_two_lines_in_the_pdf() {
    let mut design = round_brilliant_design();
    design.material.name = Some("Sapphire".to_string());
    design.material.refractive_index_override = Some(1.768);
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        ri_range: Some(RiStatement {
            low: 1.63,
            high: None,
            source: RiSource::Estimate,
        }),
        ..SheetDetails::default()
    };
    let pdf = cutting_sheet_pdf_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the stone closes")
        .bytes;
    assert!(contains(&pdf, b"/Count 1"), "still one page");
    let texts = all_texts(&pdf);
    assert!(has_text(&texts, "1.63 and up"), "the range on its own line");
    assert!(
        texts
            .join(" ")
            .contains("(Pleochroma estimate; Sapphire 1.768)"),
        "the second line, in pieces that follow one another"
    );
    for op in pdf_ops(&pdf).iter().flatten() {
        assert!(
            op.size >= MIN_PRINT_PT - 1e-3,
            "{:?} is set at {} pt, below the print minimum",
            op.text,
            op.size
        );
    }
    // Without a statement the row is one line.
    let plain =
        cutting_sheet_pdf(&design, &solved, SheetMaterials::default()).expect("the stone closes");
    let plain_texts = all_texts(&plain.bytes);
    assert!(plain_texts.iter().any(|text| text.contains("1.768")));
    assert!(
        !plain_texts
            .iter()
            .any(|text| text.contains("Pleochroma estimate"))
    );
}

/// A concave design prints its tool lines in the template's columns.
#[test]
fn a_concave_design_prints_its_tool_lines() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let pdf = cutting_sheet_pdf(&design, &solved, SheetMaterials::default())
        .expect("the concave fixture closes");
    let texts = all_texts(&pdf.bytes);
    for tier in &design.concave_tiers {
        let [code, ..] = tier.second_line_fields();
        assert!(has_text(&texts, &code), "{code}");
    }
}

/// The sheet is laid out once on one typesetter and written from its cache: the measuring
/// pass shapes every run and the views are asked for once, at the scale of the cell they go
/// into; the writing pass shapes nothing the measuring pass had not shaped. Fails when the
/// sheet is measured on a second renderer or its text is shaped again before it is written.
#[test]
fn the_sheet_is_laid_out_once_and_written_from_the_cache() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: "Round Test".to_string(),
        ..SheetDetails::default()
    };
    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    let expected_scale = view_scale(&layout).expect("the fonts open");
    let mut asked: Vec<f32> = Vec::new();
    let (pdf, typesetter, measured) = sheet_pdf_measured(
        &layout,
        |scale| {
            asked.push(scale);
            render_vector_cut_views(
                &design,
                &solved,
                VECTOR_VIEW_WIDTH,
                VECTOR_VIEW_HEIGHT,
                scale,
            )
        },
        Typesetter::new().expect("the fonts open"),
    )
    .expect("the sheet is written");
    assert_eq!(asked.len(), 1, "the views are made once");
    assert!(
        (asked[0] - expected_scale).abs() < 1e-6,
        "{} against {expected_scale}",
        asked[0]
    );
    assert!(
        measured.shaped_runs > 0,
        "the measuring pass shapes the text"
    );
    let written = typesetter.stats();
    assert_eq!(
        written.shaped_runs, measured.shaped_runs,
        "the writing pass shapes no run the measuring pass had not shaped"
    );
    assert_eq!(written, measured);
    let exported = cutting_sheet_pdf_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the stone closes");
    assert_eq!(pdf, exported.bytes, "the bytes are the sheet's own");
}
