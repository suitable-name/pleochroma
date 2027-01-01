//! Unit tests of [`super`]: the real exports pass, and each damaged one is named.

use super::export_problem;
use pleochroma_cut_core::{Design, templates::TEMPLATES};
use pleochroma_editor::cut_sheet::{
    SheetMaterials, cutting_sheet_document, cutting_sheet_pdf, diagram_export_png,
};
use pleochroma_formats::gcs::to_gcs_string;

/// The four files the Export menus write for one design.
struct Exports {
    pdf: Vec<u8>,
    png: Vec<u8>,
    html: Vec<u8>,
    gcs: Vec<u8>,
}

fn real_exports() -> Exports {
    let spec = &TEMPLATES[0];
    let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    let solved = design.solve().expect("the template solves");
    let pdf = cutting_sheet_pdf(&design, &solved, SheetMaterials::default())
        .expect("the sheet is written as PDF")
        .bytes;
    let png = diagram_export_png(&design, &solved).expect("the diagram is written");
    let html = cutting_sheet_document(&design, &solved, SheetMaterials::default())
        .expect("the sheet is written as a page")
        .into_bytes();
    let schedule = design.to_asc_schedule().expect("the template exports");
    let gcs = to_gcs_string(&schedule)
        .expect("the schedule writes as .gcs")
        .into_bytes();
    Exports { pdf, png, html, gcs }
}

/// One damaged file and the start of the sentence it gets.
struct Damage {
    kind: &'static str,
    bytes: Vec<u8>,
    answer: &'static str,
}

fn damage(kind: &'static str, bytes: impl Into<Vec<u8>>, answer: &'static str) -> Damage {
    Damage {
        kind,
        bytes: bytes.into(),
        answer,
    }
}

/// `bytes` with `from` replaced by `to`: the first place only, or every one.
fn replaced(bytes: &[u8], from: &[u8], to: &[u8], every: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    let mut done = 0;
    while at < bytes.len() {
        if (every || done == 0) && bytes[at..].starts_with(from) {
            out.extend_from_slice(to);
            at += from.len();
            done += 1;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    assert_ne!(done, 0, "nothing to replace: {}", String::from_utf8_lossy(from));
    out
}

/// `pdf` with the digits after its first `/Count ` replaced by `9`.
fn with_nine_pages(pdf: &[u8]) -> Vec<u8> {
    let start = pdf
        .windows(7)
        .position(|window| window == b"/Count ")
        .expect("a page tree")
        + 7;
    let digits = pdf[start..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    [&pdf[..start], b"9", &pdf[start + digits..]].concat()
}

fn damaged_pdfs(pdf: &[u8]) -> [Damage; 4] {
    [
        damage("pdf", *b"not a pdf", "the pdf file does not start as one"),
        damage("pdf", &pdf[..pdf.len() - 2048], "the pdf file is cut off"),
        damage(
            "pdf",
            with_nine_pages(pdf),
            "the pdf file lists 9 page(s) and holds ",
        ),
        damage(
            "pdf",
            replaced(pdf, b"/Count ", b"/Cound ", true),
            "the pdf file lists 0 page(s) and holds ",
        ),
    ]
}

fn damaged_pages(html: &[u8]) -> [Damage; 5] {
    let text = std::str::from_utf8(html).expect("the sheet is text");
    let end = text.rfind("</html>").expect("the page closes");
    [
        damage("html", *b"\xff\xfe", "the html file does not start as one"),
        damage(
            "html",
            *b"<html></html>",
            "the html file does not start as one",
        ),
        damage("html", &html[..end], "the html file is cut off"),
        damage(
            "html",
            replaced(html, b"<table class=\"rows\">", b"<table>", true),
            "the html sheet has no cutting instructions",
        ),
        damage(
            "html",
            replaced(
                html,
                b"data:image/png;base64,",
                b"data:image/gif;base64,",
                false,
            ),
            "the html sheet holds 3 of 4 pictures",
        ),
    ]
}

#[test]
fn the_real_exports_pass_the_check() {
    let exports = real_exports();
    assert_eq!(export_problem("pdf", &exports.pdf), None);
    assert_eq!(export_problem("png", &exports.png), None);
    assert_eq!(export_problem("html", &exports.html), None);
    assert_eq!(export_problem("gcs", &exports.gcs), None);
}

#[test]
fn a_damaged_export_is_named() {
    let exports = real_exports();
    for kind in ["pdf", "png", "html", "gcs"] {
        assert_eq!(
            export_problem(kind, b"").as_deref(),
            Some("the file is empty"),
            "{kind}"
        );
    }
    let others = [
        damage(
            "png",
            &exports.png[..exports.png.len() / 2],
            "the png file does not decode: ",
        ),
        damage(
            "gcs",
            *b"The stone does not close.",
            "the gcs file cannot be read back: ",
        ),
        damage(
            "gcs",
            *b"<GemCutStudio version=\"1000\"><index gear=\"96\"/></GemCutStudio>",
            "the gcs file holds no facet",
        ),
    ];
    let table = damaged_pdfs(&exports.pdf)
        .into_iter()
        .chain(damaged_pages(&exports.html))
        .chain(others);
    for row in table {
        let answer = export_problem(row.kind, &row.bytes);
        assert!(
            answer.as_deref().is_some_and(|why| why.starts_with(row.answer)),
            "{}: wanted {:?}, got {answer:?}",
            row.kind,
            row.answer
        );
    }
}

#[test]
fn an_unknown_kind_of_export_is_a_problem() {
    assert_eq!(
        export_problem("xyz", b"anything").as_deref(),
        Some("there is no check for .xyz files")
    );
    assert_eq!(
        export_problem("", b"anything").as_deref(),
        Some("there is no check for . files")
    );
}
