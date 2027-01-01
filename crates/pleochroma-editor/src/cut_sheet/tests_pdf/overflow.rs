//! Read the actual export in PDF coordinates (points, y up). Neither the pagination
//! decisions nor the drawing code's computed bottoms are used as expected values.

use super::{
    MIN_PRINT_PT, SheetDetails, SheetMaterials, cutting_sheet_pdf_with, round_brilliant_design,
};
use crate::cut_sheet::pdf::test_reader::{Op, dict, page_object, pdf_ops, stream_bytes};
use pleochroma_text::{TextRenderer, Weight};

const EPS: f32 = 0.001;
const CAPTIONS: [&str; 4] = ["CROWN", "PROFILE", "END", "PAVILION"];

#[derive(Debug, Clone, Copy)]
struct Bounds {
    left: f32,
    right: f32,
    low: f32,
    high: f32,
}

impl Bounds {
    fn check_page(self, page: usize) {
        // US Letter with 0.4 inch margins on all sides.
        assert!(
            self.left >= 28.8 - EPS
                && self.right <= 583.2 + EPS
                && self.low >= 28.8 - EPS
                && self.high <= 763.2 + EPS
                && self.right > self.left
                && self.high > self.low,
            "outside the printable area on page {page}: {self:?}"
        );
    }

    const fn overlaps(self, other: Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.low < other.high
            && other.low < self.high
    }

    const fn expanded(self, dx: f32, dy: f32) -> Self {
        Self {
            left: self.left - dx,
            right: self.right + dx,
            low: self.low - dy,
            high: self.high + dy,
        }
    }
}

fn numbers<const N: usize>(values: &str) -> [f32; N] {
    let mut parts = values.split_whitespace();
    let result =
        std::array::from_fn(|_| parts.next().expect("an operand").parse().expect("a number"));
    assert!(parts.next().is_none(), "{values}");
    result
}

#[derive(Default)]
struct Drawing {
    frame: Option<Bounds>,
    rules: Vec<Bounds>,
    view_paths: Vec<Bounds>,
}

/// The sheet writes straight segments, with round caps only inside the drawings,
/// and rectangles (a stroked frame or a filled tier band). Check the stroke as
/// well as its centre line. No path is allowed to leave the printable area.
fn drawing(pdf: &[u8], page: usize) -> Drawing {
    let id = page_object(i32::try_from(page).expect("a page number"));
    let head = dict(pdf, id);
    let media = head.split_once("/MediaBox [").expect("page bounds").1;
    assert_eq!(
        numbers::<4>(media.split_once(']').expect("box end").0),
        [0.0, 0.0, 612.0, 792.0]
    );
    let stream = String::from_utf8_lossy(stream_bytes(pdf, id + 1));
    let mut lines = stream.lines().map(str::trim);
    let mut drawing = Drawing::default();
    let mut pen = None;
    let mut radius = 0.0;
    let mut round = false;
    while let Some(line) = lines.next() {
        if line == "BT" {
            assert!(lines.any(|item| item == "ET"), "a text object ends");
        } else if let Some(width) = line.strip_suffix(" w") {
            radius = numbers::<1>(width)[0] / 2.0;
        } else if let Some(cap) = line.strip_suffix(" J") {
            round = cap == "1";
        } else if let Some(start) = line.strip_suffix(" m") {
            pen = Some(numbers::<2>(start));
        } else if let Some(end) = line.strip_suffix(" l") {
            let [x, y] = pen.take().expect("move before line");
            let [u, v] = numbers::<2>(end);
            let segment = Bounds {
                left: x.min(u),
                right: x.max(u),
                low: y.min(v),
                high: y.max(v),
            };
            let stroke = if round {
                segment.expanded(radius, radius)
            } else if x == u {
                segment.expanded(radius, 0.0)
            } else {
                assert_eq!(y, v, "a horizontal rule");
                segment.expanded(0.0, radius)
            };
            stroke.check_page(page);
            if round {
                drawing.view_paths.push(stroke);
            } else {
                drawing.rules.push(stroke);
            }
        } else if let Some(rect) = line.strip_suffix(" re") {
            let [left, low, width, height] = numbers::<4>(rect);
            let bounds = Bounds {
                left,
                low,
                right: left + width,
                high: low + height,
            };
            match lines.next() {
                Some("S") => {
                    let frame = bounds.expanded(radius, radius);
                    frame.check_page(page);
                    assert!(drawing.frame.replace(frame).is_none(), "only one frame");
                }
                Some("f") => bounds.check_page(page),
                op => panic!("unexpected rectangle paint operator {op:?}"),
            }
        }
    }
    drawing
}

