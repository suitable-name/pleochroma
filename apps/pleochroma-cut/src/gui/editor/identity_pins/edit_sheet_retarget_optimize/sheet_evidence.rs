//! What a run of the sheet and diagram pins has to show: a sheet taken apart into its text,
//! fonts, drawings and pictures, each compared by fixture with the recorded parts, and font and
//! size evidence that does not come from the pins.

use super::fnv1a;
use pleochroma_editor::cut_sheet::{SHEET_VIEW_HEIGHT, SHEET_VIEW_WIDTH};

#[cfg(test)]
mod challenges;

const FONT_URI: &str = "data:font/ttf;base64,";
const PICTURE_URI: &str = "data:image/png;base64,";
const DRAWING_OPEN: &str = "<svg ";
const DRAWING_CLOSE: &str = "</svg>";

/// How much longer or shorter, in percent, a drawing or a picture may be on a platform the
/// parts were not recorded on.
const LENGTH_ALLOWANCE_PERCENT: usize = 5;

/// One part of a sheet: how long it is and what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Part {
    pub(super) len: usize,
    pub(super) hash: u64,
}

impl Part {
    fn of(bytes: &[u8]) -> Self {
        Self {
            len: bytes.len(),
            hash: fnv1a(bytes),
        }
    }
}

/// A cutting sheet and its diagram, part by part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SheetParts {
    /// The page with its fonts, drawings and pictures cut out.
    pub(super) text: Part,
    /// The decoded data of the embedded fonts.
    pub(super) fonts: [Part; 2],
    /// The line drawings, each from its `<svg ` to its `</svg>`.
    pub(super) drawings: [Part; 4],
    /// The number of drawn elements in each drawing.
    pub(super) drawing_marks: [usize; 4],
    /// The decoded data of the shaded pictures.
    pub(super) pictures: [Part; 4],
    /// The exported diagram PNG.
    pub(super) diagram: Part,
}

/// The base64 text `text` starts with.
fn base64_run(text: &str) -> &str {
    text.split(|symbol: char| !(symbol.is_ascii_alphanumeric() || "+/=".contains(symbol)))
        .next()
        .unwrap_or_default()
}

/// The elements of a drawing: every `<` that a letter follows, without the `<svg` itself.
fn drawn_elements(drawing: &str) -> usize {
    drawing
        .as_bytes()
        .windows(2)
        .filter(|pair| pair[0] == b'<' && pair[1].is_ascii_alphabetic())
        .count()
        .saturating_sub(1)
}

/// The `parts` found as an array of the number a sheet has.
fn exactly<T, const N: usize>(parts: Vec<T>, name: &str) -> Result<[T; N], String> {
    <[T; N]>::try_from(parts)
        .map_err(|parts| format!("a sheet has {N} {name}; found {}", parts.len()))
}

/// Takes a sheet and its diagram apart.
///
/// # Errors
///
/// A sentence with the number found when the page has not two fonts, four drawings and four
/// pictures, or a drawing has no end.
pub(super) fn sheet_parts(html: &str, diagram_png: &[u8]) -> Result<SheetParts, String> {
    let mut text = String::new();
    let mut fonts = Vec::new();
    let mut drawings = Vec::new();
    let mut marks = Vec::new();
    let mut pictures = Vec::new();
    let mut rest = html;
    while let Some((at, marker)) = [FONT_URI, DRAWING_OPEN, PICTURE_URI]
        .into_iter()
        .filter_map(|marker| rest.find(marker).map(|at| (at, marker)))
        .min_by_key(|&(at, _)| at)
    {
        text.push_str(&rest[..at]);
        let found = &rest[at..];
        let end = if marker == DRAWING_OPEN {
            let close = found
                .find(DRAWING_CLOSE)
                .ok_or_else(|| format!("drawing {} has no end", drawings.len()))?;
            let drawing = &found[..close + DRAWING_CLOSE.len()];
            drawings.push(Part::of(drawing.as_bytes()));
            marks.push(drawn_elements(drawing));
            drawing.len()
        } else {
            let encoded = base64_run(&found[marker.len()..]);
            let part = Part::of(&base64_decode(encoded));
            if marker == FONT_URI {
                fonts.push(part);
            } else {
                pictures.push(part);
            }
            marker.len() + encoded.len()
        };
        rest = &found[end..];
    }
    text.push_str(rest);
    Ok(SheetParts {
        text: Part::of(text.as_bytes()),
        fonts: exactly(fonts, "fonts")?,
        drawings: exactly(drawings, "drawings")?,
        drawing_marks: exactly(marks, "drawings")?,
        pictures: exactly(pictures, "pictures")?,
        diagram: Part::of(diagram_png),
    })
}