fn check_grid(drawing: &Drawing, page: &[Op]) {
    let frame = drawing.frame.expect("first page has a views grid");
    let mid_x = f32::midpoint(frame.left, frame.right);
    let mid_y = f32::midpoint(frame.low, frame.high);
    let mut vertical = 0;
    let mut horizontal = 0;
    for rule in &drawing.rules {
        if rule.overlaps(frame) {
            if rule.left < mid_x
                && mid_x < rule.right
                && rule.low <= frame.low + 2.0
                && rule.high >= frame.high - 2.0
            {
                vertical += 1;
            } else if rule.low < mid_y
                && mid_y < rule.high
                && rule.left <= frame.left + 2.0
                && rule.right >= frame.right - 2.0
            {
                horizontal += 1;
            } else {
                panic!("unexpected rule {rule:?} inside grid {frame:?}");
            }
        }
    }
    assert_eq!((vertical, horizontal), (1, 1));
    let mut occupied = [false; 4];
    for path in &drawing.view_paths {
        assert!(
            path.left > frame.left
                && path.right < frame.right
                && path.low > frame.low
                && path.high < frame.high
                && (path.right < mid_x || path.left > mid_x)
                && (path.high < mid_y || path.low > mid_y),
            "{path:?} crosses a view boundary"
        );
        occupied[usize::from(path.left > mid_x) + 2 * usize::from(path.high < mid_y)] = true;
    }
    assert_eq!(occupied, [true; 4], "a drawing in every cell");
    for (index, caption) in CAPTIONS.into_iter().enumerate() {
        let op = page
            .iter()
            .find(|op| op.text == caption)
            .expect("a caption");
        assert!(op.x > frame.left && op.x < frame.right && op.y > frame.low && op.y < frame.high);
        assert_eq!(op.x > mid_x, index % 2 == 1, "{caption}");
        assert_eq!(op.y < mid_y, index >= 2, "{caption}");
    }
}

/// Read the size, font, origin and baseline of each text object. Measure its ink,
/// including descenders, in the same Noto Sans font used for the embedded subset.
fn check_page(pdf: &[u8], index: usize, page: &[Op], renderer: &mut TextRenderer) {
    assert!(!page.is_empty(), "blank page {index}");
    let drawing = drawing(pdf, index);
    if index == 0 {
        check_grid(&drawing, page);
    } else {
        assert!(drawing.frame.is_none() && drawing.view_paths.is_empty());
    }
    let mut printed: Vec<(Bounds, &str)> = Vec::new();
    for op in page {
        assert!(
            op.size >= MIN_PRINT_PT - EPS,
            "{op:?} below the print minimum"
        );
        assert!(op.y >= 28.8 - EPS && op.y <= 763.2 + EPS, "{op:?}");
        let weight = if op.font == 0 {
            Weight::Regular
        } else {
            Weight::Bold
        };
        let run = renderer.shape(&op.text, weight, op.size);
        let ink = Bounds {
            left: op.x + run.ink.left,
            right: op.x + run.ink.right,
            low: op.y - run.ink.bottom,
            high: op.y - run.ink.top,
        };
        ink.check_page(index);
        let field = ["FORM", "SUB", "AUT", "DAT", "GEM"]
            .into_iter()
            .any(|tag| op.text.contains(tag));
        if field || (op.font == 1 && op.text.starts_with("WWW")) {
            assert!(ink.right <= 233.928 + EPS, "{op:?} leaves the left column");
        }
        for rule in &drawing.rules {
            assert!(!ink.overlaps(*rule), "{:?} overlaps {rule:?}", op.text);
        }
        for &(other, label) in &printed {
            assert!(
                !ink.overlaps(other),
                "{:?} overlaps {label:?} on page {index}",
                op.text
            );
        }
        printed.push((ink, op.text.as_str()));
        if let Some(frame) = drawing.frame.filter(|frame| frame.overlaps(ink)) {
            assert!(
                ink.left > frame.left
                    && ink.right < frame.right
                    && ink.low > frame.low
                    && ink.high < frame.high,
                "{:?} crosses the frame",
                op.text
            );
        }
    }
}

const NOTE: &str = "Check the final polish.";

fn details(shape_lines: usize) -> SheetDetails {
    SheetDetails {
        title: "Short title".to_string(),
        shape: numbered("FORM", shape_lines, "\n"),
        comments: vec![NOTE.to_string()],
        ..SheetDetails::default()
    }
}

fn numbered(prefix: &str, count: usize, separator: &str) -> String {
    (1..=count)
        .map(|i| format!("{prefix}{i:03}"))
        .collect::<Vec<_>>()
        .join(separator)
}

fn export(details: &SheetDetails, material: Option<String>) -> (Vec<u8>, Vec<Vec<Op>>) {
    let mut design = round_brilliant_design();
    if material.is_some() {
        design.material.name = material;
        design.material.refractive_index_override = Some(1.544);
    }
    let solved = design.solve().expect("the fixture solves");
    let pdf = cutting_sheet_pdf_with(&design, &solved, SheetMaterials::default(), details)
        .expect("the sheet exports")
        .bytes;
    let pages = pdf_ops(&pdf);
    (pdf, pages)
}

/// Verify that the blocks and all eight tier codes of the round brilliant
/// survive, even after a long continuation.
fn check_sheet(pdf: &[u8], pages: &[Vec<Op>]) {
    let mut renderer = TextRenderer::new().expect("the fonts open");
    for (index, page) in pages.iter().enumerate() {
        check_page(pdf, index, page, &mut renderer);
    }
    let texts: Vec<_> = pages.iter().flatten().map(|op| op.text.as_str()).collect();
    let blocks = [
        "Facet Data",
        "Size Data",
        "Design Data",
        "Shape",
        "Comments",
        NOTE,
        "Pavilion",
        "Crown",
    ];
    let actual: Vec<_> = texts
        .iter()
        .copied()
        .filter(|s| blocks.contains(s))
        .collect();
    assert_eq!(actual, blocks);
    let captions: Vec<_> = texts
        .iter()
        .copied()
        .filter(|s| CAPTIONS.contains(s))
        .collect();
    assert_eq!(captions, CAPTIONS);
    let codes = ["G1", "P1", "P2", "Culet", "C1", "C2", "C3", "T"];
    let actual: Vec<_> = texts
        .iter()
        .skip_while(|&&s| s != "Pavilion")
        .copied()
        .filter(|s| codes.contains(s))
        .collect();
    assert_eq!(actual, codes);
}

/// Read each marked field in stream order. The expected data come from the input,
/// so a skipped or duplicated line at any page break changes the comparison.
fn check_field(pages: &[Vec<Op>], prefix: &str, expected: &str) -> usize {
    let mut words = Vec::new();
    let mut occupied = 0;
    for page in pages {
        let start = words.len();
        let mut previous = f32::INFINITY;
        for op in page {
            let before = words.len();
            words.extend(
                op.text
                    .split_whitespace()
                    .map(|s| s.trim_matches(['(', ')']))
                    .filter(|s| s.starts_with(prefix)),
            );
            if words.len() > before {
                assert!(op.y < previous, "out of order: {op:?}");
                previous = op.y;
            }
        }
        occupied += usize::from(words.len() > start);
    }
    assert_eq!(words, expected.split_whitespace().collect::<Vec<_>>());
    occupied
}

#[test]
fn short_metadata_and_the_views_stay_on_one_page() {
    let details = details(2);
    let (pdf, pages) = export(&details, None);
    assert_eq!(pages.len(), 1);
    check_sheet(&pdf, &pages);
    assert_eq!(pages[0][0].text, details.title);
    assert_eq!(check_field(&pages, "FORM", &details.shape), 1);
    assert!(!pages[0].iter().any(|op| op.text.starts_with("Title:")));
}

#[test]
fn eighty_shape_lines_continue_inside_the_printable_area() {
    let details = details(80);
    let (pdf, pages) = export(&details, None);
    check_sheet(&pdf, &pages);
    assert_eq!(pages[0][0].text, details.title);
    assert!(check_field(&pages, "FORM", &details.shape) >= 2);
    assert!(
        pages[1..]
            .iter()
            .any(|page| page[0].text == "Design Data (continued)")
    );
    let lines: Vec<_> = pages
        .iter()
        .flatten()
        .filter(|op| op.text.starts_with("FORM"))
        .map(|op| op.text.as_str())
        .collect();
    assert_eq!(
        lines,
        details.shape.lines().collect::<Vec<_>>(),
        "one line per explicit break"
    );
}