/// One named part of a sheet, as [`sheet_verdict`] compares it.
struct Named {
    name: String,
    part: Part,
    /// The number of drawn elements of a drawing, 0 for any other part.
    marks: usize,
    /// The bytes go through the math library, so another platform may write others.
    by_math: bool,
}

fn named_parts(sheet: &SheetParts) -> Vec<Named> {
    let named = |name: String, part: Part, marks: usize, by_math: bool| Named {
        name,
        part,
        marks,
        by_math,
    };
    let mut parts = vec![named("text".to_owned(), sheet.text, 0, false)];
    for (at, &font) in sheet.fonts.iter().enumerate() {
        parts.push(named(format!("font {at}"), font, 0, false));
    }
    for (at, (&drawing, &marks)) in sheet.drawings.iter().zip(&sheet.drawing_marks).enumerate() {
        parts.push(named(format!("drawing {at}"), drawing, marks, true));
    }
    for (at, &picture) in sheet.pictures.iter().enumerate() {
        parts.push(named(format!("picture {at}"), picture, 0, true));
    }
    parts.push(named("diagram".to_owned(), sheet.diagram, 0, true));
    parts
}

/// Compares the computed parts with the recorded ones.
///
/// `exact`: this is the platform they were recorded on, so every byte counts; else drawings,
/// pictures and the diagram only have to be as long as recorded, give or take 5 percent.
///
/// # Errors
///
/// One line for each differing part, naming fixture and part; one line for two lists of
/// different length.
pub(super) fn sheet_verdict(
    got: &[SheetParts],
    recorded: &[SheetParts],
    exact: bool,
) -> Result<(), String> {
    if got.len() != recorded.len() {
        return Err(format!(
            "computed {} fixtures, recorded {}",
            got.len(),
            recorded.len()
        ));
    }
    let mut moved = Vec::new();
    for (fixture, (computed, pinned)) in got.iter().zip(recorded).enumerate() {
        for (new, old) in named_parts(computed).iter().zip(named_parts(pinned)) {
            let same_bytes = if exact || !new.by_math {
                new.part == old.part
            } else {
                new.part.len.abs_diff(old.part.len) * 100 <= old.part.len * LENGTH_ALLOWANCE_PERCENT
            };
            if !same_bytes || new.marks != old.marks {
                moved.push(format!(
                    "fixture {fixture}, {}: computed {:?} with {} elements, recorded {:?} with {}",
                    new.name, new.part, new.marks, old.part, old.marks
                ));
            }
        }
    }
    if moved.is_empty() {
        Ok(())
    } else {
        Err(moved.join("\n"))
    }
}

/// The `Debug` form of recorded parts with the digits of its long numbers grouped, so that it
/// can be written into the source as it stands.
pub(super) fn rust_source(sheets: &[SheetParts]) -> String {
    let debug = format!("{sheets:#?}");
    let mut source = String::new();
    let mut digits = String::new();
    for symbol in debug.chars().chain(std::iter::once('\n')) {
        if symbol.is_ascii_digit() {
            digits.push(symbol);
            continue;
        }
        for (at, digit) in digits.chars().enumerate() {
            if digits.len() > 4 && at > 0 && (digits.len() - at).is_multiple_of(3) {
                source.push('_');
            }
            source.push(digit);
        }
        digits.clear();
        source.push(symbol);
    }
    source
}

/// The bytes of a padded standard base64 text.
fn base64_decode(text: &str) -> Vec<u8> {
    let (mut bits, mut held) = (0_u32, 0_u32);
    let mut bytes = Vec::new();
    for symbol in text.bytes().take_while(|&symbol| symbol != b'=') {
        let value = match symbol {
            b'A'..=b'Z' => symbol - b'A',
            b'a'..=b'z' => symbol - b'a' + 26,
            b'0'..=b'9' => symbol - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("not a base64 symbol: {symbol}"),
        };
        bits = (bits << 6) | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push(u8::try_from((bits >> held) & 0xff).expect("one byte"));
        }
    }
    bytes
}

/// The table tags of a TrueType font file.
fn table_tags(font: &[u8]) -> Vec<&[u8]> {
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    (0..count)
        .map(|record| &font[12 + 16 * record..16 + 16 * record])
        .collect()
}

/// Asserts the size a PNG states in its header.
fn assert_png_size(png: &[u8], width: u32, height: u32) {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "a PNG signature");
    assert_eq!(png[16..20], width.to_be_bytes(), "width");
    assert_eq!(png[20..24], height.to_be_bytes(), "height");
}