#[test]
fn wrapped_subtitle_author_date_and_material_continue_without_loss() {
    let details = SheetDetails {
        subtitle: numbered("SUB", 760, " "),
        author: numbered("AUT", 400, " "),
        date_text: numbered("DAT", 400, " "),
        ..details(2)
    };
    let material = numbered("GEM", 400, " ");
    let (pdf, pages) = export(&details, Some(material.clone()));
    check_sheet(&pdf, &pages);
    assert_eq!(pages[0][0].text, details.title);
    for (prefix, field) in [
        ("SUB", &details.subtitle),
        ("AUT", &details.author),
        ("DAT", &details.date_text),
        ("GEM", &material),
    ] {
        assert!(
            check_field(&pages, prefix, field) >= 2,
            "{prefix} should span pages"
        );
    }
    assert!(check_field(&pages, "FORM", &details.shape) > 0);
}

#[test]
fn a_title_that_fits_the_page_but_exceeds_three_lines_is_kept_in_comments() {
    let details = SheetDetails {
        title: numbered("WWW", 30, " "),
        ..details(1)
    };
    // Even without any spaces the words cannot fit three lines. Six words per
    // line give a concrete five-line layout at 6 pt. There is ample vertical
    // room for those extra lines on this otherwise short one-page sheet.
    let mut renderer = TextRenderer::new().expect("the fonts open");
    let words: Vec<_> = details.title.split_whitespace().collect();
    let mut advance = |s: &str| renderer.shape(s, Weight::Bold, 6.0).advance;
    assert!(words.iter().map(|word| advance(word)).sum::<f32>() > 3.0 * 205.128);
    for group in words.chunks(6) {
        assert!(advance(&group.join(" ")) < 205.128);
    }
    let (pdf, pages) = export(&details, None);
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert!(page.iter().all(|op| op.y > 100.0), "room for five lines");
    assert_eq!(check_cut_title(&pdf, &pages, &details.title), 1);
}

#[test]
fn the_full_title_preserves_a_line_break_and_continues_across_comment_pages() {
    // The first two words fit easily at both sizes. A break after them must
    // survive in both occurrences, without either control character as ink.
    let details = SheetDetails {
        title: numbered("WWW", 750, " ").replacen("002 ", "002\r\n", 1),
        ..details(1)
    };
    let (pdf, pages) = export(&details, None);
    assert!(check_cut_title(&pdf, &pages, &details.title) >= 2);
    assert_eq!(pages[0][0].text, "WWW001 WWW002");
    let mut comments = pages
        .iter()
        .flatten()
        .skip_while(|op| op.text != "Comments")
        .skip(1);
    assert_eq!(
        comments.next().expect("first title line").text,
        "Title: WWW001 WWW002"
    );
    assert!(
        comments
            .next()
            .expect("second title line")
            .text
            .starts_with("WWW003 ")
    );
}

/// Return the number of pages carrying actual words of the full title. A page
/// carrying only the abbreviated heading or the user comment does not count.
fn check_cut_title(pdf: &[u8], pages: &[Vec<Op>], title: &str) -> usize {
    let headings: Vec<_> = pages[0]
        .iter()
        .take_while(|op| op.text.starts_with("WWW"))
        .collect();
    assert_eq!(headings.len(), 3);
    check_sheet(pdf, pages);
    assert!(headings.iter().all(|op| op.font == 1 && op.size == 6.0));
    let abbreviated = headings
        .iter()
        .map(|op| op.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let prefix = abbreviated.strip_suffix('…').expect("abbreviated heading");
    let title = title.replace("\r\n", " ");
    assert!(title.starts_with(prefix));

    let texts: Vec<_> = pages.iter().flatten().map(|op| op.text.as_str()).collect();
    let comments = texts
        .iter()
        .position(|&s| s == "Comments")
        .expect("comments");
    let note = texts.iter().position(|&s| s == NOTE).expect("user comment");
    assert_eq!(
        texts[comments + 1..note].join(" "),
        format!("Title: {title}")
    );
    for (index, text) in texts.iter().enumerate() {
        if text.contains("WWW") || text.contains("Title:") || text.contains('…') {
            assert!(
                index < headings.len() || (comments < index && index < note),
                "stray title {text:?}"
            );
        }
    }

    let mut occupied = 0;
    for page in pages {
        let mut previous = f32::INFINITY;
        for op in page
            .iter()
            .filter(|op| op.font == 0 && op.text.contains("WWW"))
        {
            assert!(op.y < previous, "title lines out of order: {op:?}");
            previous = op.y;
        }
        occupied += usize::from(previous.is_finite());
    }
    occupied
}