/// The sheet carries the two weights of its font with their layout tables, four shaded views
/// of the sheet's picture size and at least the four line drawings.
pub(super) fn assert_sheet_evidence(html: &str) {
    let faces: Vec<&str> = html.split(FONT_URI).skip(1).collect();
    assert_eq!(faces.len(), 2, "one embedded face per weight");
    for face in faces {
        let encoded = face.split(')').next().expect("the data URI is closed");
        let font = base64_decode(encoded);
        let tags = table_tags(&font);
        for table in [b"cmap", b"glyf", b"GDEF", b"GPOS", b"GSUB"] {
            assert!(
                tags.contains(&table.as_slice()),
                "the face lacks {}",
                String::from_utf8_lossy(table)
            );
        }
    }
    let pictures: Vec<&str> = html.split(PICTURE_URI).skip(1).collect();
    assert_eq!(pictures.len(), 4);
    for picture in pictures {
        let png = base64_decode(base64_run(picture));
        assert_png_size(&png, SHEET_VIEW_WIDTH, SHEET_VIEW_HEIGHT);
    }
    assert!(html.matches(DRAWING_OPEN).count() >= 4, "the line drawings");
}

/// The exported diagram is a PNG of the print size, 1800 by 720 pixels.
pub(super) fn assert_diagram_evidence(png: &[u8]) {
    assert_png_size(png, 1800, 720);
}

/// The names of the twelve compared parts, in their order.
const PART_NAMES: [&str; 12] = [
    "text",
    "font 0",
    "font 1",
    "drawing 0",
    "drawing 1",
    "drawing 2",
    "drawing 3",
    "picture 0",
    "picture 1",
    "picture 2",
    "picture 3",
    "diagram",
];

/// The part of `sheet` that stands at `at` in [`PART_NAMES`].
const fn part_at(sheet: &mut SheetParts, at: usize) -> &mut Part {
    match at {
        0 => &mut sheet.text,
        1 | 2 => &mut sheet.fonts[at - 1],
        3..=6 => &mut sheet.drawings[at - 3],
        7..=10 => &mut sheet.pictures[at - 7],
        _ => &mut sheet.diagram,
    }
}

/// Parts that differ from those of any other `seed`, with drawings, pictures and diagram of
/// 10 000 bytes.
fn parts(seed: usize) -> SheetParts {
    let part = |at: usize, len: usize| Part {
        len,
        hash: fnv1a(format!("{seed} {at}").as_bytes()),
    };
    SheetParts {
        text: part(0, 4_000 + seed),
        fonts: [part(1, 20_000), part(2, 21_000)],
        drawings: std::array::from_fn(|at| part(3 + at, 10_000)),
        drawing_marks: std::array::from_fn(|at| 10 + seed + at),
        pictures: std::array::from_fn(|at| part(7 + at, 10_000)),
        diagram: part(11, 10_000),
    }
}

/// A change to the parts of one fixture, and how the only line of the verdict starts.
struct Change {
    apply: fn(&mut SheetParts),
    refused: Option<&'static str>,
}

#[test]
fn another_platform_must_write_the_same_sheet_up_to_the_last_digits() {
    let changes = [
        Change {
            apply: |_| {},
            refused: None,
        },
        Change {
            apply: |sheet| sheet.drawings[0].hash ^= 1,
            refused: None,
        },
        Change {
            apply: |sheet| sheet.pictures[2].hash ^= 1,
            refused: None,
        },
        Change {
            apply: |sheet| sheet.diagram.hash ^= 1,
            refused: None,
        },
        Change {
            apply: |sheet| sheet.pictures[2].len = 10_500,
            refused: None,
        },
        Change {
            apply: |sheet| sheet.pictures[2].len = 9_500,
            refused: None,
        },
        Change {
            apply: |sheet| sheet.pictures[2].len = 10_501,
            refused: Some("fixture 1, picture 2: "),
        },
        Change {
            apply: |sheet| sheet.pictures[2].len = 9_499,
            refused: Some("fixture 1, picture 2: "),
        },
        Change {
            apply: |sheet| sheet.drawings[0].len = 13_177,
            refused: Some("fixture 1, drawing 0: "),
        },
        Change {
            apply: |sheet| sheet.drawing_marks[3] += 1,
            refused: Some("fixture 1, drawing 3: "),
        },
        Change {
            apply: |sheet| sheet.text.hash ^= 1,
            refused: Some("fixture 1, text: "),
        },
        Change {
            apply: |sheet| sheet.fonts[1].hash ^= 1,
            refused: Some("fixture 1, font 1: "),
        },
    ];
    let recorded = [parts(0), parts(1), parts(2)];
    for (number, change) in changes.iter().enumerate() {
        let mut got = recorded;
        (change.apply)(&mut got[1]);
        let verdict = sheet_verdict(&got, &recorded, false);
        match change.refused {
            None => assert_eq!(verdict, Ok(()), "change {number}"),
            Some(start) => {
                let message = verdict.expect_err("the change is refused");
                assert!(message.starts_with(start), "change {number}: {message}");
                assert_eq!(message.lines().count(), 1, "change {number}: {message}");
            }
        }
    }
}

#[test]
fn every_sheet_part_is_compared_by_fixture() {
    let recorded = [parts(0), parts(1), parts(2)];
    assert_eq!(sheet_verdict(&recorded, &recorded, true), Ok(()));

    for fixture in 0..recorded.len() {
        for (at, name) in PART_NAMES.iter().enumerate() {
            let mut got = recorded;
            part_at(&mut got[fixture], at).hash ^= 1;
            let message = sheet_verdict(&got, &recorded, true).expect_err("a part moved");
            assert!(
                message.starts_with(&format!("fixture {fixture}, {name}: ")),
                "{message}"
            );
            assert_eq!(message.lines().count(), 1, "{message}");
        }
    }

    let mut swapped = recorded;
    swapped.swap(1, 2);
    let message = sheet_verdict(&swapped, &recorded, true).expect_err("fixtures swapped");
    assert!(
        message.contains("fixture 1, ") && message.contains("fixture 2, "),
        "{message}"
    );

    for (got, pinned) in [
        (&recorded[..2], &recorded[..]),
        (&recorded[..], &recorded[..2]),
    ] {
        let message = sheet_verdict(got, pinned, true).expect_err("a fixture is missing");
        assert!(
            message.contains('3') && message.contains('2'),
            "{message}"
        );
    }
}

#[test]
fn a_sheet_is_taken_apart_completely() {
    let font = "url(data:font/ttf;base64,AAEAAA==)";
    let picture = "src=\"data:image/png;base64,TWFu\"";
    let drawing = |marks: usize| format!("<svg id=\"{marks}\">{}</svg>", "<path/>".repeat(marks));
    let page = |fonts: usize, drawings: usize, pictures: usize| {
        format!(
            "HEAD{}{}{}TAIL",
            font.repeat(fonts),
            (1..=drawings).map(drawing).collect::<String>(),
            picture.repeat(pictures)
        )
    };
    let whole = page(2, 4, 4);
    let got = sheet_parts(&whole, &[1, 2, 3]).expect("a complete page");
    let font_bytes = Part {
        len: 4,
        hash: fnv1a(&[0, 1, 0, 0]),
    };
    assert_eq!(got.fonts, [font_bytes; 2]);
    let picture_bytes = Part {
        len: 3,
        hash: fnv1a(b"Man"),
    };
    assert_eq!(got.pictures, [picture_bytes; 4]);
    assert_eq!(got.drawing_marks, [1, 2, 3, 4]);
    assert_eq!(got.drawings[0], Part::of(drawing(1).as_bytes()));
    assert_eq!(got.diagram, Part::of(&[1, 2, 3]));
    let text = format!(
        "HEAD{}{}TAIL",
        "url()".repeat(2),
        "src=\"\"".repeat(4)
    );
    assert_eq!(got.text, Part::of(text.as_bytes()));

    let open = whole.replacen(
        "<path/><path/><path/><path/></svg>",
        "<path/><path/><path/><path/>",
        1,
    );
    for (broken, found) in [
        (page(1, 4, 4), "found 1"),
        (page(2, 3, 4), "found 3"),
        (page(2, 4, 3), "found 3"),
        (open, "drawing 3 has no end"),
    ] {
        let message = sheet_parts(&broken, &[]).expect_err("a part is missing");
        assert!(message.contains(found), "{message}");
    }
}

#[test]
fn the_printed_parts_group_the_digits_of_long_numbers() {
    let mut sheet = parts(0);
    sheet.text = Part {
        len: 1_234_567,
        hash: 98_765,
    };
    sheet.diagram = Part { len: 1800, hash: 0 };
    let source = rust_source(&[sheet]);
    for number in ["len: 1_234_567,", "hash: 98_765,", "len: 1800,"] {
        assert!(source.contains(number), "{number} in {source}");
    }
}

/// The base64 reader of the font evidence returns the encoded bytes.
#[test]
fn the_embedded_font_bytes_are_read_from_their_base64_text() {
    assert_eq!(base64_decode("AAEAAA=="), [0, 1, 0, 0]);
    assert_eq!(base64_decode("TWFu"), b"Man");
}
